//! A single-clip still (model.ts): what the prototype edits, prototype presets (v1) and the recipes.

use crate::basemix::base_params;
use crate::effects::effect;
use crate::params::{defaults, resolve};
use model::{EffectInstance, Obj, SeedMode};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::atomic::{AtomicU64, Ordering};

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct StillClip {
    pub base: Obj,
    pub chain: Vec<EffectInstance>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Still {
    #[serde(default = "one")]
    pub version: u32,
    pub seed: f64,
    pub long_side: f64,
    pub aspect: String,
    pub background: String,
    pub clip: StillClip,
}
fn one() -> u32 {
    1
}

impl Default for Still {
    fn default() -> Self {
        Still {
            version: 1,
            seed: 4417.0,
            long_side: 1024.0,
            aspect: "first image".into(),
            background: "transparent".into(),
            clip: StillClip { base: defaults(base_params()), chain: vec![] },
        }
    }
}

/// A fresh instance id ("fx_" + 12 hex digits). Ids only name instances; nothing renders from them unless
/// they are the seed key, and then they are stored in the file.
pub fn new_instance_id() -> String {
    static N: AtomicU64 = AtomicU64::new(0);
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(0);
    let n = N.fetch_add(1, Ordering::Relaxed);
    let mut x = t ^ n.wrapping_mul(0x9e3779b97f4a7c15) ^ (std::process::id() as u64).rotate_left(32);
    x ^= x >> 33;
    x = x.wrapping_mul(0xff51afd7ed558ccd);
    x ^= x >> 33;
    format!("fx_{:012x}", x & 0xffff_ffff_ffff)
}

/// A new instance with default params, keyed by its own id.
pub fn make_instance(kind: &str, params: &Obj) -> Option<EffectInstance> {
    let def = effect(kind)?;
    Some(EffectInstance {
        id: new_instance_id(),
        kind: kind.into(),
        on: true,
        params: resolve(&def.params, params),
        seed_mode: SeedMode::fixed(),
        seed_key: None,
        anim: None,
        extra: Obj::new(),
    })
}

fn default_lfo() -> Value {
    json!({ "shape": "sine", "rate": 1, "sync": "clip", "min": 0, "max": 1, "phase": 0, "chance": 1, "from": 0, "to": 1 })
}

/// A prototype stack as instances keyed "<index>:<type>", so legacy looks reproduce exactly.
fn legacy_chain(stack: &[Value]) -> Vec<EffectInstance> {
    stack
        .iter()
        .filter(|f| f.get("type").and_then(Value::as_str).and_then(effect).is_some())
        .enumerate()
        .map(|(i, f)| {
            let kind = f["type"].as_str().unwrap();
            let def = effect(kind).unwrap();
            let p = f.get("p").and_then(Value::as_object).cloned().unwrap_or_default();
            let anim = f.get("anim").and_then(Value::as_object).map(|a| {
                let m: Obj = a
                    .iter()
                    .map(|(k, l)| {
                        let mut d = default_lfo().as_object().unwrap().clone();
                        for (lk, lv) in l.as_object().into_iter().flatten() {
                            d.insert(lk.clone(), lv.clone());
                        }
                        (k.clone(), Value::Object(d))
                    })
                    .collect();
                Value::Object(m)
            });
            EffectInstance {
                id: new_instance_id(),
                kind: kind.into(),
                on: f.get("on") != Some(&json!(false)),
                params: resolve(&def.params, &p),
                seed_mode: SeedMode::fixed(),
                seed_key: Some(format!("{i}:{kind}")),
                anim,
                extra: Obj::new(),
            }
        })
        .collect()
}

/// Import a prototype preset (`{app:'moshpit', v:1}`), matching the prototype's applyPreset.
pub fn import_preset_v1(o: &Value) -> Result<Still, String> {
    let stack = o.get("stack").and_then(Value::as_array).ok_or("That file is not a Moshpit preset.")?;
    let mut s = Still::default();
    let base = o.get("base").and_then(Value::as_object).cloned().unwrap_or_default();
    s.clip = StillClip { base: resolve(base_params(), &base), chain: legacy_chain(stack) };
    if let Some(seed) = o.get("seed").and_then(Value::as_f64).filter(|v| v.is_finite()) {
        s.seed = seed;
    }
    if let Some(size) = o.get("size").and_then(Value::as_f64).filter(|v| [512.0, 768.0, 1024.0, 1600.0, 2048.0].contains(v)) {
        s.long_side = size;
    }
    if let Some(a) = o.get("aspect").and_then(Value::as_str) {
        s.aspect = a.into();
    }
    if let Some(bg) = o.get("bg").and_then(Value::as_str).filter(|b| ["transparent", "white", "black"].contains(b)) {
        s.background = bg.into();
    }
    Ok(s)
}

/// The recipes (model.ts RECIPES): background, base mix and a chain; chain entries may carry LFO animators.
pub fn recipes() -> &'static [(&'static str, Value)] {
    static R: std::sync::OnceLock<Vec<(&'static str, Value)>> = std::sync::OnceLock::new();
    R.get_or_init(|| {
        vec![
            ("Mosaic drip portrait", json!({ "bg": "white", "base": { "mode": "single", "a": 0 }, "stack": [
                ["cutout", {}], ["quad", { "min": 3, "max": 56, "detail": 12 }], ["drag", { "dir": "down", "length": 300, "step": 16, "chance": 0.7 }],
                ["drag", { "dir": "left", "length": 140, "step": 10, "chance": 0.35 }],
                ["labels", { "text": "@xxxx", "count": 5, "size": 24, "color": "red", "rot": 0, "tag": true, "font": "grotesk" }], ["noise", { "grain": 0.08, "scan": 0 }]] })),
            ("Body-part collage", json!({ "bg": "transparent", "base": { "mode": "collage", "count": 30, "snap": 12, "zoom": 1.4, "rot": 0.3 }, "stack": [
                ["quad", { "min": 6, "max": 24, "detail": 28, "maskOnly": false, "keepFine": true }], ["labels", { "count": 16, "size": 20, "color": "black", "rot": 0.35, "font": "grotesk" }]] })),
            ("Landmark mesh", json!({ "bg": "black", "base": { "mode": "single", "a": 0 }, "stack": [
                ["crush", { "mono": true }], ["tracker", { "mode": "mesh", "points": 120, "link": 160, "color": "green", "width": 1.4 }], ["noise", { "grain": 0.1, "scan": 0.15 }]] })),
            ("Blob tracker", json!({ "bg": "black", "base": { "mode": "layer", "op": "difference", "alpha": 0.8 }, "stack": [
                ["crush", { "mono": true, "levels": 6 }], ["tracker", { "mode": "blobs", "from": "bright", "thr": 150, "count": 10, "invert": true, "color": "white" }], ["rgb", { "rx": 6, "bx": -6, "by": 0 }]] })),
            ("Colour blob tracker", json!({ "bg": "black", "base": { "mode": "single", "a": 2 }, "stack": [
                ["tracker", { "mode": "blobs", "from": "every colour", "groups": 7, "sat": 0.4, "count": 14, "minSize": 8, "invert": false, "color": "blob colour", "width": 2 }],
                ["noise", { "grain": 0.06, "scan": 0.2 }]] })),
            ("Classic mosh", json!({ "bg": "transparent", "base": { "mode": "strips", "count": 6 }, "stack": [
                ["face", { "action": "melt" }], ["datamosh", {}], ["jpeg", {}], ["pixelsort", {}], ["rgb", {}], ["noise", {}]] })),
            ("Moving datamosh", json!({ "bg": "black", "base": { "mode": "single", "a": 0 }, "stack": [
                ["transform", { "zoom": 1.05 }, { "x": { "shape": "saw", "min": 0.45, "max": 0.55 }, "rot": { "shape": "sine", "min": 0.48, "max": 0.52, "rate": 0.5 } }],
                ["bleed", { "frames": 8, "block": 16, "refresh": 0.03, "boost": 2 }], ["rgb", { "rx": 8, "bx": -8 }]] })),
            ("Kaleido tunnel", json!({ "bg": "black", "base": { "mode": "single", "a": 0 }, "stack": [
                ["mirror", { "mode": "kaleido", "seg": 8 }, { "rot": { "shape": "saw" } }],
                ["feedback", { "frames": 10, "amount": 0.75, "zoom": 3, "rot": 2 }], ["crush", { "levels": 10 }]] })),
            ("Slit-scan drift", json!({ "bg": "black", "base": { "mode": "single", "a": 0 }, "stack": [
                ["wave", { "amount": 40, "size": 220 }, { "phase": { "shape": "saw" } }], ["slitscan", { "frames": 24, "dir": "left → right" }], ["noise", { "grain": 0.06, "scan": 0.2 }]] })),
            ("Stutter cut", json!({ "bg": "black", "base": { "mode": "strips", "count": 5 }, "stack": [
                ["transform", {}, { "y": { "shape": "step", "rate": 4, "min": 0.4, "max": 0.6 } }],
                ["stutter", { "length": 6, "chance": 0.6, "mode": "rewind" }], ["slices", { "prob": 0.4 }], ["rgb", {}]] })),
            ("VHS melt", json!({ "bg": "black", "base": { "mode": "single", "a": 0 }, "stack": [
                ["wave", { "amount": 12, "size": 90 }, { "phase": { "shape": "saw", "rate": 2 } }], ["drag", { "dir": "down", "length": 120, "chance": 0.4 }],
                ["rgb", { "rx": 12, "bx": -12 }], ["feedback", { "frames": 4, "amount": 0.5, "zoom": 0.5, "op": "screen" }], ["noise", { "grain": 0.18, "scan": 0.45 }]] })),
            ("Motion map", json!({ "bg": "black", "base": { "mode": "single", "a": 0 }, "stack": [
                ["transform", {}, { "x": { "shape": "sine", "min": 0.4, "max": 0.6 }, "zoom": { "shape": "triangle", "min": 0.2, "max": 0.3 } }],
                ["vectors", { "block": 20, "scale": 3, "color": "motion", "bg": "black" }], ["echo", { "copies": 3, "op": "screen", "alpha": 0.4 }]] })),
        ]
    })
}

/// Apply a recipe to a still: replaces background, base and chain, keeps seed, size and aspect.
pub fn apply_recipe(s: &Still, name: &str) -> Result<Still, String> {
    let r = recipes().iter().find(|(n, _)| *n == name).map(|(_, r)| r).ok_or_else(|| format!("Unknown recipe: {name}"))?;
    let stack: Vec<Value> = r["stack"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| {
            let mut o = json!({ "type": e[0], "p": e[1] });
            if let Some(a) = e.get(2) {
                o["anim"] = a.clone();
            }
            o
        })
        .collect();
    let mut out = s.clone();
    out.background = r["bg"].as_str().unwrap().into();
    out.clip = StillClip { base: resolve(base_params(), r["base"].as_object().unwrap()), chain: legacy_chain(&stack) };
    Ok(out)
}

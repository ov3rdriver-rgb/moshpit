//! The comp's look (native only; the TypeScript engine ignores it): a few big knobs over the whole comp, for
//! playing it live and automating it across a song.
//!
//! - React: how hard the music moves everything (a gain on every audio follower, 0 to 3×).
//! - Decay: how long a hit holds (the followers' release, ¼× to 4×).
//! - Dry/wet: grows every effect out of the plain picture: each effect's strength settings run from their neutral
//!   value (dry) to where they're set (wet), so the warp bends further rather than fading in. Effects with no
//!   strength setting switch off when it's all the way dry.
//! - Chaos: pushes those same strength settings past where they're set (½× to 2× of the way from neutral).
//! - Bright, Heat, Trails: a brightness offset, a glow the hits push through, and feedback trails, run after the
//!   final chain.
//! - EQ low / high: the part of the spectrum (the 8 analysis bands) the "focus" audio feature and Heat listen to.
//!
//! Each knob is 0–1 and an automation target (`{look: key}`); a comp without a look renders exactly as before.

use crate::automation::follow_feature;
use crate::sampler::FeatureSampler;
use crate::types::{AudioDrive, Comp};
use engine::effects::effect;
use engine::params::{Kind, ParamDef, num, num_value};
use model::{EffectInstance, Obj, SeedMode};
use serde_json::{Value, json};

/// A look knob: key, label, default, and what it does.
pub struct Knob {
    pub key: &'static str,
    pub label: &'static str,
    pub default: f64,
    pub tip: &'static str,
}

pub const KNOBS: [Knob; 9] = [
    Knob { key: "react", label: "React", default: 0.5, tip: "How hard the music moves everything: a gain on every audio-driven setting (centre: as set; 0: still; top: 3×)" },
    Knob { key: "chaos", label: "Chaos", default: 0.5, tip: "Pushes every effect's strength past where it's set (centre: as set; down to ½×, up to 2×)" },
    Knob { key: "wet", label: "Dry/wet", default: 1.0, tip: "Grows the effects out of the plain picture: at 0 the picture is untouched, in between each effect works part of the way (it doesn't fade)" },
    Knob { key: "trails", label: "Trails", default: 0.0, tip: "Feedback trails over the whole comp: low clears each frame, high smears motion into long tails" },
    Knob { key: "heat", label: "Heat", default: 0.0, tip: "A glow the hits push through the picture (listens to the EQ window)" },
    Knob { key: "bright", label: "Bright", default: 0.5, tip: "Brightness over the whole comp (centre: as is)" },
    Knob { key: "decay", label: "Decay", default: 0.5, tip: "How long a hit holds before the picture settles: every audio follower's release, and Heat's (centre: as set)" },
    Knob { key: "eqLo", label: "EQ low", default: 0.0, tip: "The bottom of the part of the sound the \"focus\" feature and Heat listen to (sub … air)" },
    Knob { key: "eqHi", label: "EQ high", default: 1.0, tip: "The top of the part of the sound the \"focus\" feature and Heat listen to (sub … air)" },
];

const BANDS: [&str; 8] = ["sub", "bass", "low mid", "mid", "upper mid", "presence", "brilliance", "air"];

/// A knob's definition as an automation target.
pub fn param_def(key: &str) -> Option<ParamDef> {
    let k = KNOBS.iter().find(|k| k.key == key)?;
    Some(num(k.key, k.label, 0.0, 1.0, k.default, 0.01))
}

/// A knob's value in a look object (its default when unset).
pub fn knob(look: Option<&Obj>, key: &str) -> f64 {
    let d = KNOBS.iter().find(|k| k.key == key).map_or(0.0, |k| k.default);
    look.and_then(|l| l.get(key)).and_then(Value::as_f64).filter(|v| v.is_finite()).map_or(d, |v| v.clamp(0.0, 1.0))
}

/// Any knob away from its default.
pub fn active(look: Option<&Obj>) -> bool {
    look.is_some_and(|l| KNOBS.iter().any(|k| (knob(Some(l), k.key) - k.default).abs() > 1e-6))
}

/// React as a gain on audio followers: 0 at the bottom, 1 at the centre, 3 at the top.
pub fn react_gain(look: Option<&Obj>) -> f64 {
    let v = knob(look, "react");
    if v <= 0.5 { v * 2.0 } else { 1.0 + (v - 0.5) * 4.0 }
}

/// Decay as a factor on release times: ¼× to 4×.
pub fn release_scale(look: Option<&Obj>) -> f64 {
    4f64.powf(2.0 * knob(look, "decay") - 1.0)
}

/// The bands the EQ window covers (indices into the 8 analysis bands, inclusive).
pub fn eq_bands(look: Option<&Obj>) -> (usize, usize) {
    let (a, b) = (knob(look, "eqLo"), knob(look, "eqHi"));
    let (a, b) = if a <= b { (a, b) } else { (b, a) };
    let i = |x: f64| ((x * 8.0).floor() as usize).min(7);
    (i(a), i(b))
}

/// A sampler that answers the "focus" feature: the mean of the bands in the EQ window (others pass through).
pub struct Focus<'a> {
    pub inner: &'a dyn FeatureSampler,
    pub bands: (usize, usize),
}

impl FeatureSampler for Focus<'_> {
    fn sample(&self, track: &str, feature: &str, seconds: f64) -> f64 {
        if feature != "focus" {
            return self.inner.sample(track, feature, seconds);
        }
        let (a, b) = self.bands;
        (a..=b).map(|i| self.inner.sample(track, BANDS[i], seconds)).sum::<f64>() / (b - a + 1) as f64
    }
    fn onset_count(&self, track: &str, seconds: f64) -> f64 {
        self.inner.onset_count(track, seconds)
    }
    fn onsets(&self, track: &str) -> Vec<f64> {
        self.inner.onsets(track)
    }
    fn hits(&self, track: &str, kind: &str) -> Vec<f64> {
        self.inner.hits(track, kind)
    }
}

/// Each effect's strength settings and their neutral (dry) values: what Dry/wet and Chaos scale. Effects missing
/// here have no single strength; Dry/wet switches them off near 0.
const GROW: &[(&str, &[(&str, f64)])] = &[
    ("datamosh", &[("amount", 0.0), ("drift", 0.0), ("swirl", 0.0)]),
    ("jpeg", &[("hits", 0.0)]),
    ("pixelsort", &[("lo", 255.0)]),
    ("rgb", &[("rx", 0.0), ("ry", 0.0), ("bx", 0.0), ("by", 0.0)]),
    ("slices", &[("prob", 0.0), ("shift", 0.0)]),
    ("echo", &[("alpha", 0.0)]),
    ("noise", &[("grain", 0.0), ("scan", 0.0)]),
    ("transform", &[("x", 0.0), ("y", 0.0), ("zoom", 1.0), ("rot", 0.0)]),
    ("wave", &[("amount", 0.0)]),
    ("feedback", &[("amount", 0.0)]),
    ("bleed", &[("boost", 0.0)]),
    ("stutter", &[("chance", 0.0)]),
    ("smear", &[("length", 0.0)]),
    ("stretch", &[("amount", 0.0), ("wave", 0.0), ("jag", 0.0)]),
    ("melt", &[("amount", 0.0)]),
    ("shake", &[("amount", 0.0)]),
    ("glitch", &[("shift", 0.0), ("split", 0.0), ("chance", 0.0)]),
    ("strobe", &[("amount", 0.0)]),
    ("color", &[("bright", 0.0), ("contrast", 0.0), ("sat", 1.0), ("hue", 0.0)]),
    ("glow", &[("amount", 0.0)]),
    ("solarize", &[("amount", 0.0)]),
    ("duotone", &[("amount", 0.0)]),
    ("lens", &[("amount", 0.0)]),
    ("splitter", &[("shift", 0.0)]),
    ("drag", &[("chance", 0.0)]),
    ("crush", &[("block", 1.0)]),
    // The native image modes.
    ("shatter", &[("amount", 0.0), ("spin", 0.0), ("crack", 0.0)]),
    ("halftone", &[("amount", 0.0)]),
    ("threshold", &[("amount", 0.0)]),
    ("vhs", &[("amount", 0.0)]),
    ("coral", &[("amount", 0.0)]),
    ("tiles", &[("count", 1.0), ("shift", 0.0), ("scramble", 0.0), ("gap", 0.0)]),
    ("twist", &[("angle", 0.0), ("pinch", 0.0)]),
    ("flyeye", &[("border", 0.0), ("shade", 0.0)]),
    ("blobs", &[("opacity", 0.0), ("fillAmt", 0.0)]),
    ("glitchmap", &[("amount", 0.0)]),
    ("crt", &[("amount", 0.0)]),
    ("ascii", &[("amount", 0.0), ("glitch", 0.0), ("offset", 0.0), ("flicker", 0.0), ("lines", 0.0)]),
];

/// The strength settings Dry/wet and Chaos scale for an effect type.
pub fn strengths(kind: &str) -> &'static [(&'static str, f64)] {
    GROW.iter().find(|(k, _)| *k == kind).map_or(&[], |(_, v)| v)
}

/// Scale an effect's strength settings by `k` of the way from neutral (clamped to their ranges); with no strength
/// settings, `k` near 0 switches it off.
fn grow(fx: &mut EffectInstance, k: f64) {
    if (k - 1.0).abs() < 1e-9 || !fx.on {
        return;
    }
    let Some(def) = effect(&fx.kind) else { return };
    let keys = strengths(&fx.kind);
    if keys.is_empty() {
        if k < 0.05 {
            fx.on = false;
        }
        return;
    }
    for (key, neutral) in keys {
        let Some(d) = def.params.iter().find(|d| d.key == *key) else { continue };
        let Kind::Number { min, max, default, .. } = d.kind else { continue };
        let cur = fx.params.get(*key).and_then(Value::as_f64).unwrap_or(default);
        let n = neutral.clamp(min, max);
        fx.params.insert(key.to_string(), num_value((n + (cur - n) * k).clamp(min, max)));
    }
}

fn instance(id: &str, kind: &str, params: Value) -> EffectInstance {
    EffectInstance { id: id.into(), kind: kind.into(), on: true, params: params.as_object().cloned().unwrap_or_default(), seed_mode: SeedMode::fixed(), seed_key: None, anim: None, extra: Obj::new() }
}

/// Heat's envelope at `seconds`: the EQ window of the first audio track with clips, followed (0–1).
fn heat_env(comp: &Comp, look: Option<&Obj>, seconds: f64, sampler: Option<&dyn FeatureSampler>) -> f64 {
    let (Some(s), Some(track)) = (sampler, comp.audio.iter().find(|a| !a.clips.is_empty())) else { return 0.0 };
    let focus = Focus { inner: s, bands: eq_bands(look) };
    let drive = AudioDrive { track: track.id.clone(), feature: "focus".into(), amount: 1.0, attack: 5.0, release: 220.0 * release_scale(look), invert: false };
    follow_feature(&focus, &drive, seconds)
}

/// Apply the look to a comp at `seconds` (after its automation): grow or push the effects, then add the
/// brightness, heat and trails stages after the final chain.
pub fn apply_look(out: &mut Comp, seconds: f64, sampler: Option<&dyn FeatureSampler>) {
    let look = out.look.clone();
    let look = look.as_ref();
    if !active(look) {
        return;
    }
    let wet = knob(look, "wet");
    let k = wet * 2f64.powf(2.0 * knob(look, "chaos") - 1.0);
    for fx in out.effects_mut() {
        grow(fx, k);
    }
    let bright = knob(look, "bright");
    if (bright - 0.5).abs() > 0.004 {
        out.final_chain.push(instance("look-bright", "color", json!({ "bright": num_value(((bright - 0.5) * 1.2 * 100.0).round() / 100.0) })));
    }
    let heat = knob(look, "heat") * wet;
    if heat > 0.0 {
        let env = heat_env(out, look, seconds, sampler) * react_gain(look);
        let amount = (heat * (0.25 + 2.5 * env)).min(3.0);
        out.final_chain.push(instance("look-heat", "glow", json!({ "amount": num_value((amount * 100.0).round() / 100.0), "thr": num_value(((0.6 - 0.3 * env.min(1.0)) * 100.0).round() / 100.0), "size": 40 })));
    }
    let trails = knob(look, "trails") * wet;
    if trails > 0.0 {
        out.final_chain.push(instance("look-trails", "feedback", json!({ "frames": 8, "amount": num_value(((trails * 0.95) * 100.0).round() / 100.0), "zoom": 0, "rot": 0, "dx": 0, "dy": 0, "op": "trails" })));
    }
}

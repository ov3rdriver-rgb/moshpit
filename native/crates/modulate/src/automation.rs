//! Automation (automation.ts): curve clips, audio followers, LFO animators and macros resolved per frame into
//! plain values, and the musical and per-loop seed modes into seed indices, before a comp renders.

use crate::lfo::{LfoTime, lfo_value};
use crate::look;
use crate::sampler::FeatureSampler;
use crate::triggers::apply_triggers;
use crate::types::*;
use engine::basemix::base_params;
use engine::effects::effect;
use engine::generators::{generator, generator_hash};
use engine::params::{Kind, ParamDef, num, num_value, resolve};
use model::jsnum::to_js_string;
use model::types::js_round;
use model::{EffectInstance, Obj, SeedMode};
use serde_json::Value;

// ---------- JavaScript number semantics ----------

/// Math.min / Math.max: NaN wins.
fn jmin(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() { f64::NAN } else { a.min(b) }
}
fn jmax(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() { f64::NAN } else { a.max(b) }
}
/// Number(value).
fn js_number(v: Option<&Value>) -> f64 {
    match v {
        None => f64::NAN,
        Some(Value::Null) => 0.0,
        Some(Value::Bool(b)) => *b as u8 as f64,
        Some(Value::Number(n)) => n.as_f64().unwrap_or(f64::NAN),
        Some(Value::String(s)) => {
            let t = s.trim();
            if t.is_empty() { 0.0 } else { t.parse().unwrap_or(f64::NAN) }
        }
        _ => f64::NAN,
    }
}
/// A number as stored by JavaScript: NaN and infinities (which JSON can't hold) as null, which resolves to the
/// param's default as `undefined` would.
fn js_value(v: f64) -> Value {
    if v.is_finite() { num_value(v) } else { Value::Null }
}

// ---------- curves ----------

fn ease(u: f64, tension: f64) -> f64 {
    if tension == 0.0 {
        return u;
    }
    let k = 1.0 + tension.abs() * 4.0;
    if tension > 0.0 { u.powf(k) } else { 1.0 - (1.0 - u).powf(k) }
}

/// A pattern's value (0–1) at frame `x`; before the first point it holds the first value, after the last the last.
pub fn pattern_value(p: &Pattern, x: f64) -> f64 {
    let pts = &p.points;
    if pts.is_empty() {
        return 0.0;
    }
    if x <= pts[0].t {
        return pts[0].v;
    }
    for w in pts.windows(2) {
        let (a, b) = (&w[0], &w[1]);
        if x < b.t {
            if a.shape == "hold" || b.t == a.t {
                return a.v;
            }
            let u = (x - a.t) / (b.t - a.t);
            return a.v + (b.v - a.v) * (if a.shape == "curve" { ease(u, a.tension) } else { u });
        }
    }
    pts[pts.len() - 1].v
}

/// Where in its pattern a curve clip is at comp frame `frame`.
pub fn clip_pattern_frame(c: &AutoClip, p: &Pattern, frame: f64) -> f64 {
    let x = frame - c.start + c.offset.unwrap_or(0.0);
    if c.loop_ == Some(true) && p.length > 0.0 { ((x % p.length) + p.length) % p.length } else { x }
}

/// An envelope follower over the feature, run deterministically from 2 s before `seconds`.
pub fn follow_feature(s: &dyn FeatureSampler, d: &AudioDrive, seconds: f64) -> f64 {
    let dt = 0.01;
    let a = 1.0 - (-dt / (d.attack / 1000.0).max(0.001)).exp();
    let r = 1.0 - (-dt / (d.release / 1000.0).max(0.001)).exp();
    let mut env = 0.0;
    let mut t = (seconds - 2.0).max(0.0);
    while t <= seconds + 1e-9 {
        let x = s.sample(&d.track, &d.feature, t);
        env += (x - env) * (if x > env { a } else { r });
        t += dt;
    }
    if d.invert { 1.0 - env } else { env }
}

/// An audio follower under the comp's look: the "focus" feature reads the EQ window, Decay scales the release and
/// React the result. Without a look this is `follow_feature` exactly.
fn follow_looked(comp: &Comp, s: &dyn FeatureSampler, d: &AudioDrive, seconds: f64) -> f64 {
    let l = comp.look.as_ref();
    if l.is_none() {
        return follow_feature(s, d, seconds);
    }
    let focus = look::Focus { inner: s, bands: look::eq_bands(l) };
    let d = AudioDrive { release: d.release * look::release_scale(l), ..d.clone() };
    follow_feature(&focus, &d, seconds) * look::react_gain(l)
}

// ---------- targets ----------

fn find_effect<'a>(comp: &'a Comp, id: &str) -> Option<&'a EffectInstance> {
    comp.effects().into_iter().find(|f| f.id == id)
}

/// The param an automation target drives (None if it's gone). Generator targets need the media list.
pub fn target_def(comp: &Comp, t: &AutoTarget, media: Option<&[Media]>) -> Option<ParamDef> {
    let param = t.param.as_deref().unwrap_or("");
    if let Some(m) = &t.macro_ {
        return comp.macros.iter().any(|x| &x.id == m).then(|| num("value", "Macro", 0.0, 1.0, 0.0, 0.01));
    }
    if let Some(k) = &t.look {
        return look::param_def(k);
    }
    if let Some(tr) = &t.track {
        if t.prop.as_deref() == Some("send") {
            let to = t.to.as_deref().unwrap_or("");
            return comp.track(to).filter(|r| r.is_return).map(|_| num("send", "Send", 0.0, 1.0, 0.0, 0.01));
        }
        let _ = tr;
        return Some(num("opacity", "Opacity", 0.0, 1.0, 1.0, 0.01));
    }
    if t.base.is_some() {
        return base_params().iter().find(|d| d.key == param).cloned();
    }
    if let Some(mid) = &t.media {
        let g = media?.iter().find(|m| &m.id == mid)?.generator.as_ref()?;
        return engine::generators::param_def(&g.kind, param);
    }
    let fx = find_effect(comp, t.effect.as_deref()?)?;
    effect(&fx.kind)?.params.iter().find(|d| d.key == param).cloned().or_else(|| engine::mask::param_def(param))
}

fn automatable(d: &ParamDef) -> bool {
    matches!(d.kind, Kind::Number { .. } | Kind::Enum { .. } | Kind::Bool { .. })
}

/// Map 0–1 onto a param: numbers across their range (stepped), enums by index, bools at the halfway mark.
pub fn denormalize(def: &ParamDef, v: f64) -> Value {
    let u = jmax(0.0, jmin(1.0, v));
    match &def.kind {
        Kind::Number { min, max, step, .. } => {
            let raw = min + u * (max - min);
            js_value(jmax(*min, jmin(*max, js_round(raw / step) * step)))
        }
        Kind::Enum { options, .. } => {
            let i = jmin(options.len() as f64 - 1.0, (u * options.len() as f64).floor());
            if i.is_nan() { Value::Null } else { Value::String(options[i as usize].to_string()) }
        }
        Kind::Bool { .. } => Value::Bool(u >= 0.5),
        _ => Value::Null,
    }
}

/// A param's current value as 0–1 (the inverse of denormalize).
pub fn normalize(def: &ParamDef, value: Option<&Value>) -> f64 {
    match &def.kind {
        Kind::Number { min, max, .. } => {
            let span = if max - min != 0.0 { max - min } else { 1.0 };
            (js_number(value) - min) / span
        }
        Kind::Enum { options, .. } => {
            let i = value.and_then(Value::as_str).and_then(|s| options.iter().position(|o| *o == s)).map(|i| i as f64).unwrap_or(-1.0);
            (i + 0.5) / options.len() as f64
        }
        Kind::Bool { .. } => {
            let truthy = match value {
                None | Some(Value::Null) => false,
                Some(Value::Bool(b)) => *b,
                Some(Value::Number(n)) => n.as_f64().is_some_and(|x| x != 0.0 && !x.is_nan()),
                Some(Value::String(s)) => !s.is_empty(),
                _ => true,
            };
            if truthy { 1.0 } else { 0.0 }
        }
        _ => 0.0,
    }
}

/// Every base mix in a comp (compBases), mutably: a clip's own (by clip id) and its graph's own mix nodes (by
/// node id; a missing base becomes the defaults, as in TypeScript).
fn bases_mut<'a>(comp: &'a mut Comp, id: &str) -> Vec<&'a mut Obj> {
    let mut out = Vec::new();
    for t in &mut comp.tracks {
        for k in &mut t.clips {
            if k.id == id {
                out.push(&mut k.base);
            }
            if let Some(g) = &mut k.graph {
                for n in g.nodes.iter_mut().filter(|n| n.kind == "mix" && !n.linked) {
                    let b = n.base.get_or_insert_with(|| resolve(base_params(), &Obj::new()));
                    if n.id == id {
                        out.push(b);
                    }
                }
            }
        }
    }
    out
}

fn base_value(comp: &Comp, id: &str, param: &str) -> Option<Value> {
    for t in &comp.tracks {
        for k in &t.clips {
            if k.id == id {
                return k.base.get(param).cloned();
            }
            if let Some(g) = &k.graph {
                for n in g.nodes.iter().filter(|n| n.kind == "mix" && !n.linked && n.id == id) {
                    return match &n.base {
                        Some(b) => b.get(param).cloned(),
                        None => resolve(base_params(), &Obj::new()).get(param).cloned(),
                    };
                }
            }
        }
    }
    None
}

/// A target's own value, before automation: what its slider is set to.
pub fn target_value(comp: &Comp, t: &AutoTarget) -> Option<Value> {
    let param = t.param.as_deref().unwrap_or("");
    if let Some(m) = &t.macro_ {
        return comp.macros.iter().find(|x| &x.id == m).map(|x| num_value(x.value));
    }
    if let Some(k) = &t.look {
        return Some(num_value(look::knob(comp.look.as_ref(), k)));
    }
    if let Some(tr) = &t.track {
        let tr = comp.track(tr)?;
        return Some(num_value(if t.prop.as_deref() == Some("send") { tr.send_level(t.to.as_deref().unwrap_or("")) } else { tr.opacity }));
    }
    if let Some(b) = &t.base {
        return base_value(comp, b, param);
    }
    engine::mask::get(&find_effect(comp, t.effect.as_deref()?)?.params, param)
}

/// Write a resolved value to a target (generator targets live on media items, not here).
fn write_target(out: &mut Comp, t: &AutoTarget, value: Value) {
    let param = t.param.clone().unwrap_or_default();
    if let Some(m) = &t.macro_ {
        if let Some(x) = out.macros.iter_mut().find(|x| &x.id == m) {
            x.value = value.as_f64().unwrap_or(f64::NAN);
        }
    } else if let Some(k) = &t.look {
        out.look.get_or_insert_with(Obj::new).insert(k.clone(), value);
    } else if let Some(tr) = &t.track {
        if let Some(track) = out.tracks.iter_mut().find(|x| &x.id == tr) {
            if t.prop.as_deref() == Some("send") {
                track.sends.insert(t.to.clone().unwrap_or_default(), value);
            } else {
                track.opacity = value.as_f64().unwrap_or(f64::NAN);
            }
        }
    } else if let Some(b) = &t.base {
        for base in bases_mut(out, b) {
            base.insert(param.clone(), value.clone());
        }
    } else if let Some(e) = &t.effect {
        for fx in out.effects_mut() {
            if &fx.id == e {
                engine::mask::put(&mut fx.params, &param, value.clone());
            }
        }
    }
}

// ---------- LFO animators ----------

/// An LFO animator as a modulation source: its target, the comp frames it runs over (also its time base), and
/// the key prefix that makes its random shapes its own.
#[derive(Clone, Debug)]
pub struct Animator {
    pub target: AutoTarget,
    pub lfo: Lfo,
    pub start: f64,
    pub length: f64,
    pub key: String,
}

/// Every LFO animator in a comp (generators' are resolved where they are drawn).
pub fn comp_animators(comp: &Comp) -> Vec<Animator> {
    let mut out = Vec::new();
    let mut add = |mk: &dyn Fn(&str) -> AutoTarget, anims: &Anims, start: f64, length: f64, key: &str| {
        for (p, lfo) in anims {
            out.push(Animator { target: mk(p), lfo: lfo.clone(), start, length, key: key.to_string() });
        }
    };
    for t in &comp.tracks {
        for c in &t.clips {
            add(&|p| AutoTarget::base(&c.id, p), &c.base_anim, c.start, c.length, &format!("base:{}", c.id));
            if let Some(g) = &c.graph {
                for n in g.nodes.iter().filter(|n| n.kind == "mix") {
                    add(&|p| AutoTarget::base(&n.id, p), &n.base_anim, c.start, c.length, &format!("base:{}", n.id));
                }
            }
            for fx in c.chains().into_iter().flatten() {
                add(&|p| AutoTarget::effect(&fx.id, p), &anims_of(fx.anim.as_ref()), c.start, c.length, fx.rng_key());
            }
        }
    }
    // Track inserts and the final chain run on comp time.
    let mut comp_time: Vec<&EffectInstance> = comp.tracks.iter().flat_map(|t| t.insert()).collect();
    comp_time.extend(&comp.final_chain);
    if let Some(g) = &comp.final_graph {
        comp_time.extend(g.chains().flatten());
    }
    for fx in comp_time {
        add(&|p| AutoTarget::effect(&fx.id, p), &anims_of(fx.anim.as_ref()), 0.0, comp.frames, fx.rng_key());
    }
    out
}

/// An animator's value (0–1 of the target's range) at a comp frame, or None outside its clip or window.
pub fn animator_value(a: &Animator, comp: &Comp, frame: f64, tempo: &Tempo) -> Option<f64> {
    if frame < a.start || frame >= a.start + a.length {
        return None;
    }
    let time = LfoTime { local: frame - a.start, length: a.length, fps: comp.fps, frame, tempo };
    lfo_value(&a.lfo, &time, &format!("{}:{}:{}", to_js_string(comp.seed), a.key, a.target.param.as_deref().unwrap_or("")))
}

// ---------- generators ----------

/// A generator media item as it is at a comp frame: its automation clips (curves set, audio adds), its own LFO
/// animators (comp time) and the macros mapped to it resolved into its settings, with the hash to match.
pub fn generator_at(comp: &Comp, frame: f64, patterns: &std::collections::HashMap<String, Pattern>, tempo: &Tempo, m: &Media, sampler: Option<&dyn FeatureSampler>) -> Media {
    let Some(g) = &m.generator else { return m.clone() };
    let Some(def) = generator(&g.kind) else { return m.clone() };
    let seconds = frame / comp.fps;
    let mut sets: Vec<(String, f64)> = Vec::new();
    let mut adds: Vec<(String, f64)> = Vec::new();
    let set = |v: &mut Vec<(String, f64)>, k: &str, x: f64| match v.iter_mut().find(|e| e.0 == k) {
        Some(e) => e.1 = x,
        None => v.push((k.to_string(), x)),
    };
    let get = |v: &Vec<(String, f64)>, k: &str| v.iter().find(|e| e.0 == k).map(|e| e.1);
    for tr in comp.automation.iter().filter(|t| !t.mute) {
        for c in &tr.clips {
            if c.target.media.as_deref() != Some(&m.id) || frame < c.start || frame >= c.start + c.length {
                continue;
            }
            let p = c.target.param.clone().unwrap_or_default();
            if c.kind == "curve" {
                if let Some(pat) = c.pattern.as_ref().and_then(|id| patterns.get(id)) {
                    set(&mut sets, &p, pattern_value(pat, clip_pattern_frame(c, pat, frame)));
                }
            } else if let (Some(a), Some(s)) = (&c.audio, sampler) {
                let prev = get(&adds, &p).unwrap_or(0.0);
                set(&mut adds, &p, prev + follow_looked(comp, s, a, seconds) * a.amount);
            }
        }
    }
    let time = LfoTime { local: frame, length: comp.frames, fps: comp.fps, frame, tempo };
    for (p, l) in anims_of(g.anim.clone().map(Value::Object).as_ref()) {
        if get(&sets, &p).is_some() {
            continue;
        }
        if let Some(v) = lfo_value(&l, &time, &format!("{}:gen:{}:{}", to_js_string(comp.seed), m.id, p)) {
            set(&mut sets, &p, v);
        }
    }
    for mac in &comp.macros {
        for map in &mac.maps {
            let p = map.target.param.clone().unwrap_or_default();
            if map.target.media.as_deref() != Some(&m.id) || get(&sets, &p).is_some() {
                continue;
            }
            set(&mut sets, &p, map.lo + (map.hi - map.lo) * jmax(0.0, jmin(1.0, mac.value)));
        }
    }
    if sets.is_empty() && adds.is_empty() {
        return m.clone();
    }
    let mut params = g.params.clone();
    let current = resolve(&def.params, &g.params);
    let mut keys: Vec<String> = sets.iter().map(|e| e.0.clone()).collect();
    for (k, _) in &adds {
        if !keys.contains(k) {
            keys.push(k.clone());
        }
    }
    for p in keys {
        // A colour channel (`color.r`) is a 0–255 setting written into its colour.
        let Some(d) = engine::generators::param_def(&g.kind, &p).filter(automatable) else { continue };
        let base = get(&sets, &p).unwrap_or_else(|| normalize(&d, engine::generators::param_value(&current, &p).as_ref()));
        if let Some((colour, _)) = engine::generators::channel_of(&p) {
            if !params.contains_key(colour) {
                if let Some(v) = current.get(colour) {
                    params.insert(colour.to_string(), v.clone());
                }
            }
        }
        engine::generators::set_param(&mut params, &p, denormalize(&d, base + get(&adds, &p).unwrap_or(0.0)));
    }
    let mut out = m.clone();
    let spec = out.generator.as_mut().unwrap();
    spec.params = params;
    out.hash = generator_hash(&spec.kind, &spec.params, m.width, m.height);
    out
}

/// A motion comp as it is at a comp frame: its automation clips (curves set, audio adds) and the macros mapped to
/// its properties, as drives for the renderer (which knows each property's range).
pub fn motion_at(comp: &Comp, frame: f64, patterns: &std::collections::HashMap<String, Pattern>, m: &Media, sampler: Option<&dyn FeatureSampler>) -> Media {
    if m.motion.is_none() {
        return m.clone();
    }
    let seconds = frame / comp.fps;
    let mut drives: Vec<MotionDrive> = Vec::new();
    fn at(drives: &mut Vec<MotionDrive>, k: &str) -> usize {
        match drives.iter().position(|d| d.key == k) {
            Some(i) => i,
            None => {
                drives.push(MotionDrive { key: k.to_string(), set: None, add: 0.0 });
                drives.len() - 1
            }
        }
    }
    let mut sets: Vec<(String, f64)> = vec![];
    let mut adds: Vec<(String, f64)> = vec![];
    for tr in comp.automation.iter().filter(|t| !t.mute) {
        for c in &tr.clips {
            if c.target.media.as_deref() != Some(&m.id) || frame < c.start || frame >= c.start + c.length {
                continue;
            }
            let p = c.target.param.clone().unwrap_or_default();
            if c.kind == "curve" {
                if let Some(pat) = c.pattern.as_ref().and_then(|id| patterns.get(id)) {
                    sets.push((p, pattern_value(pat, clip_pattern_frame(c, pat, frame))));
                }
            } else if let (Some(a), Some(s)) = (&c.audio, sampler) {
                adds.push((p, follow_looked(comp, s, a, seconds) * a.amount));
            }
        }
    }
    for mac in &comp.macros {
        for map in mac.maps.iter().filter(|x| x.target.media.as_deref() == Some(&m.id)) {
            let p = map.target.param.clone().unwrap_or_default();
            if !sets.iter().any(|s| s.0 == p) {
                sets.push((p, map.lo + (map.hi - map.lo) * jmax(0.0, jmin(1.0, mac.value))));
            }
        }
    }
    for (k, v) in sets {
        let i = at(&mut drives, &k);
        drives[i].set = Some(v);
    }
    for (k, v) in adds {
        let i = at(&mut drives, &k);
        drives[i].add += v;
    }
    let mut out = m.clone();
    out.motion_drive = drives;
    out
}

// ---------- seed modes ----------

fn musical_seed(mode: &SeedMode, seconds: f64, tempo: &Tempo, s: Option<&dyn FeatureSampler>, comp: &Comp) -> Option<f64> {
    match mode.kind.as_str() {
        "everyBeat" | "everyBar" => {
            let beat = ((seconds - tempo.offset) / (60.0 / tempo.bpm) + 1e-6).floor();
            let v = if mode.kind == "everyBar" { (beat / tempo.beats_per_bar).floor() } else { beat };
            Some(v.max(0.0) + 1.0)
        }
        "onset" => {
            let track = mode.extra.get("track").and_then(Value::as_str).map(String::from).or_else(|| comp.audio.iter().find(|a| !a.clips.is_empty()).map(|a| a.id.clone()));
            Some(match (track, s) {
                (Some(t), Some(s)) => s.onset_count(&t, seconds) + 1.0,
                _ => 0.0,
            })
        }
        _ => None,
    }
}

/// What the per-loop seed mode needs to know a clip's source lengths: the project's media and comps.
#[derive(Default, Clone, Copy)]
pub struct SourceLib<'a> {
    pub media: &'a [Media],
    pub comps: &'a [Comp],
}

/// Which pass of its source a clip is on at a comp frame (0 on the first): loops of its first video or nested
/// comp through the clip's end behaviour. A clip that holds, or shows only stills, is always on pass 0.
pub fn source_pass(comp: &Comp, clip: &Clip, frame: f64, lib: SourceLib) -> f64 {
    let end = clip.end.as_deref().unwrap_or("hold");
    if end == "hold" {
        return 0.0;
    }
    let mut n = 0.0;
    for s in &clip.sources {
        if let Some(mid) = &s.media {
            let Some(v) = lib.media.iter().find(|x| &x.id == mid).and_then(|m| m.video.as_ref()) else { continue };
            let total = (v.duration * comp.fps).floor().max(1.0);
            n = total - (total - 1.0).min(js_round(s.in_.unwrap_or(0.0) * comp.fps).max(0.0));
        } else if let Some(cid) = &s.comp {
            let Some(c) = lib.comps.iter().find(|x| &x.id == cid) else { continue };
            n = c.frames - (c.frames - 1.0).max(0.0).min(s.in_.unwrap_or(0.0).max(0.0));
        } else {
            continue;
        }
        break;
    }
    if n <= 0.0 {
        return 0.0;
    }
    let period = if end == "loop" { n } else { (2.0 * n - 2.0).max(1.0) };
    let f = js_round((frame - clip.start) * clip.speed.unwrap_or(1.0));
    (f / period).floor().max(0.0)
}

fn index_mode(i: f64) -> SeedMode {
    SeedMode { kind: "index".into(), n: None, i: Some(i), extra: Obj::new() }
}

/// The comp as it is at `frame`: automation clips applied (curves set, the last on the lowest track winning;
/// followers add; everything clamps), LFOs where no curve is, macros, musical and per-loop seed modes as seed
/// indices, then triggers.
pub fn apply_automation(
    comp: &Comp,
    frame: f64,
    patterns: &std::collections::HashMap<String, Pattern>,
    tempo: &Tempo,
    sampler: Option<&dyn FeatureSampler>,
    markers: &[Marker],
    lib: SourceLib,
) -> Comp {
    let seconds = frame / comp.fps;
    let mut sets: Vec<(String, AutoTarget, f64)> = Vec::new();
    let mut adds: Vec<(String, AutoTarget, f64)> = Vec::new();
    fn put(v: &mut Vec<(String, AutoTarget, f64)>, k: String, t: &AutoTarget, x: f64) {
        match v.iter_mut().find(|e| e.0 == k) {
            Some(e) => e.2 = x,
            None => v.push((k, t.clone(), x)),
        }
    }
    let get = |v: &Vec<(String, AutoTarget, f64)>, k: &str| v.iter().find(|e| e.0 == k).map(|e| e.2);
    for tr in comp.automation.iter().filter(|t| !t.mute) {
        for c in &tr.clips {
            if frame < c.start || frame >= c.start + c.length {
                continue;
            }
            let key = c.target.key();
            if c.kind == "curve" {
                if let Some(p) = c.pattern.as_ref().and_then(|id| patterns.get(id)) {
                    put(&mut sets, key, &c.target, pattern_value(p, clip_pattern_frame(c, p, frame)));
                }
            } else if let (Some(a), Some(s)) = (&c.audio, sampler) {
                let prev = get(&adds, &key).unwrap_or(0.0);
                put(&mut adds, key, &c.target, prev + follow_looked(comp, s, a, seconds) * a.amount);
            }
        }
    }
    for a in comp_animators(comp) {
        let k = a.target.key();
        if get(&sets, &k).is_some() {
            continue;
        }
        if let Some(v) = animator_value(&a, comp, frame, tempo) {
            put(&mut sets, k, &a.target, v);
        }
    }
    let musical = |c: &Comp| c.effects().iter().any(|f| ["everyBeat", "everyBar", "onset", "everyLoop"].contains(&f.seed_mode.kind.as_str()));
    let any_seed = musical(comp);
    let any_trigger = comp.triggers.iter().any(|t| t.on);
    let any_macro = comp.macros.iter().any(|m| !m.maps.is_empty());
    let any_look = look::active(comp.look.as_ref());
    if sets.is_empty() && adds.is_empty() && !any_seed && !any_trigger && !any_macro && !any_look {
        return comp.clone();
    }

    let mut out = comp.clone();
    let mut keys: Vec<(String, AutoTarget)> = sets.iter().map(|e| (e.0.clone(), e.1.clone())).collect();
    for e in &adds {
        if !keys.iter().any(|k| k.0 == e.0) {
            keys.push((e.0.clone(), e.1.clone()));
        }
    }
    for (key, target) in keys {
        let Some(def) = target_def(&out, &target, None).filter(automatable) else { continue };
        let base = match get(&sets, &key) {
            Some(v) => v,
            None => normalize(&def, target_value(&out, &target).as_ref()),
        };
        let v = denormalize(&def, base + get(&adds, &key).unwrap_or(0.0));
        write_target(&mut out, &target, v);
    }
    // Macros turn the settings mapped to them (at this frame's macro values).
    let macros = out.macros.clone();
    for mac in &macros {
        let v = jmax(0.0, jmin(1.0, mac.value));
        for map in &mac.maps {
            let key = map.target.key();
            if get(&sets, &key).is_some() || map.target.macro_.is_some() || map.target.media.is_some() {
                continue;
            }
            let Some(def) = target_def(&out, &map.target, None).filter(automatable) else { continue };
            let x = denormalize(&def, map.lo + (map.hi - map.lo) * v + get(&adds, &key).unwrap_or(0.0));
            write_target(&mut out, &map.target, x);
        }
    }
    if any_seed {
        let snapshot = out.clone();
        for fx in out.effects_mut() {
            if let Some(i) = musical_seed(&fx.seed_mode, seconds, tempo, sampler, &snapshot) {
                fx.seed_mode = index_mode(i);
            }
        }
        // Per-loop seeds count the clip's passes; off a clip (an insert, the final chain) there is no loop.
        let snapshot = out.clone();
        for t in &mut out.tracks {
            for k in &mut t.clips {
                let pass = source_pass(&snapshot, k, frame, lib);
                for fx in k.chain.iter_mut().chain(k.graph.iter_mut().flat_map(|g| g.chains_mut().flatten())) {
                    if fx.seed_mode.kind == "everyLoop" {
                        fx.seed_mode = index_mode(pass);
                    }
                }
            }
        }
        for fx in out.effects_mut() {
            if fx.seed_mode.kind == "everyLoop" {
                fx.seed_mode = index_mode(0.0);
            }
        }
    }
    // Triggers act last, so a reseed trigger wins over a musical seed mode.
    if any_trigger {
        apply_triggers(&mut out, frame, tempo, markers, sampler);
    }
    // The look (native) acts on the comp as automation left it.
    if any_look || look::active(out.look.as_ref()) {
        look::apply_look(&mut out, seconds, sampler);
    }
    out
}

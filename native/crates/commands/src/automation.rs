//! automation.ts: automation tracks and clips (curve clips play shared patterns; audio clips follow a feature of
//! an audio track), curve presets, and what an automation target is (targetDef, the engine's).

use crate::doc::*;
use crate::js::*;
use crate::timing::frames_per_beat;
use crate::*;
use engine::basemix::base_params;
use engine::params::{Kind as PKind, ParamDef, resolve};
use model::ids::uid;
use serde_json::{Value, json};

pub const PRESETS: [&str; 8] = ["flat", "ramp up", "ramp down", "sine", "triangle", "square", "saw", "random steps"];
pub use modulate::sampler::AUDIO_FEATURES;

/// What an automation target drives: its label and kind (targetDef).
pub struct TargetDef {
    pub label: String,
    pub kind: PKind,
}

impl TargetDef {
    fn of(d: &ParamDef) -> TargetDef {
        TargetDef { label: d.label.to_string(), kind: d.kind.clone() }
    }
    pub fn automatable(&self) -> bool {
        matches!(self.kind, PKind::Number { .. } | PKind::Enum { .. } | PKind::Bool { .. })
    }
    fn unit(label: String, default: f64) -> TargetDef {
        TargetDef { label, kind: PKind::Number { min: 0.0, max: 1.0, step: 0.01, default, pick: None } }
    }
}

/// A motion comp's property as an automation target: its label and its value now (0–1), for the media item and
/// the key (`mo:layer:prop:dim`). Installed by a host with motion graphics (`session::files::install_motion`).
pub type MotionTarget = fn(&Value, &str) -> Option<(String, f64)>;

static MOTION: std::sync::OnceLock<MotionTarget> = std::sync::OnceLock::new();

pub fn set_motion_target(f: MotionTarget) {
    let _ = MOTION.set(f);
}

fn motion_target(media: &[Value], t: &Value) -> Option<(String, f64)> {
    let m = media.iter().find(|m| m["id"] == t["media"]).filter(|m| m["origin"] == "motion")?;
    MOTION.get()?(m, s(t, "param"))
}

/// The param an automation target drives (None if it's gone).
pub fn target_def(comp: &Value, t: &Value, media: &[Value]) -> Option<TargetDef> {
    let param = s(t, "param");
    if has(t, "macro") {
        let m = arr(comp, "macros").iter().find(|m| m["id"] == t["macro"])?;
        return Some(TargetDef::unit(s(m, "name").to_string(), 0.0));
    }
    // The comp's look (native): a knob of it.
    if has(t, "look") {
        return modulate::look::param_def(s(t, "look")).map(|d| TargetDef::of(&d));
    }
    if has(t, "track") {
        if is(t, "prop", "send") {
            let ret = arr(comp, "tracks").iter().find(|x| x["id"] == t["to"]).filter(|r| tru(r, "return"))?;
            return Some(TargetDef::unit(format!("Send to {}", s(ret, "name")), 0.0));
        }
        return Some(TargetDef::unit("Opacity".into(), 1.0));
    }
    if has(t, "base") {
        return base_params().iter().find(|d| d.key == param).map(TargetDef::of);
    }
    if has(t, "media") {
        if let Some((label, now)) = motion_target(media, t) {
            return Some(TargetDef::unit(label, now));
        }
        let g = media.iter().find(|m| m["id"] == t["media"]).and_then(|m| given(m, "generator"))?;
        return engine::generators::param_def(s(g, "type"), param).as_ref().map(TargetDef::of);
    }
    let fx = comp_effects(comp).into_iter().find(|f| f["id"] == t["effect"])?;
    // Its own settings, its mask's, or one point of its mask's path (while that point is there).
    let own = engine::effects::effect(s(fx, "type"))?.params.iter().find(|d| d.key == param).map(TargetDef::of);
    own.or_else(|| {
        let there = engine::mask::point_key(param).is_none() || fx.get("params").and_then(Value::as_object).is_some_and(|ps| engine::mask::get(ps, param).is_some());
        engine::mask::param_def(param).filter(|_| there).as_ref().map(TargetDef::of)
    })
}

pub fn check_target(p: &Value, c: usize, t: &Value) -> R<TargetDef> {
    let d = target_def(&comps(p)[c], t, media(p)).ok_or("That automation target no longer exists in this comp.")?;
    if !d.automatable() {
        return fail(format!("{} can't be automated.", d.label));
    }
    Ok(d)
}

/// A param's current value as 0–1.
fn normalize(d: &TargetDef, v: Option<&Value>) -> f64 {
    let def = ParamDef { key: "", label: "", animatable: true, kind: d.kind.clone() };
    modulate::automation::normalize(&def, v)
}

/// A track target's own value: its opacity, or its send level.
fn track_prop(comp: &Value, t: &Value) -> Option<f64> {
    let tr = arr(comp, "tracks").iter().find(|x| x["id"] == t["track"])?;
    Some(if is(t, "prop", "send") { clamp(fd(tr.get("sends").unwrap_or(&Value::Null), s(t, "to"), 0.0), 0.0, 1.0) } else { f(tr, "opacity") })
}

/// The target's current value, normalised (so a new curve starts where the slider is). Like compBases in
/// TypeScript, it gives graph mix nodes without a base the defaults as it goes.
fn current_value(p: &mut Value, c: usize, t: &Value) -> R<f64> {
    let d = check_target(p, c, t)?;
    let comp = &comps(p)[c];
    if has(t, "macro") {
        return Ok(arr(comp, "macros").iter().find(|m| m["id"] == t["macro"]).map_or(0.0, |m| fd(m, "value", 0.0)));
    }
    if has(t, "look") {
        return Ok(modulate::look::knob(comp.get("look").and_then(Value::as_object), s(t, "look")));
    }
    if has(t, "track") {
        return Ok(track_prop(comp, t).unwrap_or(if is(t, "prop", "send") { 0.0 } else { 1.0 }));
    }
    if has(t, "base") {
        let base = comp_bases(&mut comps_mut(p)[c], &t["base"]);
        return Ok(normalize(&d, base.as_ref().and_then(|b| b.get(s(t, "param")))));
    }
    if has(t, "media") {
        if let Some((_, now)) = motion_target(media(p), t) {
            return Ok(now);
        }
        let g = media(p).iter().find(|m| m["id"] == t["media"]).and_then(|m| given(m, "generator"));
        return Ok(match g {
            Some(g) => {
                let params = engine::generators::generator(s(g, "type")).map(|d| &d.params);
                let resolved = params.map(|sc| resolve(sc, g.get("params").and_then(Value::as_object).unwrap_or(&Obj::new()))).unwrap_or_default();
                normalize(&d, engine::generators::param_value(&resolved, s(t, "param")).as_ref())
            }
            None => 0.0,
        });
    }
    let fx = comp_effects(comp).into_iter().find(|f| f["id"] == t["effect"]);
    Ok(normalize(&d, fx.and_then(|f| f.get("params")).and_then(Value::as_object).and_then(|ps| engine::mask::get(ps, s(t, "param"))).as_ref()))
}

/// The base mix with this id in a comp (a clip's, or a graph's own mix node's), as compBases finds it: every
/// unlinked mix node it passes without a base gets the defaults.
fn comp_bases(comp: &mut Value, bid: &Value) -> Option<Value> {
    let mut found = None;
    for t in arr_mut(comp, "tracks") {
        for k in arr_mut(t, "clips") {
            if found.is_none() && k["id"] == *bid {
                found = k.get("base").cloned();
            }
            if let Some(g) = k.get_mut("graph").filter(|g| g.is_object()) {
                for n in arr_mut(g, "nodes") {
                    if is(n, "kind", "mix") && !tru(n, "linked") {
                        if given(n, "base").is_none() {
                            set(n, "base", base_default());
                        }
                        if found.is_none() && n["id"] == *bid {
                            found = n.get("base").cloned();
                        }
                    }
                }
            }
        }
    }
    found
}

fn pt(t: f64, v: f64, shape: &str) -> Value {
    json!({ "t": num(t), "v": num(v), "shape": shape, "tension": 0 })
}

/// Points for a preset over `length` frames, one cycle long. `seed` makes random steps reproducible.
pub fn preset_points(preset: &str, length: f64, current: f64, seed: f64, steps: f64) -> Value {
    let l = jmax(2.0, length);
    let curve = |t: f64, v: f64, tension: f64| json!({ "t": num(t), "v": num(v), "shape": "curve", "tension": num(tension) });
    Value::Array(match preset {
        "flat" => vec![pt(0.0, current, "linear"), pt(l, current, "linear")],
        "ramp up" => vec![pt(0.0, 0.0, "linear"), pt(l, 1.0, "linear")],
        "ramp down" => vec![pt(0.0, 1.0, "linear"), pt(l, 0.0, "linear")],
        "saw" => vec![pt(0.0, 0.0, "linear"), pt(l - 1.0, 1.0, "hold"), pt(l, 0.0, "linear")],
        "triangle" => vec![pt(0.0, 0.0, "linear"), pt(l / 2.0, 1.0, "linear"), pt(l, 0.0, "linear")],
        "square" => vec![pt(0.0, 1.0, "hold"), pt(l / 2.0, 0.0, "hold"), pt(l, 1.0, "linear")],
        // Four eased segments trace a sine closely enough for automation.
        "sine" => vec![curve(0.0, 0.5, -0.4), curve(l / 4.0, 1.0, 0.4), curve(l / 2.0, 0.5, -0.4), curve(3.0 * l / 4.0, 0.0, 0.4), pt(l, 0.5, "linear")],
        _ => {
            let s0 = to_uint32(seed);
            let mut st = if s0 == 0 { 1 } else { s0 };
            let mut rnd = || {
                st = ((st as u64 * 1664525 + 1013904223) % 4294967296) as u32;
                st as f64 / 4294967296.0
            };
            let n = jmax(1.0, steps);
            let mut out = vec![];
            let mut i = 0.0;
            while i < n {
                out.push(pt(i * l / n, round(rnd() * 100.0) / 100.0, "hold"));
                i += 1.0;
            }
            let first = out[0]["v"].clone();
            out.push(json!({ "t": num(l), "v": first, "shape": "linear", "tension": 0 }));
            out
        }
    })
}

/// ToUint32.
fn to_uint32(x: f64) -> u32 {
    if !x.is_finite() {
        return 0;
    }
    (x.trunc().rem_euclid(4294967296.0)) as u32
}

fn ease(u: f64, tension: f64) -> f64 {
    if tension == 0.0 {
        return u;
    }
    let k = 1.0 + tension.abs() * 4.0;
    if tension > 0.0 { u.powf(k) } else { 1.0 - (1.0 - u).powf(k) }
}

/// A pattern's value (0–1) at frame `x`.
pub fn pattern_value(points: &[Value], x: f64) -> f64 {
    if points.is_empty() {
        return 0.0;
    }
    if x <= f(&points[0], "t") {
        return f(&points[0], "v");
    }
    for w in points.windows(2) {
        let (a, b) = (&w[0], &w[1]);
        if x < f(b, "t") {
            if is(a, "shape", "hold") || f(b, "t") == f(a, "t") {
                return f(a, "v");
            }
            let u = (x - f(a, "t")) / (f(b, "t") - f(a, "t"));
            let e = if is(a, "shape", "curve") { ease(u, f(a, "tension")) } else { u };
            return f(a, "v") + (f(b, "v") - f(a, "v")) * e;
        }
    }
    f(points.last().unwrap(), "v")
}

/// A pattern's points with a run of drawn steps written over them (the pencil tool): `steps` maps a step index to
/// its value, each step `q` frames long. The points under the run go; after it a point brings the curve back to
/// what it was there. In a looping pattern of `length` frames a run reaching the end just wraps.
pub fn draw_steps(points: &[Value], steps: &[(i64, f64)], q: f64, length: f64, looping: bool) -> Vec<Value> {
    let mut ks: Vec<(i64, f64)> = steps.to_vec();
    ks.sort_by_key(|k| k.0);
    ks.dedup_by_key(|k| k.0);
    if ks.is_empty() {
        return points.to_vec();
    }
    let (lo, hi, eps) = (ks[0].0 as f64 * q, (ks[ks.len() - 1].0 + 1) as f64 * q, 1e-6);
    let after = pattern_value(points, hi);
    let before = points.iter().rev().find(|p| f(p, "t") <= hi + eps);
    let mut out: Vec<Value> = points.iter().filter(|p| f(p, "t") < lo - eps || f(p, "t") > hi + eps).cloned().collect();
    for (k, v) in &ks {
        out.push(json!({ "t": num(*k as f64 * q), "v": num(*v), "shape": "hold", "tension": 0 }));
    }
    if !looping || hi < length - eps {
        let shape = before.map(|b| b["shape"].clone()).unwrap_or(json!("linear"));
        let tension = before.map(|b| b["tension"].clone()).unwrap_or(json!(0));
        out.push(json!({ "t": num(hi), "v": num(after), "shape": shape, "tension": tension }));
    }
    sort_by_num(&mut out, "t");
    out
}

/// An automation track by id: (comp, track).
pub fn locate_auto_track(p: &Value, tid: &str) -> R<(usize, usize)> {
    for (ci, c) in comps(p).iter().enumerate() {
        if let Some(i) = arr(c, "automation").iter().position(|t| is(t, "id", tid)) {
            return Ok((ci, i));
        }
    }
    fail(format!("No automation track {tid}."))
}

/// An automation clip by id: (comp, track, clip).
pub fn locate_auto_clip(p: &Value, kid: &str) -> R<(usize, usize, usize)> {
    for (ci, c) in comps(p).iter().enumerate() {
        for (ti, t) in arr(c, "automation").iter().enumerate() {
            if let Some(i) = arr(t, "clips").iter().position(|k| is(k, "id", kid)) {
                return Ok((ci, ti, i));
            }
        }
    }
    fail(format!("No automation clip {kid}."))
}

pub(crate) fn auto_clips(p: &mut Value, c: usize, t: usize) -> &mut Vec<Value> {
    arr_mut(&mut p["comps"][c]["automation"][t], "clips")
}

fn auto_clip(p: &mut Value, c: usize, t: usize, k: usize) -> &mut Value {
    &mut p["comps"][c]["automation"][t]["clips"][k]
}

pub(crate) fn settle(clips: &mut Vec<Value>, keep: &str) {
    let Some(k) = clips.iter().find(|c| is(c, "id", keep)) else { return };
    let (ks, ke) = (f(k, "start"), end(k));
    let mut i = clips.len();
    while i > 0 {
        i -= 1;
        if is(&clips[i], "id", keep) {
            continue;
        }
        let (cs, ce) = (f(&clips[i], "start"), end(&clips[i]));
        if ce <= ks || cs >= ke {
            continue;
        }
        if cs >= ks && ce <= ke {
            clips.remove(i);
        } else if cs < ks && ce > ke {
            let mut tail = clips[i].clone();
            set(&mut tail, "id", json!(uid("auto")));
            set(&mut tail, "start", num(ke));
            set(&mut tail, "length", num(ce - ke));
            let off = fd(&clips[i], "offset", 0.0) + (ke - cs);
            set(&mut tail, "offset", num(off));
            clips.push(tail);
            set(&mut clips[i], "length", num(ks - cs));
        } else if cs < ks {
            set(&mut clips[i], "length", num(ks - cs));
        } else {
            let off = fd(&clips[i], "offset", 0.0) + (ke - cs);
            set(&mut clips[i], "offset", num(off));
            set(&mut clips[i], "length", num(ce - ke));
            set(&mut clips[i], "start", num(ke));
        }
    }
    sort_by_num(clips, "start");
}

/// How many clips share a pattern (2+ means linked).
pub fn pattern_uses(p: &Value, pid: &str) -> usize {
    comps(p).iter().map(|c| arr(c, "automation").iter().map(|t| arr(t, "clips").iter().filter(|k| is(k, "pattern", pid)).count()).sum::<usize>()).sum()
}

/// Remove the patterns no clip uses any more.
pub fn prune_patterns(p: &mut Value) {
    let used: Vec<String> = comps(p).iter().flat_map(|c| arr(c, "automation").iter().flat_map(|t| arr(t, "clips").iter().filter_map(|k| so(k, "pattern").filter(|x| !x.is_empty()).map(str::to_string)))).collect();
    if let Some(pats) = p.get_mut("patterns").and_then(Value::as_object_mut) {
        pats.retain(|k, _| used.contains(k));
    }
}

fn pattern_len(p: &Value, c: usize, beats: Option<f64>, clip_len: f64) -> f64 {
    match beats.filter(|b| *b != 0.0 && !b.is_nan()) {
        Some(b) => jmax(2.0, round(b * frames_per_beat(&p["tempo"], f(&comps(p)[c], "fps")))),
        None => clip_len,
    }
}

const DRIVE_SHAPE: &str = "{track, feature?, amount?, attack?, release?, invert?}";

pub(crate) fn register(r: &mut Reg) {
    r.def("auto.addTrack", "Add an automation track to a comp. Returns its id.", vec![str_("comp", "Comp id"), str_opt("name", "Name")], |p, a| {
        let ci = comp_ix(p, s(a, "comp"))?;
        let n = arr(&comps(p)[ci], "automation").len();
        let tid = uid("autotrk");
        let name = given(a, "name").cloned().unwrap_or_else(|| json!(format!("Automation {}", n + 1)));
        arr_mut(&mut comps_mut(p)[ci], "automation").push(json!({ "id": tid, "name": name, "mute": false, "clips": [] }));
        Ok(Some(json!(tid)))
    });
    r.def("auto.removeTrack", "Remove an automation track and its clips.", vec![str_("track", "Automation track id")], |p, a| {
        let (c, t) = locate_auto_track(p, s(a, "track"))?;
        arr_mut(&mut comps_mut(p)[c], "automation").remove(t);
        prune_patterns(p);
        Ok(None)
    });
    r.def("auto.setTrack", "Rename or mute an automation track.", vec![str_("track", "Automation track id"), str_opt("name", "Name"), bool_opt("mute", "Muted")], |p, a| {
        let (c, t) = locate_auto_track(p, s(a, "track"))?;
        let tr = &mut p["comps"][c]["automation"][t];
        for k in ["name", "mute"] {
            if let Some(v) = a.get(k) {
                set(tr, k, v.clone());
            }
        }
        Ok(None)
    });
    r.def(
        "auto.addClip",
        "Add an automation clip driving a param. kind \"curve\" plays a new pattern (from a preset, cycling every `beats` beats; default: flat at the current value); kind \"audio\" follows an audio track. Returns its id.",
        vec![
            str_("track", "Automation track id"),
            int_("start", "First frame", 0.0),
            int_("length", "Length in frames", 1.0),
            json_("target", "What it drives", "{effect:id, param} | {base:clipId, param} | {track:id, prop:\"opacity\"} | {track:id, prop:\"send\", to:returnId} | {media:generatorId, param}"),
            enum_("kind", "curve or audio", &["curve", "audio"]),
            enum_opt("preset", "Curve preset", &PRESETS),
            num_opt("beats", "Preset cycle length in beats (default: the whole clip)", 0.0625, NO),
            json_opt("audio", "Audio drive", DRIVE_SHAPE),
        ],
        |p, a| {
            let (c, t) = locate_auto_track(p, s(a, "track"))?;
            let target = a["target"].clone();
            check_target(p, c, &target)?;
            let mut clip = json!({ "id": uid("auto"), "start": a["start"], "length": a["length"], "target": target, "kind": a["kind"] });
            if is(a, "kind", "curve") {
                let beats = given(a, "beats").map(|b| nf(Some(b)));
                let len = pattern_len(p, c, beats, f(a, "length"));
                let pid = uid("pat");
                let cur = current_value(p, c, &target)?;
                let pat = json!({ "id": pid, "length": num(len), "points": preset_points(so(a, "preset").unwrap_or("flat"), len, cur, f(a, "start") + 1.0, 4.0) });
                obj_mut(p, "patterns").insert(pid.clone(), pat);
                set(&mut clip, "pattern", json!(pid));
                set(&mut clip, "loop", json!(beats.is_some_and(|b| b != 0.0 && !b.is_nan())));
            } else {
                let mut drive = json!({ "feature": "level", "amount": 0.5, "attack": 10, "release": 150, "invert": false });
                if let Some(o) = a.get("audio").and_then(Value::as_object) {
                    for (k, v) in o {
                        set(&mut drive, k, v.clone());
                    }
                }
                let audio = arr(&comps(p)[c], "audio");
                if !tru(&drive, "track") {
                    let first = audio.iter().find(|t| !arr(t, "clips").is_empty()).map(|t| t["id"].clone()).unwrap_or(json!(""));
                    set(&mut drive, "track", first);
                }
                if !audio.iter().any(|t| t["id"] == drive["track"]) {
                    return fail("Audio automation needs an audio track to follow.");
                }
                if !drive["feature"].as_str().is_some_and(|x| AUDIO_FEATURES.contains(&x)) {
                    return fail(format!("Unknown audio feature {}.", tpl(drive.get("feature"))));
                }
                set(&mut clip, "audio", drive);
            }
            let kid = clip["id"].clone();
            auto_clips(p, c, t).push(clip);
            settle(auto_clips(p, c, t), kid.as_str().unwrap());
            Ok(Some(kid))
        },
    );
    r.def(
        "auto.moveClip",
        "Move an automation clip to a start frame, optionally onto another automation track of the same comp.",
        vec![str_("clip", "Automation clip id"), int_("start", "First frame", 0.0), str_opt("track", "Destination automation track")],
        |p, a| {
            let (c, t, k) = locate_auto_clip(p, s(a, "clip"))?;
            set(auto_clip(p, c, t, k), "start", a["start"].clone());
            let mut dest = t;
            if tru(a, "track") && !is(&p["comps"][c]["automation"][t], "id", s(a, "track")) {
                let (dc, dt) = locate_auto_track(p, s(a, "track"))?;
                if dc != c {
                    return fail("Automation clips move within one comp.");
                }
                let moved = auto_clips(p, c, t).remove(k);
                auto_clips(p, dc, dt).push(moved);
                dest = dt;
            }
            settle(auto_clips(p, c, dest), s(a, "clip"));
            Ok(None)
        },
    );
    r.def(
        "auto.trimClip",
        "Move an automation clip edge. Trimming the start moves where the clip reads its pattern, so the curve stays put.",
        vec![str_("clip", "Automation clip id"), enum_("edge", "Which edge", &["start", "end"]), int_("frame", "Frame", 0.0)],
        |p, a| {
            let (c, t, k) = locate_auto_clip(p, s(a, "clip"))?;
            let fr = f(a, "frame");
            let clip = auto_clip(p, c, t, k);
            let (cs, ce) = (f(clip, "start"), end(clip));
            if is(a, "edge", "end") {
                set(clip, "length", num(jmax(1.0, fr - cs)));
            } else {
                let ns = jmax(0.0, jmin(fr, ce - 1.0));
                let off = fd(clip, "offset", 0.0) + (ns - cs);
                set(clip, "offset", num(off));
                set(clip, "start", num(ns));
                set(clip, "length", num(ce - ns));
            }
            settle(auto_clips(p, c, t), s(a, "clip"));
            Ok(None)
        },
    );
    r.def(
        "auto.splitClip",
        "Split an automation clip at a frame (both halves share the pattern). Returns the second part's id.",
        vec![str_("clip", "Automation clip id"), int_("frame", "Frame", 0.0)],
        |p, a| {
            let (c, t, k) = locate_auto_clip(p, s(a, "clip"))?;
            let fr = f(a, "frame");
            let clips = auto_clips(p, c, t);
            let (cs, ce) = (f(&clips[k], "start"), end(&clips[k]));
            if fr <= cs || fr >= ce {
                return fail("The split frame must be inside the clip.");
            }
            let mut second = clips[k].clone();
            set(&mut second, "id", json!(uid("auto")));
            set(&mut second, "start", num(fr));
            set(&mut second, "length", num(ce - fr));
            let off = fd(&clips[k], "offset", 0.0) + (fr - cs);
            set(&mut second, "offset", num(off));
            set(&mut clips[k], "length", num(fr - cs));
            let sid = second["id"].clone();
            clips.push(second);
            sort_by_num(clips, "start");
            Ok(Some(sid))
        },
    );
    r.def("auto.removeClip", "Remove an automation clip.", vec![str_("clip", "Automation clip id")], |p, a| {
        let (c, t, k) = locate_auto_clip(p, s(a, "clip"))?;
        auto_clips(p, c, t).remove(k);
        prune_patterns(p);
        Ok(None)
    });
    r.def(
        "auto.setClip",
        "Change an automation clip: its target, looping, pattern offset, or audio drive settings (merged).",
        vec![
            str_("clip", "Automation clip id"),
            json_opt("target", "New target", "AutoTarget"),
            bool_opt("loop", "Repeat the pattern"),
            int_opt("offset", "Frames into the pattern where the clip starts", 0.0),
            json_opt("audio", "Audio drive changes", "Partial<AudioDrive>"),
        ],
        |p, a| {
            let (c, t, k) = locate_auto_clip(p, s(a, "clip"))?;
            if tru(a, "target") {
                check_target(p, c, &a["target"])?;
                set(auto_clip(p, c, t, k), "target", a["target"].clone());
            }
            let clip = auto_clip(p, c, t, k);
            for key in ["loop", "offset"] {
                if let Some(v) = a.get(key) {
                    set(clip, key, v.clone());
                }
            }
            if tru(a, "audio") {
                if !is(clip, "kind", "audio") || !tru(clip, "audio") {
                    return fail("Only audio automation clips have audio settings.");
                }
                let merged = spread(clip.get("audio"), a.get("audio"));
                set(clip, "audio", merged);
                if !clip["audio"]["feature"].as_str().is_some_and(|x| AUDIO_FEATURES.contains(&x)) {
                    return fail(format!("Unknown audio feature {}.", tpl(clip["audio"].get("feature"))));
                }
            }
            Ok(None)
        },
    );
    r.def(
        "auto.setPoints",
        "Replace the points of an automation clip's pattern (every linked copy changes). Points are {t (frames), v (0–1), shape, tension}.",
        vec![str_("clip", "Curve automation clip id"), json_("points", "Points", "CurvePoint[]"), int_opt("length", "Pattern length in frames", 1.0)],
        |p, a| {
            let (c, t, k) = locate_auto_clip(p, s(a, "clip"))?;
            let pid = s(auto_clip(p, c, t, k), "pattern").to_string();
            if pid.is_empty() || given(&p["patterns"], &pid).is_none() {
                return fail("Only curve automation clips have points.");
            }
            let mut pts: Vec<Value> = arr(a, "points")
                .iter()
                .map(|q| {
                    let shape = q.get("shape").and_then(Value::as_str).filter(|x| ["linear", "hold", "curve"].contains(x)).unwrap_or("linear");
                    let tension = js_number(q.get("tension"));
                    let tension = if tension.is_nan() || tension == 0.0 { 0.0 } else { tension };
                    json!({
                        "t": num(jmax(0.0, js_number(q.get("t")))), "v": num(clamp(js_number(q.get("v")), 0.0, 1.0)),
                        "shape": shape, "tension": num(clamp(tension, -1.0, 1.0)),
                    })
                })
                .collect();
            if pts.is_empty() {
                return fail("A curve needs at least one point.");
            }
            sort_by_num(&mut pts, "t");
            let pat = &mut p["patterns"][&pid];
            set(pat, "points", Value::Array(pts));
            if let Some(l) = a.get("length") {
                set(pat, "length", l.clone());
            }
            Ok(None)
        },
    );
    r.def(
        "auto.preset",
        "Replace an automation clip's curve with a preset, cycling every `beats` beats (looped), or once over the clip.",
        vec![
            str_("clip", "Curve automation clip id"),
            enum_("preset", "Preset", &PRESETS),
            num_opt("beats", "Cycle length in beats", 0.0625, NO),
            int_opt("steps", "Random steps per cycle", 1.0),
        ],
        |p, a| {
            let (c, t, k) = locate_auto_clip(p, s(a, "clip"))?;
            let clip = auto_clip(p, c, t, k).clone();
            let pid = s(&clip, "pattern").to_string();
            if pid.is_empty() || given(&p["patterns"], &pid).is_none() {
                return fail("Only curve automation clips have a curve.");
            }
            let beats = given(a, "beats").map(|b| nf(Some(b)));
            let len = pattern_len(p, c, beats, f(&clip, "length"));
            set(&mut p["patterns"][&pid], "length", num(len));
            let cur = current_value(p, c, &clip["target"])?;
            let pts = preset_points(s(a, "preset"), len, cur, f(&clip, "start") + 1.0, fd(a, "steps", 4.0));
            set(&mut p["patterns"][&pid], "points", pts);
            let clip = auto_clip(p, c, t, k);
            set(clip, "loop", json!(beats.is_some_and(|b| b != 0.0 && !b.is_nan())));
            set(clip, "offset", json!(0));
            Ok(None)
        },
    );
    r.def(
        "auto.duplicateClip",
        "Copy an automation clip (by default right after itself). Linked copies share the pattern; unlinked get their own copy. Returns the new id.",
        vec![str_("clip", "Automation clip id"), int_opt("start", "First frame", 0.0), bool_opt("linked", "Share the pattern (default true)")],
        |p, a| {
            let (c, t, k) = locate_auto_clip(p, s(a, "clip"))?;
            let clip = auto_clip(p, c, t, k).clone();
            let mut copy = clip.clone();
            set(&mut copy, "id", json!(uid("auto")));
            set(&mut copy, "start", num(fd(a, "start", end(&clip))));
            if a.get("linked") == Some(&json!(false)) && tru(&clip, "pattern") {
                let mut pat = p["patterns"][s(&clip, "pattern")].clone();
                let pid = uid("pat");
                set(&mut pat, "id", json!(pid));
                obj_mut(p, "patterns").insert(pid.clone(), pat);
                set(&mut copy, "pattern", json!(pid));
            }
            let kid = copy["id"].clone();
            auto_clips(p, c, t).push(copy);
            settle(auto_clips(p, c, t), kid.as_str().unwrap());
            Ok(Some(kid))
        },
    );
    r.def(
        "auto.makeUnique",
        "Give a linked automation clip its own copy of the pattern, so editing it no longer changes the others.",
        vec![str_("clip", "Automation clip id")],
        |p, a| {
            let (c, t, k) = locate_auto_clip(p, s(a, "clip"))?;
            let clip = auto_clip(p, c, t, k);
            if !tru(clip, "pattern") {
                return Ok(None);
            }
            let old = s(clip, "pattern").to_string();
            let mut pat = p["patterns"][&old].clone();
            let pid = uid("pat");
            set(&mut pat, "id", json!(pid));
            obj_mut(p, "patterns").insert(pid.clone(), pat);
            set(auto_clip(p, c, t, k), "pattern", json!(pid));
            Ok(None)
        },
    );
}

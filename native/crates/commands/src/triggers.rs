//! triggers.ts: add, change and remove a comp's triggers.

use crate::doc::*;
use crate::js::*;
use crate::*;
use model::ids::uid;
use serde_json::{Value, json};

/// The last four are native only: detected kicks, snares and hats (transients by band) and bars (downbeats) of a track's sound.
pub const TRIGGER_SOURCES: [&str; 10] = ["onset", "beat", "bar", "marker", "midi note", "osc", "kick", "snare", "hat", "downbeat"];
pub const TRIGGER_ACTIONS: [&str; 6] = ["reseed", "toggle", "gate", "recipe", "resample", "take"];
const SHAPE: &str = "{on?, source?: \"onset\"|\"beat\"|\"bar\"|\"marker\", track?, every?, chance?, action?: \"reseed\"|\"toggle\"|\"gate\"|\"recipe\"|\"resample\"|\"take\", effect?, clip?, recipes?: string[], hold?}";

fn locate_trigger(p: &Value, tid: &str) -> R<(usize, usize)> {
    for (ci, c) in comps(p).iter().enumerate() {
        if let Some(i) = arr(c, "triggers").iter().position(|t| is(t, "id", tid)) {
            return Ok((ci, i));
        }
    }
    fail(format!("No trigger {tid}."))
}

/// `Math.round(Number(v))`, with `|| d` (NaN and 0 fall back).
fn int_or(v: Option<&Value>, d: f64) -> f64 {
    let x = js_number(v);
    if x.is_nan() || x == 0.0 { d } else { round(x) }
}

/// Validate a trigger against the project: its target must exist and suit the action.
fn clean(p: &mut Value, t: &Value) -> R<Value> {
    let (source, action) = (t.get("source"), t.get("action"));
    if !source.and_then(Value::as_str).is_some_and(|x| TRIGGER_SOURCES.contains(&x)) {
        return fail(format!("Unknown trigger source \"{}\".", tpl(source)));
    }
    if !action.and_then(Value::as_str).is_some_and(|x| TRIGGER_ACTIONS.contains(&x)) {
        return fail(format!("Unknown trigger action \"{}\".", tpl(action)));
    }
    let (source, action) = (s(t, "source"), s(t, "action"));
    let every = jmax(1.0, int_or(t.get("every"), 1.0));
    let chance = match t.get("chance").and_then(Value::as_f64).filter(|v| v.is_finite()) {
        Some(c) => clamp(c, 0.0, 1.0),
        None => 1.0,
    };
    let mut out = json!({ "id": t["id"], "on": t.get("on") != Some(&json!(false)), "source": source, "action": action, "every": num(every), "chance": num(chance) });
    if source == "onset" && tru(t, "track") {
        set(&mut out, "track", t["track"].clone());
    }
    if source == "midi note" {
        if given(t, "note").is_some() {
            set(&mut out, "note", num(clamp(round(js_number(t.get("note"))), 0.0, 127.0)));
        }
        if given(t, "channel").is_some() {
            set(&mut out, "channel", num(clamp(round(js_number(t.get("channel"))), 1.0, 16.0)));
        }
    }
    if source == "osc" {
        let addr = so(t, "address").filter(|a| a.starts_with('/')).unwrap_or("/moshpit/hit");
        set(&mut out, "address", json!(addr));
    }
    if matches!(action, "recipe" | "resample" | "take") {
        if tru(t, "clip") {
            locate_clip(p, &tpl(t.get("clip")))?;
            set(&mut out, "clip", t["clip"].clone());
        }
        if action == "recipe" {
            let rs: Vec<Value> = arr(t, "recipes").iter().filter(|r| r.as_str().is_some_and(is_recipe)).cloned().collect();
            set(&mut out, "recipes", Value::Array(rs));
        }
    } else {
        if tru(t, "effect") {
            locate_effect(p, &tpl(t.get("effect")))?;
            set(&mut out, "effect", t["effect"].clone());
        }
        if action == "gate" {
            set(&mut out, "hold", num(jmax(1.0, int_or(t.get("hold"), 4.0))));
        }
    }
    Ok(out)
}

pub(crate) fn register(r: &mut Reg) {
    r.def(
        "trigger.add",
        "Add a trigger to a comp: on onsets, beats, bars or markers, reseed/toggle/gate an effect, step a clip through recipes or its takes, or resample a clip.",
        vec![str_("comp", "Comp id"), json_opt("trigger", "Trigger settings", SHAPE)],
        |p, a| {
            let ci = comp_ix(p, s(a, "comp"))?;
            let tid = uid("trg");
            let base = json!({ "id": tid, "on": true, "source": "beat", "every": 1, "chance": 1, "action": "reseed" });
            let t = clean(p, &spread(Some(&base), given(a, "trigger")))?;
            arr_mut(&mut comps_mut(p)[ci], "triggers").push(t);
            Ok(Some(json!(tid)))
        },
    );
    r.def("trigger.set", "Change a trigger (fields merge over the current ones).", vec![str_("trigger", "Trigger id"), json_("set", "Fields to change", SHAPE)], |p, a| {
        let (c, i) = locate_trigger(p, s(a, "trigger"))?;
        let cur = p["comps"][c]["triggers"][i].clone();
        let mut merged = spread(Some(&cur), a.get("set"));
        set(&mut merged, "id", cur["id"].clone());
        let t = clean(p, &merged)?;
        p["comps"][c]["triggers"][i] = t;
        Ok(None)
    });
    r.def("trigger.remove", "Remove a trigger.", vec![str_("trigger", "Trigger id")], |p, a| {
        let (c, i) = locate_trigger(p, s(a, "trigger"))?;
        let comp = &mut comps_mut(p)[c];
        arr_mut(comp, "triggers").remove(i);
        if arr(comp, "triggers").is_empty() {
            del(comp, "triggers");
        }
        Ok(None)
    });
}

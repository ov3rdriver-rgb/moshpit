//! controls.ts: MIDI and OSC mappings from a CC, a note or an OSC address to any animatable setting.

use crate::automation::target_def;
use crate::doc::*;
use crate::js::*;
use crate::*;
use model::ids::uid;
use serde_json::{Value, json};

const SOURCE: &str = "{kind:\"cc\"|\"note\", channel: 1-16, number: 0-127} | {kind:\"osc\", address:\"/path\"}";
const TARGET: &str = "{effect, param} | {base: clipId, param} | {track, prop:\"opacity\"} | {track, prop:\"send\", to: returnId} | {media: generatorId, param} | {macro: id}";

/// A readable name for a source, e.g. "CC 74 · ch 1" or "OSC /moshpit/a".
pub fn source_label(src: &Value) -> String {
    if is(src, "kind", "osc") {
        return format!("OSC {}", tpl(src.get("address")));
    }
    format!("{} {} · ch {}", if is(src, "kind", "cc") { "CC" } else { "Note" }, tpl(src.get("number")), tpl(src.get("channel")))
}

fn clean_source(src: &Value) -> R<Value> {
    if is(src, "kind", "osc") {
        let Some(addr) = so(src, "address").filter(|a| a.starts_with('/')) else { return fail("An OSC address starts with \"/\".") };
        return Ok(json!({ "kind": "osc", "address": addr }));
    }
    let kind = s(src, "kind");
    if kind != "cc" && kind != "note" {
        return fail(format!("A control source is {SOURCE}."));
    }
    let (n, ch) = (round(js_number(src.get("number"))), round(js_number(src.get("channel"))));
    if !(n >= 0.0 && n <= 127.0) || !(ch >= 1.0 && ch <= 16.0) {
        return fail("MIDI numbers are 0–127 and channels 1–16.");
    }
    Ok(json!({ "kind": kind, "channel": num(ch), "number": num(n) }))
}

/// Check a target exists and can be driven (numbers, enums, bools).
fn check_target(p: &mut Value, t: &Value) -> R<()> {
    if has(t, "effect") {
        locate_effect(p, &tpl(t.get("effect")))?;
    }
    let found = comps(p).iter().find(|x| {
        if has(t, "media") {
            true
        } else if has(t, "look") {
            is(x, "id", s(t, "comp"))
        } else if has(t, "macro") {
            arr(x, "macros").iter().any(|m| m["id"] == t["macro"])
        } else if has(t, "track") {
            arr(x, "tracks").iter().any(|k| k["id"] == t["track"])
        } else if has(t, "effect") {
            comp_effects(x).iter().any(|f| f["id"] == t["effect"])
        } else {
            arr(x, "tracks").iter().any(|k| arr(k, "clips").iter().any(|cl| cl["id"] == t["base"] || given(cl, "graph").is_some_and(|g| arr(g, "nodes").iter().any(|n| n["id"] == t["base"]))))
        }
    });
    let d = found.and_then(|c| target_def(c, t, media(p)));
    if !d.is_some_and(|d| d.automatable()) {
        return fail("That setting can't be controlled (it must be a number, choice or switch).");
    }
    Ok(())
}

fn unit(v: Option<&Value>, d: f64) -> f64 {
    let x = js_number(v);
    if x.is_finite() { clamp(x, 0.0, 1.0) } else { d }
}

pub(crate) fn register(r: &mut Reg) {
    r.def(
        "control.add",
        "Map a MIDI CC or note, or an OSC address, to a setting (MIDI-learn / OSC mapping). Returns the mapping id.",
        vec![json_("source", "What controls it", SOURCE), json_("target", "What it controls", TARGET), num_opt("min", "Bottom of the sweep (0–1)", NO, NO), num_opt("max", "Top of the sweep (0–1)", NO, NO)],
        |p, a| {
            let target = a["target"].clone();
            let source = clean_source(&a["source"])?;
            check_target(p, &target)?;
            let m = json!({ "id": uid("ctl"), "source": source, "target": target, "min": num(unit(a.get("min"), 0.0)), "max": num(unit(a.get("max"), 1.0)) });
            let mid = m["id"].clone();
            // One mapping per source and target: re-learning replaces it.
            let (ss, ts) = (stringify(&source), stringify(&target));
            let mut list: Vec<Value> = arr(p, "controls").iter().filter(|x| !(stringify(&x["source"]) == ss && stringify(&x["target"]) == ts)).cloned().collect();
            list.push(m);
            set(p, "controls", Value::Array(list));
            Ok(Some(mid))
        },
    );
    r.def("control.set", "Change a mapping's source or sweep.", vec![str_("id", "Mapping id"), json_("set", "Fields", "{source?, min?, max?}")], |p, a| {
        let i = arr(p, "controls").iter().position(|x| x["id"] == a["id"]).ok_or_else(|| format!("No mapping {}.", tpl(a.get("id"))))?;
        let o = &a["set"];
        let src = if tru(o, "source") { Some(clean_source(&o["source"])?) } else { None };
        let m = &mut arr_mut(p, "controls")[i];
        if let Some(src) = src {
            set(m, "source", src);
        }
        for k in ["min", "max"] {
            if o.get(k).is_some() {
                let v = unit(o.get(k), f(m, k));
                set(m, k, num(v));
            }
        }
        Ok(None)
    });
    r.def("control.remove", "Remove a MIDI/OSC mapping.", vec![str_("id", "Mapping id")], |p, a| {
        let list: Vec<Value> = arr(p, "controls").iter().filter(|x| x["id"] != a["id"]).cloned().collect();
        if list.is_empty() {
            del(p, "controls");
        } else {
            set(p, "controls", Value::Array(list));
        }
        Ok(None)
    });
    r.def(
        "effect.reseed",
        "Give an effect a new random look (a fresh seed key), as a live trigger hit does.",
        vec![str_("effect", "Effect instance id"), str_opt("key", "The new seed key (default: random)")],
        |p, a| {
            let (ptr, i) = locate_effect(p, s(a, "effect"))?;
            let fx = &mut arr_at_mut(p, &ptr)[i];
            let key = match given(a, "key") {
                Some(k) => k.clone(),
                None => json!(format!("{}:{}", s(fx, "id"), uid("seed"))),
            };
            set(fx, "seedKey", key);
            Ok(None)
        },
    );
}

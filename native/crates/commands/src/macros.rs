//! macros.ts: knobs of a comp that turn several settings at once, each over a range of its own.

use crate::automation::{check_target, target_def};
use crate::doc::*;
use crate::js::*;
use crate::*;
use model::ids::uid;
use serde_json::{Value, json};

/// The most macros a comp holds.
pub const MAX_MACROS: usize = 8;

fn locate_macro(p: &Value, mid: &str) -> R<(usize, usize)> {
    for (ci, c) in comps(p).iter().enumerate() {
        if let Some(i) = arr(c, "macros").iter().position(|m| is(m, "id", mid)) {
            return Ok((ci, i));
        }
    }
    fail(format!("No macro {mid}."))
}

fn same(a: &Value, b: &Value) -> bool {
    stringify(a) == stringify(b)
}

const TARGET: &str = "{effect, param} | {base: clipId, param} | {track, prop:\"opacity\"} | {track, prop:\"send\", to} | {media: generatorId, param}";

pub(crate) fn register(r: &mut Reg) {
    r.def(
        "macro.add",
        format!("Add a macro to a comp: a knob (0–1) that turns every setting mapped to it (macro.map). At most {MAX_MACROS} per comp. Returns its id."),
        vec![str_("comp", "Comp id"), str_opt("name", "Name"), num_opt("value", "Starting value 0–1", 0.0, 1.0)],
        |p, a| {
            let ci = comp_ix(p, s(a, "comp"))?;
            let c = &mut comps_mut(p)[ci];
            ensure_arr(c, "macros");
            let n = arr(c, "macros").len();
            if n >= MAX_MACROS {
                return fail(format!("A comp has at most {MAX_MACROS} macros."));
            }
            let mid = uid("macro");
            let name = given(a, "name").cloned().unwrap_or_else(|| json!(format!("Macro {}", n + 1)));
            arr_mut(c, "macros").push(json!({ "id": mid, "name": name, "value": given(a, "value").cloned().unwrap_or(json!(0)), "maps": [] }));
            Ok(Some(json!(mid)))
        },
    );
    r.def("macro.remove", "Remove a macro: the settings it turned stay where it left them.", vec![str_("macro", "Macro id")], |p, a| {
        let (c, i) = locate_macro(p, s(a, "macro"))?;
        let comp = &mut comps_mut(p)[c];
        arr_mut(comp, "macros").remove(i);
        if arr(comp, "macros").is_empty() {
            del(comp, "macros");
        }
        Ok(None)
    });
    r.def("macro.set", "Turn a macro (0–1), or rename it.", vec![str_("macro", "Macro id"), num_opt("value", "Value 0–1", 0.0, 1.0), str_opt("name", "Name")], |p, a| {
        let (c, i) = locate_macro(p, s(a, "macro"))?;
        let m = &mut p["comps"][c]["macros"][i];
        for k in ["value", "name"] {
            if let Some(v) = a.get(k) {
                set(m, k, v.clone());
            }
        }
        Ok(None)
    });
    r.def(
        "macro.map",
        "Map a setting to a macro: as the macro goes 0 → 1 the setting goes lo → hi (0–1 of its range; default the whole range). A setting maps to one macro at a time; mapping it again moves it. Macros can't map macros.",
        vec![
            str_("macro", "Macro id"),
            json_("target", "The setting", TARGET),
            num_opt("lo", "Where the setting sits at macro 0 (0–1 of its range)", 0.0, 1.0),
            num_opt("hi", "Where it sits at macro 1", 0.0, 1.0),
        ],
        |p, a| {
            let (c, i) = locate_macro(p, s(a, "macro"))?;
            let t = a["target"].clone();
            if has(&t, "macro") {
                return fail("A macro can't turn another macro: automate it with a curve instead.");
            }
            let d = check_target(p, c, &t)?;
            let comp = &mut comps_mut(p)[c];
            let old = arr(comp, "macros").iter().flat_map(|m| arr(m, "maps")).find(|x| same(&x["target"], &t)).cloned();
            for m in arr_mut(comp, "macros") {
                arr_mut(m, "maps").retain(|x| !same(&x["target"], &t));
            }
            let pick = |k: &str| given(a, k).cloned().or_else(|| old.as_ref().and_then(|o| given(o, k)).cloned());
            let lo = pick("lo").unwrap_or(json!(0));
            let hi = pick("hi").unwrap_or(json!(1));
            arr_mut(&mut comp["macros"][i], "maps").push(json!({ "target": t, "lo": lo, "hi": hi }));
            Ok(Some(json!(d.label)))
        },
    );
    r.def("macro.unmap", "Take a setting off its macro (it stays where the macro left it).", vec![str_("macro", "Macro id"), json_("target", "The setting", "AutoTarget")], |p, a| {
        let (c, i) = locate_macro(p, s(a, "macro"))?;
        let maps = arr_mut(&mut p["comps"][c]["macros"][i], "maps");
        let n = maps.len();
        maps.retain(|x| !same(&x["target"], &a["target"]));
        if maps.len() == n {
            return fail("That setting isn't mapped to this macro.");
        }
        Ok(None)
    });
}

/// Drop mappings whose setting has gone (an effect removed, a clip deleted), after any command.
pub fn prune_macros(_before: &Value, after: &mut Value, name: &str) -> R<()> {
    if name.starts_with("macro.") {
        return Ok(());
    }
    let media = after["media"].clone();
    let media = media.as_array().cloned().unwrap_or_default();
    for ci in 0..comps(after).len() {
        if given(&comps(after)[ci], "macros").is_none() {
            continue;
        }
        let comp = comps(after)[ci].clone();
        for m in arr_mut(&mut comps_mut(after)[ci], "macros") {
            arr_mut(m, "maps").retain(|x| target_def(&comp, &x["target"], &media).is_some());
        }
    }
    Ok(())
}

//! envelopes.ts: automation that drives a clip's own settings travels with the clip. After every command, automation
//! clips whose target lives in a picture clip move when it moves, split when it splits, are copied when it is
//! duplicated, and go when it is deleted. Track automation stays where it is.

use crate::automation::locate_auto_clip;
use crate::doc::*;
use crate::js::*;
use crate::*;
use serde_json::{Value, json};

/// The id of the picture clip a target lives in (an effect of its chain or graph stacks, or its base or a mix node).
fn owner_of(p: &Value, t: &Value) -> Option<String> {
    if has(t, "track") || has(t, "macro") {
        return None;
    }
    for c in comps(p) {
        for tr in arr(c, "tracks") {
            for k in arr(tr, "clips") {
                let nodes = given(k, "graph").map(|g| arr(g, "nodes"));
                if has(t, "base") && (k["id"] == t["base"] || nodes.is_some_and(|ns| ns.iter().any(|n| n["id"] == t["base"]))) {
                    return Some(id(k).to_string());
                }
                if has(t, "effect")
                    && (arr(k, "chain").iter().any(|f| f["id"] == t["effect"]) || nodes.is_some_and(|ns| ns.iter().any(|n| arr(n, "chain").iter().any(|f| f["id"] == t["effect"]))))
                {
                    return Some(id(k).to_string());
                }
            }
        }
    }
    None
}

/// The same target on another clip made from `from` (a split half or a duplicate).
fn retarget(t: &Value, from: &Value, to: &Value) -> Option<Value> {
    if has(t, "track") || has(t, "media") || has(t, "macro") {
        return None;
    }
    if has(t, "base") {
        return (t["base"] == from["id"]).then(|| json!({ "base": to["id"], "param": t["param"] }));
    }
    let i = arr(from, "chain").iter().position(|f| f["id"] == t["effect"])?;
    let fx = arr(to, "chain").get(i)?;
    Some(json!({ "effect": fx["id"], "param": t["param"] }))
}

/// A clip made from another by split or duplicate keeps its seeds.
fn made_from(candidate: &Value, from: &Value) -> bool {
    let (a, b) = (arr(candidate, "chain"), arr(from, "chain"));
    a.len() == b.len() && !b.is_empty() && a.iter().zip(b).all(|(f, o)| f.get("seedKey") == Some(given(o, "seedKey").unwrap_or(&o["id"])))
}

const REMOVES: [&str; 4] = ["clip.remove", "clip.rippleDelete", "track.remove", "track.flatten"];
const COPIES: [&str; 2] = ["clip.duplicate", "clip.paste"];

/// Ids of the automation clips in a comp whose target lives in clip `kid`.
fn envelopes(p: &Value, comp: &Value, kid: &str) -> Vec<String> {
    arr(comp, "automation").iter().flat_map(|tr| arr(tr, "clips")).filter(|k| owner_of(p, &k["target"]).as_deref() == Some(kid)).map(|k| id(k).to_string()).collect()
}

/// An automation clip of the project by id (its live value).
fn auto(p: &Value, kid: &str) -> Option<Value> {
    let (c, t, k) = locate_auto_clip(p, kid).ok()?;
    Some(p["comps"][c]["automation"][t]["clips"][k].clone())
}

pub fn sync_envelopes(before: &Value, after: &mut Value, name: &str) -> R<()> {
    if name.starts_with("auto.") {
        return Ok(());
    }
    for comp_before in comps(before) {
        let Some(ci) = comps(after).iter().position(|c| c["id"] == comp_before["id"]) else { continue };
        if !arr(comp_before, "automation").iter().any(|t| !arr(t, "clips").is_empty()) {
            continue;
        }
        let was: Vec<Value> = arr(comp_before, "tracks").iter().flat_map(|t| arr(t, "clips")).cloned().collect();
        let now: Vec<Value> = arr(&comps(after)[ci], "tracks").iter().flat_map(|t| arr(t, "clips")).cloned().collect();
        let find = |v: &[Value], kid: &str| v.iter().find(|k| is(k, "id", kid)).cloned();

        for w in &was {
            let Some(n) = find(&now, id(w)) else {
                // Deleted: its envelopes go with it (an overwrite by another clip is a delete of the clip too).
                if REMOVES.contains(&name) || name == "clip.addMedia" || name == "clip.add" {
                    for e in envelopes(before, comp_before, id(w)) {
                        let present = arr(&comps(after)[ci], "automation").iter().any(|t| arr(t, "clips").iter().any(|k| is(k, "id", &e)));
                        if present {
                            apply(after, "auto.removeClip", json!({ "clip": e }))?;
                        }
                    }
                }
                continue;
            };
            // Moved as a whole (move, slide, ripple shift): envelopes move too. A trim keeps the content, so they stay.
            if f(&n, "start") != f(w, "start") && f(&n, "length") == f(w, "length") {
                let d = f(&n, "start") - f(w, "start");
                let comp = comps(after)[ci].clone();
                for e in envelopes(after, &comp, id(&n)) {
                    let Some(k) = auto(after, &e) else { continue };
                    apply(after, "auto.moveClip", json!({ "clip": e, "start": num(jmax(0.0, f(&k, "start") + d)) }))?;
                }
            }
        }

        // New clips made from an old one: the second half of a split, or a duplicate.
        for made in &now {
            if find(&was, id(made)).is_some() {
                continue;
            }
            let Some(from) = was.iter().find(|w| made_from(made, w)) else { continue };
            let from_now = find(&now, id(from));
            let split = name == "clip.split"
                && from_now.as_ref().is_some_and(|fnw| {
                    f(fnw, "start") == f(from, "start") && f(fnw, "length") + f(made, "length") == f(from, "length") && f(made, "start") == f(fnw, "start") + f(fnw, "length")
                });
            if split {
                let fr = f(made, "start");
                let comp = comps(after)[ci].clone();
                for e in envelopes(after, &comp, id(from_now.as_ref().unwrap())) {
                    let Some(k) = auto(after, &e) else { continue };
                    let Some(target) = retarget(&k["target"], from, made) else { continue };
                    if f(&k, "start") >= fr {
                        apply(after, "auto.setClip", json!({ "clip": e, "target": target }))?;
                    } else if end(&k) > fr {
                        let second = apply(after, "auto.splitClip", json!({ "clip": e, "frame": num(fr) }))?;
                        apply(after, "auto.setClip", json!({ "clip": second, "target": target }))?;
                    }
                }
            } else if COPIES.contains(&name) {
                let d = f(made, "start") - f(from, "start");
                let comp = comps(after)[ci].clone();
                let owner = from_now.as_ref().unwrap_or(from);
                for e in envelopes(after, &comp, id(owner)) {
                    let Some(k) = auto(after, &e) else { continue };
                    let Some(target) = retarget(&k["target"], from, made) else { continue };
                    // Only the part of the envelope over the clip travels; the copy is linked (shares the pattern).
                    let (s0, s1) = (jmax(f(&k, "start"), f(from, "start")), jmin(end(&k), end(from)));
                    if s1 <= s0 {
                        continue;
                    }
                    let id2 = apply(after, "auto.duplicateClip", json!({ "clip": e, "start": num(jmax(0.0, f(&k, "start") + d)), "linked": true }))?.unwrap_or(Value::Null);
                    apply(after, "auto.setClip", json!({ "clip": id2, "target": target }))?;
                    if f(&k, "start") < f(from, "start") {
                        apply(after, "auto.trimClip", json!({ "clip": id2, "edge": "start", "frame": num(jmax(0.0, s0 + d)) }))?;
                    }
                    if end(&k) > end(from) {
                        apply(after, "auto.trimClip", json!({ "clip": id2, "edge": "end", "frame": num(jmax(s0 + d + 1.0, s1 + d)) }))?;
                    }
                }
            }
        }
    }
    Ok(())
}

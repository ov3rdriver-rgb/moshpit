//! freeze.ts: a freeze's dependency signature, everything the track's own render reads, hashed, so a frozen video
//! that no longer matches its track (stale) can be told from a fresh one. Built and stringified exactly as the
//! TypeScript does, so signatures written by the Electron app still match.

use crate::doc::*;
use crate::js::*;
use serde_json::{Value, json};
use std::collections::HashSet;

/// FNV-1a over a string's UTF-16 code units, as 8 hex digits.
fn fnv(s: &str) -> String {
    let mut h: u32 = 0x811c9dc5;
    for u in s.encode_utf16() {
        h ^= u as u32;
        h = h.wrapping_mul(0x01000193);
    }
    format!("{h:08x}")
}

/// The comps a comp's clips show, recursively.
fn nested(p: &Value, tracks: &[Value], seen: &mut HashSet<String>) -> Vec<Value> {
    let mut out = vec![];
    for t in tracks {
        for k in arr(t, "clips") {
            for src in sources_of(k) {
                if !has(src, "comp") || seen.contains(s(src, "comp")) {
                    continue;
                }
                seen.insert(s(src, "comp").to_string());
                if let Some(n) = comps(p).iter().find(|x| x["id"] == src["comp"]) {
                    out.push(n.clone());
                    out.extend(nested(p, arr(n, "tracks"), seen));
                }
            }
        }
    }
    out
}

/// What a track's own picture depends on, as a signature (see freeze.ts).
pub fn freeze_signature(p: &Value, track_id: &str) -> R<String> {
    let (ci, ti) = locate_track(p, track_id)?;
    let c = &comps(p)[ci];
    let track = track(p, ci, ti);
    let mut own = track.clone();
    for k in ["frozen", "mute", "solo", "blend", "opacity", "sends", "autoSelect", "locked"] {
        del(&mut own, k);
    }
    let mut seen: HashSet<String> = [id(c).to_string()].into();
    let uses_below = arr(track, "clips").iter().any(|k| sources_of(k).iter().any(|x| has(x, "below")));
    let below: Vec<Value> = if uses_below { arr(c, "tracks")[ti + 1..].to_vec() } else { vec![] };
    let mut tracks = vec![track.clone()];
    tracks.extend(below.iter().cloned());
    let mut nested_comps = vec![];
    for t in &tracks {
        nested_comps.extend(nested(p, std::slice::from_ref(t), &mut seen));
    }
    let (mut media_ids, mut effects, mut bases) = (vec![], HashSet::new(), HashSet::new());
    let mut collect = |ts: &[Value]| {
        for t in ts {
            for fx in arr(t, "chain") {
                effects.insert(id(fx).to_string());
            }
            for k in arr(t, "clips") {
                bases.insert(id(k).to_string());
                if let Some(g) = given(k, "graph") {
                    for n in arr(g, "nodes") {
                        bases.insert(id(n).to_string());
                    }
                }
                for fx in clip_chains(k).into_iter().flatten() {
                    effects.insert(id(fx).to_string());
                }
                for src in sources_of(k) {
                    if has(src, "media") && !media_ids.contains(&src["media"]) {
                        media_ids.push(src["media"].clone());
                    }
                }
            }
        }
    };
    collect(&tracks);
    for x in &nested_comps {
        collect(arr(x, "tracks"));
    }
    let below_ids: Vec<&Value> = below.iter().map(|t| &t["id"]).collect();
    let setting_in_scope = |t: &Value| -> bool {
        if has(t, "effect") {
            effects.contains(&tpl(t.get("effect")))
        } else if has(t, "base") {
            bases.contains(&tpl(t.get("base")))
        } else if has(t, "media") {
            media_ids.contains(&t["media"])
        } else if has(t, "macro") {
            false
        } else {
            below_ids.contains(&&t["track"])
        }
    };
    let scopes: Vec<&Value> = std::iter::once(c).chain(nested_comps.iter()).collect();
    let macros: Vec<Value> = scopes
        .iter()
        .flat_map(|x| arr(x, "macros"))
        .map(|m| {
            let mut m = m.clone();
            let maps: Vec<Value> = arr(&m, "maps").iter().filter(|x| setting_in_scope(&x["target"])).cloned().collect();
            set(&mut m, "maps", Value::Array(maps));
            m
        })
        .filter(|m| !arr(m, "maps").is_empty())
        .collect();
    let macro_ids: Vec<&Value> = macros.iter().map(|m| &m["id"]).collect();
    let in_scope = |t: &Value| if has(t, "macro") { macro_ids.contains(&&t["macro"]) } else { setting_in_scope(t) };
    let automation: Vec<Value> = scopes
        .iter()
        .flat_map(|x| arr(x, "automation"))
        .map(|tr| {
            let clips: Vec<Value> = arr(tr, "clips").iter().filter(|k| in_scope(&k["target"])).cloned().collect();
            let mut o = json!({});
            if let Some(m) = tr.get("mute") {
                set(&mut o, "mute", m.clone());
            }
            set(&mut o, "clips", Value::Array(clips));
            o
        })
        .filter(|tr| !arr(tr, "clips").is_empty())
        .collect();
    let mut patterns = Obj::new();
    for tr in &automation {
        for k in arr(tr, "clips") {
            if let Some(pid) = so(k, "pattern").filter(|x| !x.is_empty()) {
                if !patterns.contains_key(pid) {
                    if let Some(pat) = p.get("patterns").and_then(|ps| ps.get(pid)) {
                        patterns.insert(pid.to_string(), pat.clone());
                    } else {
                        patterns.insert(pid.to_string(), Value::Null);
                    }
                }
            }
        }
    }
    // A missing pattern is `undefined` in TypeScript: left out of the JSON.
    patterns.retain(|_, v| !v.is_null());
    let media: Vec<Value> = crate::doc::media(p)
        .iter()
        .filter(|m| media_ids.contains(&m["id"]))
        .map(|m| json!([m.get("id"), m.get("hash"), m.get("generator"), m.get("width"), m.get("height")]))
        .collect();
    let mut comp = json!({});
    for k in ["fps", "frames", "longSide", "aspect", "background", "seed"] {
        if let Some(v) = c.get(k) {
            set(&mut comp, k, v.clone());
        }
    }
    let mut body = json!({ "own": own, "comp": comp });
    if let Some(t) = p.get("tempo") {
        set(&mut body, "tempo", t.clone());
    }
    for (k, v) in [
        ("automation", Value::Array(automation)),
        ("patterns", Value::Object(patterns)),
        ("media", Value::Array(media)),
        ("comps", Value::Array(nested_comps)),
        ("below", Value::Array(below)),
        ("macros", Value::Array(macros)),
    ] {
        set(&mut body, k, v);
    }
    Ok(fnv(&stringify(&body)))
}

/// Whether a frozen track's video no longer matches what it would render now (fresh without a signature).
pub fn freeze_stale(p: &Value, track_id: &str) -> R<bool> {
    let (c, t) = locate_track(p, track_id)?;
    let sig = track(p, c, t).get("frozen").and_then(|z| so(z, "sig")).filter(|x| !x.is_empty()).map(str::to_string);
    Ok(match sig {
        Some(sig) => sig != freeze_signature(p, track_id)?,
        None => false,
    })
}

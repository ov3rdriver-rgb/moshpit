//! groups.ts: pre-compose. The chosen tracks move into a new nested comp and one track with a comp clip takes their
//! place; ungroup puts them back.

use crate::doc::*;
use crate::js::*;
use crate::*;
use model::ids::uid;
use serde_json::{Value, json};

/// The group clip of a track, if it is one (a single comp clip whose comp nothing else uses): the inner comp id.
pub fn group_of(p: &Value, kid: &str) -> R<Option<String>> {
    let (c, t, k) = locate_clip(p, kid)?;
    let clip = clip(p, c, t, k);
    let sources = arr(clip, "sources");
    let Some(src) = sources.first().filter(|_| sources.len() == 1) else { return Ok(None) };
    if !has(src, "comp") || src["comp"] == p["mainComp"] {
        return Ok(None);
    }
    let uses: usize = comps(p).iter().map(|c| arr(c, "tracks").iter().map(|t| arr(t, "clips").iter().filter(|k| arr(k, "sources").iter().any(|x| has(x, "comp") && x["comp"] == src["comp"])).count()).sum::<usize>()).sum();
    Ok((uses == 1).then(|| s(src, "comp").to_string()))
}

/// A comp's group comps (those its clips hold), as indices.
fn group_comps(p: &Value, c: &Value) -> Vec<usize> {
    let mut out = vec![];
    for t in arr(c, "tracks") {
        for k in arr(t, "clips") {
            if group_of(p, id(k)).ok().flatten().is_some() {
                let inner = &arr(k, "sources")[0]["comp"];
                if let Some(i) = comps(p).iter().position(|x| x["id"] == *inner).filter(|i| tru(&comps(p)[*i], "group")) {
                    out.push(i);
                }
            }
        }
    }
    out
}

/// Group comps stay twins of the comp that holds them: a change of rate, length, size or background follows.
pub fn group_twins(_before: &Value, after: &mut Value, name: &str) -> R<()> {
    if name != "comp.set" {
        return Ok(());
    }
    for ci in 0..comps(after).len() {
        let c = comps(after)[ci].clone();
        for g in group_comps(after, &c) {
            let c = comps(after)[ci].clone();
            let (w, h) = comp_size(after, &c, f(&c, "longSide"), 0);
            let gid = comps(after)[g]["id"].clone();
            let gc = &mut comps_mut(after)[g];
            for k in ["fps", "frames", "longSide"] {
                set(gc, k, c[k].clone());
            }
            set(gc, "aspect", json!(format!("{w}:{h}")));
            set(gc, "background", json!("transparent"));
            for t in arr_mut(&mut comps_mut(after)[ci], "tracks") {
                for k in arr_mut(t, "clips") {
                    if arr(k, "sources").first().is_some_and(|x| has(x, "comp") && x["comp"] == gid) {
                        set(k, "start", json!(0));
                        set(k, "length", c["frames"].clone());
                    }
                }
            }
        }
    }
    Ok(())
}

pub(crate) fn register(r: &mut Reg) {
    r.def(
        "track.group",
        "Group tracks: they move into a new comp, and a track with a clip of that comp takes their place (its chain runs on top of the group). Returns the clip id.",
        vec![str_("comp", "Comp id"), json_("tracks", "Track ids to group", "string[]"), str_opt("name", "Group name")],
        |p, a| {
            let ci = comp_ix(p, s(a, "comp"))?;
            let ids = arr(a, "tracks").clone();
            let c = &comps(p)[ci];
            let picked: Vec<Value> = arr(c, "tracks").iter().filter(|t| ids.contains(&t["id"])).cloned().collect();
            if picked.is_empty() {
                return fail("Pick at least one track to group.");
            }
            let top = arr(c, "tracks").iter().position(|t| ids.contains(&t["id"])).unwrap();
            // The inner comp is the parent's twin in size, rate and length, so frame numbers mean the same inside.
            let groups = comps(p).iter().filter(|x| is_group_name(s(x, "name"))).count();
            let (w, h) = comp_size(p, c, f(c, "longSide"), 0);
            let mut over = Obj::new();
            over.insert("group".into(), json!(true));
            for k in ["fps", "frames", "longSide"] {
                over.insert(k.into(), c[k].clone());
            }
            over.insert("aspect".into(), json!(format!("{w}:{h}")));
            over.insert("background".into(), json!("transparent"));
            over.insert("seed".into(), c["seed"].clone());
            over.insert("tracks".into(), Value::Array(picked));
            let frames = f(c, "frames");
            let name = so(a, "name").map(str::to_string).unwrap_or_else(|| format!("Group {}", groups + 1));
            let inner = new_comp(&name, over);
            let inner_id = inner["id"].clone();
            let inner_name = s(&inner, "name").to_string();
            comps_mut(p).push(inner);
            arr_mut(&mut comps_mut(p)[ci], "tracks").retain(|t| !ids.contains(&t["id"]));
            // The group clip spans the whole comp: the group is the track, its tracks show beneath it.
            let clip = new_clip(0.0, frames, json!([{ "comp": inner_id, "in": 0 }]), "mosh");
            let kid = clip["id"].clone();
            let track = new_track(&inner_name, vec![clip]);
            arr_mut(&mut comps_mut(p)[ci], "tracks").insert(top, track);
            Ok(Some(kid))
        },
    );
    r.def(
        "track.ungroup",
        "Ungroup a group clip: its tracks come back in its place and its comp goes (its chain is dropped). Returns the track ids.",
        vec![str_("clip", "Group clip id")],
        |p, a| {
            let Some(inner) = group_of(p, s(a, "clip"))? else { return fail("Only a group (a clip of a comp nothing else uses) can be ungrouped.") };
            let (c, t, k) = locate_clip(p, s(a, "clip"))?;
            let gclip = clip(p, c, t, k).clone();
            let src = &arr(&gclip, "sources")[0];
            let inn = if has(src, "in") && truthy(src.get("in")) { f(src, "in") } else { 0.0 };
            let shift = f(&gclip, "start") - inn;
            let ii = comp_ix(p, &inner)?;
            // The group clip may have moved since: its tracks move with it.
            for tr in arr_mut(&mut comps_mut(p)[ii], "tracks") {
                for k in arr_mut(tr, "clips") {
                    let v = jmax(0.0, f(k, "start") + shift);
                    set(k, "start", num(v));
                }
            }
            let inner_tracks: Vec<Value> = arr(&comps(p)[ii], "tracks")
                .iter()
                .map(|tr| {
                    let mut x = tr.clone();
                    set(&mut x, "id", json!(uid("trk")));
                    x
                })
                .collect();
            let n = inner_tracks.len();
            let old = track(p, c, t).clone();
            let outer = id(&comps(p)[c]).to_string();
            let tracks = arr_mut(&mut comps_mut(p)[c], "tracks");
            tracks.splice(t..t + 1, inner_tracks);
            if arr(&old, "clips").len() > 1 {
                let mut rest = old.clone();
                let left: Vec<Value> = arr(&old, "clips").iter().filter(|x| x["id"] != gclip["id"]).cloned().collect();
                set(&mut rest, "clips", Value::Array(left));
                tracks.insert(t + n, rest);
            }
            comps_mut(p).retain(|x| !is(x, "id", &inner));
            let c = comp_ix(p, &outer)?;
            let ids: Vec<Value> = arr(&comps(p)[c], "tracks")[t..t + n].iter().map(|x| x["id"].clone()).collect();
            Ok(Some(Value::Array(ids)))
        },
    );
}

/// `/^Group \d+$/`.
fn is_group_name(n: &str) -> bool {
    n.strip_prefix("Group ").is_some_and(|d| !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit()))
}

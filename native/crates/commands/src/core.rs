//! commands.ts: media, comps, tracks, clips, sources, base mix, effects and params, recipes, tempo, markers.

use crate::autoselect::{Ops, open_range, ripple_others};
use crate::doc::*;
use crate::js::*;
use crate::*;
use engine::basemix::base_params;
use engine::params::{Kind as PKind, resolve};
use model::ids::uid;
use serde_json::{Value, json};

pub const TRACK_BLENDS: [&str; 10] = ["normal", "screen", "multiply", "difference", "exclusion", "overlay", "hard-light", "lighter", "hue", "color-dodge"];
pub const FIT_KEYS: [&str; 5] = ["fit", "px", "py", "scale", "turn"];
pub const LFO_SHAPES: [&str; 8] = ["sine", "triangle", "saw", "ramp down", "square", "step", "noise", "random"];
pub const LFO_SYNCS: [&str; 4] = ["clip", "beat", "bar", "second"];
const SEED_MODES: [&str; 7] = ["fixed", "everyFrame", "everyN", "everyBeat", "everyBar", "onset", "everyLoop"];

/// Keep a track's clips sorted and non-overlapping, as an overwrite edit: `keep` wins, what it covers goes, what
/// it overlaps is trimmed, and a clip it lands inside is split around it.
pub fn settle(media: &Value, clips: &mut Vec<Value>, keep: &str, fps: f64) -> R<()> {
    let Some(k) = clips.iter().find(|c| is(c, "id", keep)) else { return Ok(()) };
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
            // Landed inside it: keep its head, and its tail after us (content continues where it was).
            let mut tail = clone_clip(&clips[i])?;
            set(&mut tail, "start", num(ke));
            set(&mut tail, "length", num(ce - ke));
            set(&mut clips[i], "length", num(ks - cs));
            shift_ins(media, arr_mut(&mut tail, "sources"), ke - cs, fps);
            clips.push(tail);
        } else if cs < ks {
            set(&mut clips[i], "length", num(ks - cs));
        } else {
            // Overlaps our tail: trim its head (its in-points move with it).
            shift_ins(media, arr_mut(&mut clips[i], "sources"), ke - cs, fps);
            set(&mut clips[i], "length", num(ce - ke));
            set(&mut clips[i], "start", num(ke));
        }
    }
    sort_by_num(clips, "start");
    Ok(())
}

/// Settle a track of the project in place.
pub fn settle_track(p: &mut Value, c: usize, t: usize, keep: &str) -> R<()> {
    let media = p["media"].clone();
    let fps = f(&p["comps"][c], "fps");
    settle(&media, clips_mut(p, c, t), keep, fps)
}

/// Shift every source's in-point by `frames` comp frames (seconds for videos, frames for comps), never below 0.
pub fn shift_ins(media: &Value, sources: &mut [Value], frames: f64, fps: f64) {
    for s in sources.iter_mut() {
        if has(s, "below") {
            continue;
        }
        if has(s, "media") {
            let video = media.as_array().and_then(|m| m.iter().find(|m| m["id"] == s["media"])).is_some_and(|m| tru(m, "video"));
            if video {
                set(s, "in", num(jmax(0.0, round((fd(s, "in", 0.0) + frames / fps) * 1e6) / 1e6)));
            }
        } else if s.is_object() {
            set(s, "in", num(jmax(0.0, fd(s, "in", 0.0) + frames)));
        }
    }
}

/// How many frames an edge of a picture clip can still be dragged out before the clip runs past its sources
/// (native: a longer clip only froze the last frame). Videos and nested comps end; pictures and generators don't,
/// and neither does a clip set to loop or ping-pong: those answer INFINITY. A clip of several sources goes as
/// far as its longest. The start's room is its in-points' (they can't go below zero), less what the end has left.
pub fn edge_room(media: &Value, all: &Value, clip: &Value, fps: f64, start: bool) -> f64 {
    if so(clip, "end").is_some_and(|e| e != "hold") {
        return f64::INFINITY;
    }
    let speed = jmax(0.05, fd(clip, "speed", 1.0));
    let len = f(clip, "length");
    // Each timed source: its in-point and its length, in comp frames.
    let mut timed: Vec<(f64, f64)> = vec![];
    for s in arr(clip, "sources") {
        if has(s, "below") {
            continue;
        }
        if has(s, "media") {
            let m = media.as_array().and_then(|m| m.iter().find(|m| m["id"] == s["media"]));
            if let Some(v) = m.and_then(|m| given(m, "video")) {
                timed.push((round(fd(s, "in", 0.0) * fps), jmax(1.0, (f(v, "duration") * fps).floor())));
            }
        } else if has(s, "comp") {
            if let Some(n) = all.as_array().and_then(|l| l.iter().find(|x| x["id"] == s["comp"])) {
                timed.push((fd(s, "in", 0.0), jmax(1.0, f(n, "frames"))));
            }
        }
    }
    if timed.is_empty() {
        return f64::INFINITY;
    }
    // The longest the clip can be with its in-points `shift` frames earlier.
    let longest = |shift: f64| {
        timed.iter().fold(0.0, |most, (i, total)| {
            let from = jmin(total - 1.0, jmax(0.0, i - shift));
            jmax(most, ((total - from - 1.0) / speed).floor() + 1.0)
        })
    };
    if !start {
        return jmax(0.0, longest(0.0) - len);
    }
    let mut d = timed.iter().fold(0.0, |most, (i, _)| jmax(most, *i)).floor();
    while d > 0.0 && len + d > longest(d) {
        d -= 1.0;
    }
    jmax(0.0, d)
}

/// The longest a picture clip can be before it runs past its sources, at its speed and in-points (INFINITY when
/// nothing ends: pictures, generators, a clip that loops).
pub fn media_frames(media: &Value, all: &Value, clip: &Value, fps: f64) -> f64 {
    let mut none = clip.clone();
    set(&mut none, "length", num(0.0));
    edge_room(media, all, &none, fps, false)
}

/// After a change to how a clip plays (its speed, what it does at the end): a clip left longer than its sources is
/// cut back to them, and its sound, where it sat under the picture, with it (native: it only froze the last frame).
pub fn keep_in_media(p: &mut Value, c: usize, t: usize, k: usize) {
    let (media, all, fps) = (p["media"].clone(), p["comps"].clone(), f(&comps(p)[c], "fps"));
    let clip = clip_mut(p, c, t, k);
    let (cs, len) = (f(clip, "start"), f(clip, "length"));
    let most = media_frames(&media, &all, clip, fps);
    if len <= most {
        return;
    }
    set(clip, "length", num(most));
    let link = so(clip, "link").map(str::to_string);
    for ptr in crate::audio::linked_sounds(p, link.as_deref()) {
        let snd = at_mut(p, &ptr);
        if f(snd, "start") == cs && f(snd, "length") == len {
            set(snd, "length", num(most));
        }
    }
}

/// Copy a clip with fresh ids; its effects keep their seed keys, so the copy looks the same.
pub fn clone_clip(k: &Value) -> R<Value> {
    let mut c = k.clone();
    set(&mut c, "id", json!(uid("clip")));
    let chain = arr(&c, "chain").iter().map(renew_fx).collect::<R<Vec<_>>>()?;
    set(&mut c, "chain", Value::Array(chain));
    if let Some(g) = c.get_mut("graph").filter(|g| g.is_object()) {
        for i in 0..arr(g, "nodes").len() {
            let n = &mut g["nodes"][i];
            if given(n, "chain").is_some() {
                let chain = arr(n, "chain").iter().map(renew_fx).collect::<R<Vec<_>>>()?;
                set(n, "chain", Value::Array(chain));
            }
        }
        renew_graph(g, &mut |_| uid("node"));
    }
    Ok(c)
}

/// `{...fx, id: makeInstance(fx.type).id, seedKey: fx.seedKey ?? fx.id}`.
pub fn renew_fx(fx: &Value) -> R<Value> {
    let mut o = fx.clone();
    let key = given(fx, "seedKey").cloned().unwrap_or_else(|| fx["id"].clone());
    set(&mut o, "id", make_instance(s(fx, "type"), &Obj::new())?["id"].clone());
    set(&mut o, "seedKey", key);
    Ok(o)
}

/// Give a graph's nodes fresh ids (node ids are automation targets, so they're unique project-wide).
pub fn renew_graph(g: &mut Value, next: &mut dyn FnMut(&str) -> String) {
    let nodes = arr(g, "nodes").len();
    let mut ids: Vec<(String, String)> = vec![];
    for i in 0..nodes {
        let old = id(&g["nodes"][i]).to_string();
        let new = next(&old);
        ids.push((old, new));
    }
    let lookup = |old: &str| ids.iter().find(|(o, _)| o == old).map(|(_, n)| n.clone());
    for i in 0..nodes {
        let n = &mut g["nodes"][i];
        if let Some(x) = lookup(id(n)) {
            set(n, "id", json!(x));
        }
    }
    let edges: Vec<Value> = arr(g, "edges")
        .iter()
        .map(|e| {
            let mut e = e.clone();
            for k in ["from", "to"] {
                match lookup(s(&e, k)) {
                    Some(x) => set(&mut e, k, json!(x)),
                    None => del(&mut e, k),
                }
            }
            e
        })
        .collect();
    set(g, "edges", Value::Array(edges));
}

fn media_length(p: &Value, sources: &[Value], fps: f64) -> Option<f64> {
    for s in sources {
        if has(s, "below") {
            continue;
        }
        if has(s, "media") {
            if let Some(m) = find_media(p, crate::js::s(s, "media")).filter(|m| tru(m, "video")) {
                return Some(jmax(1.0, round((f(&m["video"], "duration") - fd(s, "in", 0.0)) * fps)));
            }
        } else if let Some(c) = comps(p).iter().find(|c| c["id"] == s["comp"]) {
            return Some(jmax(1.0, f(c, "frames") - fd(s, "in", 0.0)));
        }
    }
    None
}

pub fn check_source(p: &Value, comp_id: &str, src: &Value) -> R<()> {
    if has(src, "below") {
        if src["below"] != json!(true) {
            return fail("A \"below\" source is {below: true}.");
        }
        return Ok(());
    }
    if has(src, "media") {
        let m = find_media(p, s(src, "media")).ok_or_else(|| format!("No media {}.", tpl(src.get("media"))))?;
        if tru(m, "audio") && !tru(m, "video") {
            return fail(format!("{} is audio: put it on an audio track.", s(m, "name")));
        }
    } else {
        let cid = comp_arg(p, src.get("comp"))?;
        let target = id(&comps(p)[cid]).to_string();
        if depends(p, &target, comp_id) {
            return fail("A comp cannot contain itself.");
        }
    }
    Ok(())
}

/// When a still comp (1 frame) gets its first video, it takes the video's rate and length.
fn adopt_video_timing(p: &mut Value, c: usize, sources: &[Value]) {
    if f(&p["comps"][c], "frames") > 1.0 {
        return;
    }
    let v = sources.iter().filter(|s| has(s, "media")).map(|s| find_media(p, crate::js::s(s, "media"))).find(|m| m.is_some_and(|m| tru(m, "video"))).flatten().cloned();
    let Some(v) = v else { return };
    let comp = &mut p["comps"][c];
    let old = f(comp, "frames");
    set(comp, "fps", v["video"]["fps"].clone());
    set_comp_frames(comp, f(&v["video"], "frames"), old);
}

/// Change a comp's length; clips that ran to the old end keep running to the new end.
///
/// Native (owner's call, DECISIONS.md): the clips are left alone. The TypeScript app cut every clip that ran to the
/// old end to the new one and deleted clips starting past it, so typing a length (each digit applied on its way to,
/// say, 2400) or dragging it shorter and back wrecked the timeline. Clips past the end stay where they are and
/// don't render. Only a still comp (one frame) taking a length stretches its one-frame clips over it.
pub fn set_comp_frames(c: &mut Value, frames: f64, old: f64) {
    set(c, "frames", num(frames));
    if old > 1.0 {
        return;
    }
    for t in arr_mut(c, "tracks") {
        for k in arr_mut(t, "clips") {
            if end(k) >= old {
                let l = jmax(1.0, frames - f(k, "start"));
                set(k, "length", num(l));
            }
        }
    }
}

/// Comps grow (never shrink) to fit clips placed past their end, unless they're still one-frame stills.
fn grow_comp(c: &mut Value, end: f64) {
    let frames = f(c, "frames");
    if frames > 1.0 && end > frames {
        set_comp_frames(c, end, frames);
    }
}

/// Make room at `start` on a track by pushing every clip at or after it right by `length` (the insert edit).
fn push_right(p: &mut Value, c: usize, t: usize, start: f64, length: f64) -> R<()> {
    let media = p["media"].clone();
    let fps = f(&p["comps"][c], "fps");
    open_range(clips_mut(p, c, t), start, length, &Ops::Picture { media: &media, fps })?;
    let tid = id(track(p, c, t)).to_string();
    ripple_others(p, c, &tid, start, length)
}

fn sources_arg(a: &Value, k: &str) -> R<Vec<Value>> {
    match given(a, k) {
        None => Ok(vec![]),
        Some(Value::Array(v)) => Ok(v.clone()),
        Some(_) => fail(format!("\"{k}\" must be a list of sources.")),
    }
}

/// A clip-level helper: the comp's media list and fps.
fn ctx(p: &Value, c: usize) -> (Value, f64) {
    (p["media"].clone(), f(&p["comps"][c], "fps"))
}

pub(crate) fn register(r: &mut Reg) {
    // ---------- media ----------
    r.def("media.add", "Add a media item (already probed by the host) to the project library.", vec![json_("item", "The media item", "MediaItem: {id,name,hash,width,height,origin,path?,video?}")], |p, a| {
        let item = a["item"].clone();
        if !tru(&item, "id") {
            return fail("media.add: item needs an id.");
        }
        if !media(p).iter().any(|m| m["id"] == item["id"]) {
            arr_mut(p, "media").push(item.clone());
        }
        Ok(Some(item["id"].clone()))
    });
    r.def("media.remove", "Remove a media item from the project library. Refused while any clip uses it.", vec![str_("media", "Media id")], |p, a| {
        let used = comps(p).iter().any(|c| arr(c, "tracks").iter().any(|t| arr(t, "clips").iter().any(|k| arr(k, "sources").iter().any(|s| has(s, "media") && s["media"] == a["media"]))));
        if used {
            return fail("That media is used by a clip. Remove those clips first.");
        }
        arr_mut(p, "media").retain(|m| m["id"] != a["media"]);
        Ok(None)
    });
    r.def("media.relink", "Point a media item at a new file (keeps its id, so every clip using it follows).", vec![str_("media", "Media id"), json_("item", "The replacement, freshly probed", "MediaItem")], |p, a| {
        let i = media(p).iter().position(|m| m["id"] == a["media"]).ok_or_else(|| format!("No media {}.", tpl(a.get("media"))))?;
        let mut item = spread(a.get("item"), None);
        set(&mut item, "id", a["media"].clone());
        arr_mut(p, "media")[i] = item;
        Ok(None)
    });

    // ---------- comps ----------
    r.def(
        "comp.add",
        "Add an empty comp (one track, no clips). Returns its id.",
        vec![str_opt("name", "Name"), num_opt("fps", "Frames per second", 1.0, 240.0), int_opt("frames", "Length in frames", 1.0)],
        |p, a| {
            let main = &comps(p)[comp_ix(p, s(p, "mainComp"))?];
            let name = so(a, "name").map(str::to_string).unwrap_or_else(|| format!("Comp {}", comps(p).len() + 1));
            let mut over = Obj::new();
            over.insert("fps".into(), given(a, "fps").unwrap_or(&main["fps"]).clone());
            over.insert("frames".into(), given(a, "frames").unwrap_or(&main["frames"]).clone());
            over.insert("longSide".into(), main["longSide"].clone());
            over.insert("seed".into(), main["seed"].clone());
            let c = new_comp(&name, over);
            let cid = c["id"].clone();
            comps_mut(p).push(c);
            Ok(Some(cid))
        },
    );
    r.def(
        "comp.set",
        "Change comp settings. Changing the length leaves the clips as they are (past the end they don't render).",
        vec![
            str_("comp", "Comp id"),
            str_opt("name", "Name"),
            num_opt("fps", "Frames per second", 1.0, 240.0),
            int_opt("frames", "Length in frames", 1.0),
            int_opt("longSide", "Render long side in pixels", 8.0),
            str_opt("aspect", "\"first image\" or \"W:H\""),
            enum_opt("background", "Background", &["transparent", "white", "black"]),
            int_opt("seed", "Project seed", 0.0),
        ],
        |p, a| {
            let ci = comp_ix(p, s(a, "comp"))?;
            let c = &mut comps_mut(p)[ci];
            if a.get("frames").is_some() {
                let old = f(c, "frames");
                set_comp_frames(c, f(a, "frames"), old);
            }
            for k in ["name", "fps", "longSide", "aspect", "background", "seed"] {
                if let Some(v) = a.get(k) {
                    set(c, k, v.clone());
                }
            }
            Ok(None)
        },
    );
    r.def("comp.duplicate", "Duplicate a comp with fresh ids. Returns the new id.", vec![str_("comp", "Comp id")], |p, a| {
        let src = &comps(p)[comp_ix(p, s(a, "comp"))?];
        let mut c = src.clone();
        set(&mut c, "id", json!(uid("comp")));
        set(&mut c, "name", json!(format!("{} copy", s(src, "name"))));
        // Fresh ids everywhere; remember the mapping so automation and seed keys follow their targets.
        let mut ids: Vec<(String, String)> = vec![];
        fn renew(ids: &mut Vec<(String, String)>, old: &str, next: String) -> String {
            ids.push((old.to_string(), next.clone()));
            next
        }
        fn renew_effect(fx: &mut Value, ids: &mut Vec<(String, String)>) -> R<()> {
            if given(fx, "seedKey").is_none() {
                let k = fx["id"].clone();
                set(fx, "seedKey", k);
            }
            let next = make_instance(s(fx, "type"), &Obj::new())?["id"].as_str().unwrap().to_string();
            let old = id(fx).to_string();
            set(fx, "id", json!(renew(ids, &old, next)));
            Ok(())
        }
        for t in arr_mut(&mut c, "tracks") {
            let old = id(t).to_string();
            set(t, "id", json!(renew(&mut ids, &old, uid("trk"))));
            for k in arr_mut(t, "clips") {
                let old = id(k).to_string();
                set(k, "id", json!(renew(&mut ids, &old, uid("clip"))));
                for fx in arr_mut(k, "chain") {
                    renew_effect(fx, &mut ids)?;
                }
                if let Some(g) = k.get_mut("graph").filter(|g| g.is_object()) {
                    for i in 0..arr(g, "nodes").len() {
                        let n = &mut g["nodes"][i];
                        if is(n, "kind", "stack") && !tru(n, "linked") && given(n, "chain").is_some() {
                            for fx in arr_mut(n, "chain") {
                                renew_effect(fx, &mut ids)?;
                            }
                        }
                    }
                    let mut fresh = |old: &str| renew(&mut ids, old, uid("node"));
                    renew_graph(g, &mut fresh);
                }
            }
        }
        for fx in arr_mut(&mut c, "finalChain") {
            renew_effect(fx, &mut ids)?;
        }
        for t in arr_mut(&mut c, "audio") {
            let old = id(t).to_string();
            set(t, "id", json!(renew(&mut ids, &old, uid("atrk"))));
            for k in arr_mut(t, "clips") {
                set(k, "id", json!(uid("aclip")));
            }
        }
        let get = |ids: &Vec<(String, String)>, old: &str| ids.iter().find(|(o, _)| o == old).map(|(_, n)| n.clone());
        for t in arr_mut(&mut c, "automation") {
            set(t, "id", json!(uid("autotrk")));
            for k in arr_mut(t, "clips") {
                set(k, "id", json!(uid("auto")));
                if let Some(tg) = k.get_mut("target").filter(|t| t.is_object()) {
                    for key in ["effect", "base", "track"] {
                        if tru(tg, key) {
                            let next = get(&ids, s(tg, key)).map(Value::String).unwrap_or_else(|| tg[key].clone());
                            set(tg, key, next);
                        }
                    }
                }
                if let Some(au) = k.get_mut("audio").filter(|x| truthy(Some(x))) {
                    if let Some(tv) = au.get("track").cloned() {
                        let next = tv.as_str().and_then(|t| get(&ids, t)).map(Value::String).unwrap_or(tv);
                        set(au, "track", next);
                    }
                }
            }
        }
        let cid = c["id"].clone();
        comps_mut(p).push(c);
        Ok(Some(cid))
    });
    r.def("comp.remove", "Remove a comp that no other comp uses (the main comp cannot be removed).", vec![str_("comp", "Comp id")], |p, a| {
        let target = s(a, "comp");
        if is(p, "mainComp", target) {
            return fail("The main comp cannot be removed.");
        }
        if comps(p).iter().any(|c| !is(c, "id", target) && depends(p, id(c), target)) {
            return fail("Another comp uses this comp.");
        }
        comps_mut(p).retain(|c| !is(c, "id", target));
        Ok(None)
    });
    r.def("comp.setMain", "Make a comp the main comp.", vec![str_("comp", "Comp id")], |p, a| {
        comp_ix(p, s(a, "comp"))?;
        set(p, "mainComp", a["comp"].clone());
        Ok(None)
    });

    // ---------- tracks ----------
    r.def(
        "track.add",
        "Add a track to a comp, on top unless an index is given (0 is the top). Returns its id.",
        vec![str_("comp", "Comp id"), int_opt("index", "Position, 0 = top", 0.0), str_opt("name", "Name")],
        |p, a| {
            let ci = comp_ix(p, s(a, "comp"))?;
            let n = arr(&comps(p)[ci], "tracks").len();
            let t = new_track(&so(a, "name").map(str::to_string).unwrap_or_else(|| format!("Track {}", n + 1)), vec![]);
            let tid = t["id"].clone();
            let i = (fd(a, "index", 0.0) as usize).min(n);
            arr_mut(&mut comps_mut(p)[ci], "tracks").insert(i, t);
            Ok(Some(tid))
        },
    );
    r.def("track.remove", "Remove a track and its clips (a comp keeps at least one track).", vec![str_("track", "Track id")], |p, a| {
        let (ci, ti) = locate_track(p, s(a, "track"))?;
        let tracks = arr_mut(&mut comps_mut(p)[ci], "tracks");
        if tracks.len() <= 1 {
            return fail("A comp needs at least one track.");
        }
        let gone = tracks.remove(ti);
        // A removed return takes its sends with it.
        if tru(&gone, "return") {
            let ids: Vec<Value> = arr(&comps(p)[ci], "tracks").iter().map(|t| t["id"].clone()).collect();
            for t in ids {
                apply(p, "track.send", json!({ "track": t, "to": gone["id"], "level": 0 }))?;
            }
        }
        Ok(None)
    });
    r.def(
        "track.addReturn",
        "Add a return track on top of a comp: it has no clips; it shows the tracks that send to it, at their send levels, through its own insert. Returns its id.",
        vec![str_("comp", "Comp id"), str_opt("name", "Name")],
        |p, a| {
            let ci = comp_ix(p, s(a, "comp"))?;
            let n = arr(&comps(p)[ci], "tracks").iter().filter(|t| tru(t, "return")).count();
            let name = so(a, "name").map(str::to_string).unwrap_or_else(|| format!("Return {}", (b'A' + (n % 26) as u8) as char));
            let mut t = new_track(&name, vec![]);
            set(&mut t, "return", json!(true));
            let tid = t["id"].clone();
            arr_mut(&mut comps_mut(p)[ci], "tracks").insert(0, t);
            Ok(Some(tid))
        },
    );
    r.def(
        "track.send",
        "How much of a track goes to a return track in the same comp (0 to 1; 0 removes the send). A return hears every sender, above or below it, except a track above it that mixes from the tracks below, or another return above it.",
        vec![str_("track", "Track id"), str_("to", "Return track id"), num_("level", "Send level", 0.0, 1.0)],
        |p, a| {
            let (ci, ti) = locate_track(p, s(a, "track"))?;
            let ret = arr(&comps(p)[ci], "tracks").iter().find(|t| t["id"] == a["to"]).cloned();
            if track(p, ci, ti)["id"] == a["to"] {
                return fail("A track can't send to itself.");
            }
            let level = round(f(a, "level") * 1000.0) / 1000.0;
            let t = track_mut(p, ci, ti);
            if level > 0.0 {
                let Some(ret) = ret.filter(|r| tru(r, "return")) else { return fail("Sends go to a return track of the same comp (+ Return on the timeline).") };
                obj_mut(t, "sends").insert(id(&ret).to_string(), num(level));
            } else if given(t, "sends").is_some() {
                let to = tpl(a.get("to"));
                let sends = obj_mut(t, "sends");
                sends.shift_remove(&to);
                if sends.is_empty() {
                    del(t, "sends");
                }
            }
            Ok(None)
        },
    );
    r.def(
        "track.set",
        "Set a track's name, blend, opacity, mute, solo, lock or auto-select (ripple edits, inserts and the cut at the playhead on other tracks act on it too).",
        vec![
            str_("track", "Track id"),
            str_opt("name", "Name"),
            enum_opt("blend", "Blend mode onto the tracks below", &TRACK_BLENDS),
            num_opt("opacity", "Opacity 0–1", 0.0, 1.0),
            bool_opt("mute", "Muted"),
            bool_opt("solo", "Soloed"),
            bool_opt("locked", "Locked against edits"),
            bool_opt("autoSelect", "Auto-select: follows ripple edits, inserts and the playhead cut made on other tracks"),
        ],
        |p, a| {
            let (ci, ti) = locate_track(p, s(a, "track"))?;
            let t = track_mut(p, ci, ti);
            for k in ["name", "blend", "opacity", "mute", "solo", "locked"] {
                if let Some(v) = a.get(k) {
                    set(t, k, v.clone());
                }
            }
            if a.get("autoSelect").is_some() {
                if tru(a, "autoSelect") {
                    set(t, "autoSelect", json!(true));
                } else {
                    del(t, "autoSelect");
                }
            }
            Ok(None)
        },
    );
    r.def("track.move", "Move a track up (negative) or down (positive) in the stack.", vec![str_("track", "Track id"), int_("delta", "Positions to move", NO)], |p, a| {
        let (ci, ti) = locate_track(p, s(a, "track"))?;
        let tracks = arr_mut(&mut comps_mut(p)[ci], "tracks");
        let j = clamp(ti as f64 + f(a, "delta"), 0.0, tracks.len() as f64 - 1.0) as usize;
        let t = tracks.remove(ti);
        tracks.insert(j, t);
        Ok(None)
    });

    // ---------- clips ----------
    r.def(
        "clip.add",
        "Add a mosh clip (a container: several sources, which can include {below:true}, a base mix and a chain) to a track. Length defaults to the first video or comp source, else to the end of the comp. Returns its id.",
        vec![
            str_("track", "Track id"),
            int_("start", "First frame", 0.0),
            int_opt("length", "Length in frames", 1.0),
            json_opt("sources", "Sources", "[{media:id, in?:seconds} | {comp:id, in?:frames}]"),
            str_opt("recipe", "Recipe to apply (default: none)"),
        ],
        |p, a| {
            let (ci, ti) = locate_track(p, s(a, "track"))?;
            let sources = sources_arg(a, "sources")?;
            let cid = id(&comps(p)[ci]).to_string();
            for src in &sources {
                check_source(p, &cid, src)?;
            }
            adopt_video_timing(p, ci, &sources);
            let start = f(a, "start");
            let (fps, frames) = (f(&comps(p)[ci], "fps"), f(&comps(p)[ci], "frames"));
            let length = match given(a, "length") {
                Some(v) => nf(Some(v)),
                None => media_length(p, &sources, fps).unwrap_or_else(|| jmax(1.0, frames - start)),
            };
            let mut clip = new_clip(start, length, Value::Array(sources), "mosh");
            if tru(a, "recipe") {
                let (_, base, chain) = recipe(s(a, "recipe"))?;
                set(&mut clip, "base", base);
                set(&mut clip, "chain", chain);
            }
            let kid = clip["id"].clone();
            clips_mut(p, ci, ti).push(clip);
            settle_track(p, ci, ti, kid.as_str().unwrap())?;
            let c = &mut comps_mut(p)[ci];
            let frames = f(c, "frames");
            if start + length > frames && frames > 1.0 {
                set_comp_frames(c, start + length, frames);
            }
            Ok(Some(kid))
        },
    );
    r.def("clip.remove", "Remove a clip.", vec![str_("clip", "Clip id")], |p, a| {
        let (c, t, k) = locate_clip(p, s(a, "clip"))?;
        clips_mut(p, c, t).remove(k);
        Ok(None)
    });
    r.def(
        "clip.move",
        "Move a clip to a start frame, optionally onto another track of the same comp. Clips it lands on are trimmed.",
        vec![str_("clip", "Clip id"), int_("start", "New first frame", 0.0), str_opt("track", "Destination track id")],
        |p, a| {
            let (c, t, k) = locate_clip(p, s(a, "clip"))?;
            let kid = s(a, "clip").to_string();
            set(clip_mut(p, c, t, k), "start", a["start"].clone());
            let mut dest = t;
            if tru(a, "track") && !is(track(p, c, t), "id", s(a, "track")) {
                let (dc, dt) = locate_track(p, s(a, "track"))?;
                if dc != c {
                    return fail("Clips move between tracks of the same comp only.");
                }
                let moved = clips_mut(p, c, t).remove(k);
                clips_mut(p, dc, dt).push(moved);
                dest = dt;
            }
            settle_track(p, c, dest, &kid)?;
            Ok(None)
        },
    );
    r.def(
        "clip.trim",
        "Move a clip edge to a frame. Trimming the start also moves the in-points, so the content stays put.",
        vec![str_("clip", "Clip id"), enum_("edge", "Which edge", &["start", "end"]), int_("frame", "Frame for the edge", 0.0)],
        |p, a| {
            let (c, t, k) = locate_clip(p, s(a, "clip"))?;
            let (media, fps) = ctx(p, c);
            let fr = f(a, "frame");
            // An edge stops where the clip's sources do (native).
            let room = edge_room(&media, &p["comps"], clip(p, c, t, k), fps, !is(a, "edge", "end"));
            let clip = clip_mut(p, c, t, k);
            let (cs, ce) = (f(clip, "start"), end(clip));
            if is(a, "edge", "end") {
                set(clip, "length", num(jmax(1.0, jmin(fr, ce + room) - cs)));
            } else {
                let ns = jmin(jmax(fr, cs - room), ce - 1.0);
                set(clip, "start", num(ns));
                set(clip, "length", num(ce - ns));
                shift_ins(&media, arr_mut(clip, "sources"), ns - cs, fps);
            }
            settle_track(p, c, t, s(a, "clip"))?;
            Ok(None)
        },
    );
    r.def(
        "clip.slip",
        "Slide a clip's content under it by a number of frames, keeping its position and length.",
        vec![str_("clip", "Clip id"), int_("delta", "Frames (positive shows later content)", NO)],
        |p, a| {
            let (c, t, k) = locate_clip(p, s(a, "clip"))?;
            let (media, fps) = ctx(p, c);
            shift_ins(&media, arr_mut(clip_mut(p, c, t, k), "sources"), f(a, "delta"), fps);
            Ok(None)
        },
    );
    r.def(
        "clip.split",
        "Split a clip at a comp frame into two clips. Returns the id of the second.",
        vec![str_("clip", "Clip id"), int_("frame", "Comp frame to split at", 0.0)],
        |p, a| {
            let (c, t, k) = locate_clip(p, s(a, "clip"))?;
            let (media, fps) = ctx(p, c);
            let fr = f(a, "frame");
            let clip = clip(p, c, t, k);
            let (cs, ce) = (f(clip, "start"), end(clip));
            if fr <= cs || fr >= ce {
                return fail("The split frame must be inside the clip.");
            }
            let mut second = clip.clone();
            set(&mut second, "id", json!(uid("clip")));
            // The second half keeps the same instance seeds (seedKey), so its look continues.
            let chain = arr(&second, "chain").iter().map(renew_fx).collect::<R<Vec<_>>>()?;
            set(&mut second, "chain", Value::Array(chain));
            set(&mut second, "start", num(fr));
            set(&mut second, "length", num(ce - fr));
            shift_ins(&media, arr_mut(&mut second, "sources"), fr - cs, fps);
            let first = clip_mut(p, c, t, k);
            set(first, "length", num(fr - cs));
            // The hand-over to the next clip stays with the half that touches it.
            del(first, "transition");
            let sid = second["id"].clone();
            let clips = clips_mut(p, c, t);
            clips.push(second);
            sort_by_num(clips, "start");
            Ok(Some(sid))
        },
    );
    r.def(
        "clip.addMedia",
        "Add a media clip: one media item or comp on a track, like a clip in an editor. Overwrites what it lands on, or with insert:true pushes later clips right. Length defaults to the media's length (stills: to the comp end). Returns its id.",
        vec![
            str_("track", "Track id"),
            int_("start", "First frame", 0.0),
            json_("source", "The source", "{media:id, in?:seconds} | {comp:id, in?:frames}"),
            int_opt("length", "Length in frames", 1.0),
            bool_opt("insert", "Insert (push later clips right) instead of overwriting"),
        ],
        |p, a| {
            let (ci, ti) = locate_track(p, s(a, "track"))?;
            let src = a["source"].clone();
            if has(&src, "below") {
                return fail("Only mosh clips can take the tracks below.");
            }
            let cid = id(&comps(p)[ci]).to_string();
            check_source(p, &cid, &src)?;
            adopt_video_timing(p, ci, std::slice::from_ref(&src));
            let start = f(a, "start");
            let (fps, frames) = (f(&comps(p)[ci], "fps"), f(&comps(p)[ci], "frames"));
            let length = match given(a, "length") {
                Some(v) => nf(Some(v)),
                None => media_length(p, std::slice::from_ref(&src), fps).unwrap_or_else(|| jmax(1.0, frames - start)),
            };
            if tru(a, "insert") {
                push_right(p, ci, ti, start, length)?;
            }
            let clip = new_clip(start, length, json!([src]), "media");
            let kid = clip["id"].clone();
            clips_mut(p, ci, ti).push(clip);
            settle_track(p, ci, ti, kid.as_str().unwrap())?;
            let e = arr(track(p, ci, ti), "clips").iter().map(end).fold(start + length, jmax);
            grow_comp(&mut comps_mut(p)[ci], e);
            Ok(Some(kid))
        },
    );
    r.def(
        "clip.combine",
        "Combine clips of one comp into a single mosh clip spanning them all, on the top-most of their tracks. Their sources become its sources (in-points lined up), their chains are joined in order. Returns its id.",
        vec![json_("clips", "Clip ids", "string[]")],
        |p, a| {
            let ids: Vec<String> = match a.get("clips") {
                Some(Value::Array(v)) if !v.is_empty() => v.iter().map(|x| tpl(Some(x))).collect(),
                _ => return fail("clip.combine: give at least one clip."),
            };
            let found = ids.iter().map(|i| locate_clip(p, i)).collect::<R<Vec<_>>>()?;
            let c = found[0].0;
            if found.iter().any(|x| x.0 != c) {
                return fail("Clips to combine must be in the same comp.");
            }
            let (media, fps) = ctx(p, c);
            let get = |x: &(usize, usize, usize)| clip(p, x.0, x.1, x.2);
            let start = found.iter().map(|x| f(get(x), "start")).fold(f64::INFINITY, jmin);
            let stop = found.iter().map(|x| end(get(x))).fold(f64::NEG_INFINITY, jmax);
            let top = found.iter().map(|x| x.1).min().unwrap();
            let (mut sources, mut chain) = (vec![], vec![]);
            let mut base = get(&found[0])["base"].clone();
            for x in &found {
                let k = get(x);
                for src in arr(k, "sources") {
                    if has(src, "below") {
                        sources.push(src.clone());
                        continue;
                    }
                    // Line content up with where it sat: a clip starting later shows its in-point earlier.
                    let shift = f(k, "start") - start;
                    let mut copy = src.clone();
                    let video = has(&copy, "media") && media.as_array().unwrap().iter().any(|m| m["id"] == copy["media"] && tru(m, "video"));
                    if video {
                        let v = jmax(0.0, fd(&copy, "in", 0.0) - shift / fps);
                        set(&mut copy, "in", num(v));
                    } else if has(&copy, "comp") {
                        let v = jmax(0.0, fd(&copy, "in", 0.0) - shift);
                        set(&mut copy, "in", num(v));
                    }
                    sources.push(copy);
                }
                if tru(k, "graph") {
                    return fail("Graph clips cannot be combined: turn them back into stacks first.");
                }
                chain.extend(arr(k, "chain").iter().cloned());
                if is(k, "kind", "mosh") {
                    base = k["base"].clone();
                }
            }
            for (x, kid) in found.iter().zip(&ids) {
                clips_mut(p, x.0, x.1).retain(|k| !is(k, "id", kid));
            }
            let mut combined = new_clip(start, stop - start, Value::Array(sources), "mosh");
            set(&mut combined, "base", base);
            set(&mut combined, "chain", Value::Array(chain));
            let kid = combined["id"].clone();
            clips_mut(p, c, top).push(combined);
            settle_track(p, c, top, kid.as_str().unwrap())?;
            Ok(Some(kid))
        },
    );
    r.def(
        "clip.breakApart",
        "Split a mosh clip into media clips, one per media or comp source, on the clip's track and new tracks below it. Its chain stays on the first. Returns the new clip ids.",
        vec![str_("clip", "Mosh clip id")],
        |p, a| {
            let (c, t, k) = locate_clip(p, s(a, "clip"))?;
            let clip = clip(p, c, t, k).clone();
            if !is(&clip, "kind", "mosh") {
                return fail("Only mosh clips can be broken apart.");
            }
            let sources: Vec<Value> = arr(&clip, "sources").iter().filter(|x| !has(x, "below")).cloned().collect();
            if sources.is_empty() {
                return fail("This mosh clip has no media or comp sources.");
            }
            clips_mut(p, c, t).remove(k);
            let tname = s(track(p, c, t), "name").to_string();
            let (mut ids, mut ti) = (vec![], t);
            for (i, src) in sources.into_iter().enumerate() {
                let mut tt = t;
                if i > 0 {
                    let nt = new_track(&format!("{tname} {}", i + 1), vec![]);
                    ti += 1;
                    arr_mut(&mut comps_mut(p)[c], "tracks").insert(ti, nt);
                    tt = ti;
                }
                let mut nk = new_clip(f(&clip, "start"), f(&clip, "length"), json!([src]), "media");
                set(&mut nk, "chain", if i == 0 { clip["chain"].clone() } else { json!([]) });
                let kid = nk["id"].clone();
                clips_mut(p, c, tt).push(nk);
                settle_track(p, c, tt, kid.as_str().unwrap())?;
                ids.push(kid);
            }
            Ok(Some(Value::Array(ids)))
        },
    );
    r.def(
        "clip.convert",
        "Turn a media clip into a mosh clip (keeping its source and chain), so it can take more sources and a base mix.",
        vec![str_("clip", "Clip id")],
        |p, a| {
            let (c, t, k) = locate_clip(p, s(a, "clip"))?;
            let clip = clip_mut(p, c, t, k);
            if is(clip, "kind", "mosh") {
                return Ok(None);
            }
            set(clip, "kind", json!("mosh"));
            set(clip, "base", base_of(Some(&json!({ "mode": "single", "a": 0 }))));
            Ok(None)
        },
    );
    r.def(
        "clip.duplicate",
        "Copy a clip (fresh ids, same look) to a start frame and track, by default right after itself. Returns the new id.",
        vec![str_("clip", "Clip id"), int_opt("start", "First frame (default: after the clip)", 0.0), str_opt("track", "Track id (default: same track)")],
        |p, a| {
            let (c, t, k) = locate_clip(p, s(a, "clip"))?;
            let (dc, dt) = if tru(a, "track") { locate_track(p, s(a, "track"))? } else { (c, t) };
            if dc != c {
                return fail("Duplicate within the same comp; use clip.paste across comps.");
            }
            let src = clip(p, c, t, k);
            let mut nk = clone_clip(src)?;
            let start = fd(a, "start", end(src));
            set(&mut nk, "start", num(start));
            let e = end(&nk);
            let kid = nk["id"].clone();
            clips_mut(p, dc, dt).push(nk);
            settle_track(p, dc, dt, kid.as_str().unwrap())?;
            grow_comp(&mut comps_mut(p)[c], e);
            Ok(Some(kid))
        },
    );
    r.def(
        "clip.paste",
        "Paste a copied clip (its JSON) onto a track at a frame, with fresh ids. Sources must exist in this project and not loop. Returns the new id.",
        vec![str_("track", "Track id"), int_("start", "First frame", 0.0), json_("clip", "A clip, as copied", "Clip"), bool_opt("insert", "Insert instead of overwrite")],
        |p, a| {
            let (ci, ti) = locate_track(p, s(a, "track"))?;
            let mut k = clone_clip(&a["clip"])?;
            let cid = id(&comps(p)[ci]).to_string();
            for src in arr(&k, "sources") {
                check_source(p, &cid, src)?;
            }
            set(&mut k, "start", a["start"].clone());
            if tru(a, "insert") {
                push_right(p, ci, ti, f(&k, "start"), f(&k, "length"))?;
            }
            let e = end(&k);
            let kid = k["id"].clone();
            clips_mut(p, ci, ti).push(k);
            settle_track(p, ci, ti, kid.as_str().unwrap())?;
            grow_comp(&mut comps_mut(p)[ci], e);
            Ok(Some(kid))
        },
    );
    r.def(
        "clip.rippleDelete",
        "Delete a clip and pull every later clip on its track left to close the gap. Auto-selected tracks lose the same frames.",
        vec![str_("clip", "Clip id")],
        |p, a| {
            let (c, t, k) = locate_clip(p, s(a, "clip"))?;
            let gone = clips_mut(p, c, t).remove(k);
            let (ge, gl) = (end(&gone), f(&gone, "length"));
            for k in clips_mut(p, c, t) {
                if f(k, "start") >= ge {
                    let v = f(k, "start") - gl;
                    set(k, "start", num(v));
                }
            }
            let tid = id(track(p, c, t)).to_string();
            ripple_others(p, c, &tid, ge, -gl)?;
            Ok(None)
        },
    );
    r.def(
        "gap.close",
        "Close the empty gap on a track that contains a frame, pulling later clips left. Auto-selected tracks lose the same frames.",
        vec![str_("track", "Track id"), int_("frame", "A frame inside the gap", 0.0)],
        |p, a| {
            let (c, t) = locate_track(p, s(a, "track"))?;
            let fr = f(a, "frame");
            let clips = arr(track(p, c, t), "clips");
            if clips.iter().any(|k| fr >= f(k, "start") && fr < end(k)) {
                return fail("There is no gap at that frame.");
            }
            let before = clips.iter().map(end).filter(|e| *e <= fr).fold(0.0, jmax);
            if !clips.iter().any(|k| f(k, "start") > fr) {
                return fail("Nothing after the gap to close it.");
            }
            let gap = clips.iter().filter(|k| f(k, "start") > fr).map(|k| f(k, "start")).fold(f64::INFINITY, jmin) - before;
            for k in clips_mut(p, c, t) {
                if f(k, "start") > fr {
                    let v = f(k, "start") - gap;
                    set(k, "start", num(v));
                }
            }
            let tid = id(track(p, c, t)).to_string();
            ripple_others(p, c, &tid, before + gap, -gap)?;
            Ok(None)
        },
    );

    // ---------- clip sources ----------
    r.def(
        "source.add",
        "Add a source to a clip (a media item or another comp). Returns its index.",
        vec![str_("clip", "Clip id"), json_("source", "The source", "{media:id, in?:seconds} | {comp:id, in?:frames}"), int_opt("index", "Position", 0.0)],
        |p, a| {
            let (c, t, k) = locate_clip(p, s(a, "clip"))?;
            if is(clip(p, c, t, k), "kind", "media") {
                return fail("A media clip has one source. Make it a mosh clip to add more.");
            }
            let cid = id(&comps(p)[c]).to_string();
            check_source(p, &cid, &a["source"])?;
            adopt_video_timing(p, c, std::slice::from_ref(&a["source"]));
            let sources = arr_mut(clip_mut(p, c, t, k), "sources");
            let i = (fd(a, "index", sources.len() as f64) as usize).min(sources.len());
            sources.insert(i, a["source"].clone());
            Ok(Some(json!(i)))
        },
    );
    r.def("source.remove", "Remove a clip source by index.", vec![str_("clip", "Clip id"), int_("index", "Source index", 0.0)], |p, a| {
        let (c, t, k) = locate_clip(p, s(a, "clip"))?;
        if is(clip(p, c, t, k), "kind", "media") {
            return fail("A media clip needs its source. Delete the clip instead.");
        }
        let sources = arr_mut(clip_mut(p, c, t, k), "sources");
        let i = f(a, "index") as usize;
        if i < sources.len() {
            sources.remove(i);
        }
        Ok(None)
    });
    r.def(
        "source.move",
        "Move a clip source earlier (negative) or later.",
        vec![str_("clip", "Clip id"), int_("index", "Source index", 0.0), int_("delta", "Positions", NO)],
        |p, a| {
            let (c, t, k) = locate_clip(p, s(a, "clip"))?;
            let sources = arr_mut(clip_mut(p, c, t, k), "sources");
            let (i, j) = (f(a, "index"), f(a, "index") + f(a, "delta"));
            if j < 0.0 || j >= sources.len() as f64 || i >= sources.len() as f64 {
                return Ok(None);
            }
            sources.swap(i as usize, j as usize);
            Ok(None)
        },
    );
    r.def(
        "source.set",
        "Replace a clip source, or set its in-point (seconds for videos, frames for comps).",
        vec![str_("clip", "Clip id"), int_("index", "Source index", 0.0), json_opt("source", "New source", "ClipSource"), num_opt("in", "In-point", 0.0, NO)],
        |p, a| {
            let (c, t, k) = locate_clip(p, s(a, "clip"))?;
            let i = f(a, "index") as usize;
            if arr(clip(p, c, t, k), "sources").get(i).is_none_or(|x| !truthy(Some(x))) {
                return fail(format!("No source {}.", tpl(a.get("index"))));
            }
            if tru(a, "source") {
                if is(clip(p, c, t, k), "kind", "media") && has(&a["source"], "below") {
                    return fail("Only mosh clips can take the tracks below.");
                }
                let cid = id(&comps(p)[c]).to_string();
                check_source(p, &cid, &a["source"])?;
                arr_mut(clip_mut(p, c, t, k), "sources")[i] = a["source"].clone();
            }
            if a.get("in").is_some() {
                let src = &mut arr_mut(clip_mut(p, c, t, k), "sources")[i];
                if has(src, "below") {
                    return fail("The tracks-below source has no in-point.");
                }
                set(src, "in", a["in"].clone());
            }
            Ok(None)
        },
    );
    r.def(
        "resample.apply",
        "Put a resampled media item into a clip: add it, replace all sources, or replace source 1.",
        vec![str_("clip", "Clip id"), str_("media", "Media id"), enum_("mode", "How", &["add", "replace", "first"])],
        |p, a| {
            let (c, t, k) = locate_clip(p, s(a, "clip"))?;
            let clip = clip_mut(p, c, t, k);
            let src = json!({ "media": a["media"] });
            let mode = s(a, "mode");
            // A media clip takes the resample as its source, or becomes a mosh clip to add it.
            if is(clip, "kind", "media") && mode == "add" {
                set(clip, "kind", json!("mosh"));
            }
            if mode == "replace" || arr(clip, "sources").is_empty() {
                set(clip, "sources", json!([src]));
            } else if mode == "first" {
                arr_mut(clip, "sources")[0] = src;
            } else {
                arr_mut(clip, "sources").push(src);
            }
            Ok(None)
        },
    );

    // ---------- base mix, effects, params ----------
    let base_keys: Vec<&str> = base_params().iter().map(|d| d.key).collect();
    r.def(
        "base.set",
        "Set a base-mix parameter on a clip.",
        vec![str_("clip", "Clip id"), enum_("key", "Base-mix param", &base_keys), json_("value", "Value", "number | string | boolean")],
        |p, a| {
            let (kid, key) = (s(a, "clip"), s(a, "key"));
            // A graph's mix node takes the same command (its node id in place of a clip id).
            if kid.is_empty() || kid.starts_with("node_") {
                let (g, i) = locate_node(p, kid)?;
                let node = at_mut(p, &format!("{}/nodes/{i}", g.ptr()));
                if !is(node, "kind", "mix") {
                    return fail("Only mix nodes have a base mix.");
                }
                let mut over = Obj::new();
                over.insert(key.into(), a["value"].clone());
                let merged = spread(node.get("base"), Some(&Value::Object(over)));
                set(node, "base", base_of(Some(&merged)));
                return Ok(None);
            }
            let (c, t, k) = locate_clip(p, kid)?;
            let clip = clip_mut(p, c, t, k);
            // Every clip has a fit (where its source lands); only mosh clips have a mix.
            if is(clip, "kind", "media") && !FIT_KEYS.contains(&key) {
                return fail("Media clips have no base mix. Make it a mosh clip first.");
            }
            let mut over = Obj::new();
            over.insert(key.into(), a["value"].clone());
            let merged = spread(clip.get("base"), Some(&Value::Object(over)));
            set(clip, "base", base_of(Some(&merged)));
            Ok(None)
        },
    );
    r.def(
        "media.set",
        "Edit a media item: its name, or (for a generator) its settings and size. A generator's hash follows its settings.",
        vec![
            str_("media", "Media id"),
            str_opt("name", "New name"),
            json_opt("generator", "Generator settings to merge", "{ type?: string; params?: Record<string, unknown> }"),
            int_opt("width", "New width (generators)", 1.0),
            int_opt("height", "New height (generators)", 1.0),
        ],
        |p, a| {
            let i = media(p).iter().position(|m| m["id"] == a["media"]).ok_or_else(|| format!("No media {}.", tpl(a.get("media"))))?;
            let m = &mut arr_mut(p, "media")[i];
            if let Some(n) = a.get("name") {
                set(m, "name", n.clone());
            }
            if a.get("generator").is_some() || a.get("width").is_some() || a.get("height").is_some() {
                if !tru(m, "generator") {
                    return fail("Only generators (solid, gradient, text) have settings.");
                }
                let g = given(a, "generator").cloned().unwrap_or(json!({}));
                let old = m["generator"].clone();
                let mut spec = old.clone();
                set(&mut spec, "type", given(&g, "type").cloned().unwrap_or_else(|| old["type"].clone()));
                set(&mut spec, "params", spread(old.get("params"), given(&g, "params")));
                set(m, "generator", spec);
                if let Some(w) = a.get("width") {
                    set(m, "width", w.clone());
                }
                if let Some(h) = a.get("height") {
                    set(m, "height", h.clone());
                }
                let params = m["generator"]["params"].as_object().cloned().unwrap_or_default();
                let hash = engine::generators::generator_hash(s(&m["generator"], "type"), &params, f(m, "width"), f(m, "height"));
                set(m, "hash", json!(hash));
            }
            Ok(None)
        },
    );
    let effect_kinds: Vec<&str> = engine::effects::effects().iter().map(|e| e.kind).collect();
    r.def(
        "effect.add",
        "Add an effect to a clip chain, a track insert (\"track:<trackId>\": every clip on the track passes through it) or a comp final chain (\"final:<compId>\"). Returns the instance id.",
        vec![
            str_("target", "Clip id, track:<trackId>, or final:<compId>"),
            enum_("type", "Effect type", &effect_kinds),
            int_opt("index", "Position (default: end)", 0.0),
            json_opt("params", "Initial params", "Record<string, value>"),
        ],
        |p, a| {
            let ptr = chain_of(p, s(a, "target"))?;
            let params = given(a, "params").and_then(Value::as_object).cloned().unwrap_or_default();
            let fx = make_instance(s(a, "type"), &params)?;
            let fid = fx["id"].clone();
            let chain = arr_at_mut(p, &ptr);
            let i = (fd(a, "index", chain.len() as f64) as usize).min(chain.len());
            chain.insert(i, fx);
            Ok(Some(fid))
        },
    );
    r.def("effect.remove", "Remove an effect instance.", vec![str_("effect", "Effect instance id")], |p, a| {
        let (ptr, i) = locate_effect(p, s(a, "effect"))?;
        arr_at_mut(p, &ptr).remove(i);
        Ok(None)
    });
    r.def("effect.move", "Move an effect up (negative) or down its chain.", vec![str_("effect", "Effect instance id"), int_("delta", "Positions", NO)], |p, a| {
        let (ptr, i) = locate_effect(p, s(a, "effect"))?;
        let chain = arr_at_mut(p, &ptr);
        let j = i as f64 + f(a, "delta");
        if j < 0.0 || j >= chain.len() as f64 {
            return Ok(None);
        }
        chain.swap(i, j as usize);
        Ok(None)
    });
    r.def("effect.duplicate", "Duplicate an effect right after itself. Returns the new id.", vec![str_("effect", "Effect instance id")], |p, a| {
        let (ptr, i) = locate_effect(p, s(a, "effect"))?;
        let fx = arr_at(p, &ptr)[i].clone();
        let mut copy = make_instance(s(&fx, "type"), fx["params"].as_object().unwrap_or(&Obj::new()))?;
        set(&mut copy, "on", fx.get("on").cloned().unwrap_or(Value::Null));
        set(&mut copy, "seedMode", fx.get("seedMode").cloned().unwrap_or(Value::Null));
        if fx.get("on").is_none() {
            del(&mut copy, "on");
        }
        if fx.get("seedMode").is_none() {
            del(&mut copy, "seedMode");
        }
        let fid = copy["id"].clone();
        arr_at_mut(p, &ptr).insert(i + 1, copy);
        Ok(Some(fid))
    });
    r.def(
        "effect.set",
        "Turn an effect on or off, or set its seed mode.",
        vec![
            str_("effect", "Effect instance id"),
            bool_opt("on", "Enabled"),
            json_opt(
                "seedMode",
                "Seed mode",
                "{kind:\"fixed\"} | {kind:\"everyFrame\"} | {kind:\"everyN\", n} | {kind:\"everyBeat\"} | {kind:\"everyBar\"} | {kind:\"onset\", track?} | {kind:\"everyLoop\"} (a fresh look on every pass of the clip's looping or ping-ponging source)",
            ),
        ],
        |p, a| {
            let (ptr, i) = locate_effect(p, s(a, "effect"))?;
            let fx = &mut arr_at_mut(p, &ptr)[i];
            if let Some(on) = a.get("on") {
                set(fx, "on", on.clone());
            }
            if let Some(m) = a.get("seedMode") {
                let kind = so(m, "kind").unwrap_or("");
                if !SEED_MODES.contains(&kind) {
                    return fail("effect.set: bad seed mode.");
                }
                let mode = match kind {
                    "everyN" => json!({ "kind": "everyN", "n": num(jmax(1.0, round(f(m, "n")))) }),
                    "onset" if tru(m, "track") => json!({ "kind": "onset", "track": m["track"] }),
                    k => json!({ "kind": k }),
                };
                set(fx, "seedMode", mode);
            }
            Ok(None)
        },
    );
    r.def(
        "param.set",
        "Set an effect parameter. Values are clamped and validated against the effect's schema.",
        vec![str_("effect", "Effect instance id"), str_("key", "Param key"), json_("value", "Value", "number | string | boolean")],
        |p, a| {
            let (ptr, i) = locate_effect(p, s(a, "effect"))?;
            let fx = &mut arr_at_mut(p, &ptr)[i];
            let d = engine::effects::effect(s(fx, "type")).ok_or_else(|| format!("Unknown effect: {}", s(fx, "type")))?;
            let key = s(a, "key");
            // Its mask's settings (native) sit beside its own; the pen path is a list of points.
            let masks = engine::mask::is_key(key);
            if masks && key == "maskPath" && !a["value"].as_array().is_some_and(|l| l.iter().all(|p| p.as_array().is_some_and(|p| p.len() == 2 && p.iter().all(|n| n.as_f64().is_some_and(f64::is_finite))))) {
                return fail("param.set: maskPath is a list of [x, y] points.");
            }
            if !masks && !d.params.iter().any(|x| x.key == key) {
                return fail(format!("{} has no param \"{key}\".", d.label));
            }
            let mut merged = fx.get("params").and_then(Value::as_object).cloned().unwrap_or_default();
            if let Some((i, _)) = engine::mask::point_key(key) {
                // One coordinate of one point of the pen path.
                let n = engine::mask::points(merged.get("maskPath")).len();
                if i >= n || !a["value"].as_f64().is_some_and(f64::is_finite) {
                    return fail(format!("param.set: {key} takes a number, and the path has {n} points."));
                }
            }
            engine::mask::put(&mut merged, key, a["value"].clone());
            let merged = &merged;
            let mut out = resolve(&d.params, merged);
            out.extend(engine::mask::stored(merged));
            set(fx, "params", Value::Object(out));
            Ok(None)
        },
    );
    r.def(
        "param.animate",
        "Give a setting an LFO animator (sweeps it over time), change it, or remove it (lfo: null). Pass effect for an effect param, clip for a base-mix param, or media for a generator setting (comp time).",
        vec![
            str_opt("effect", "Effect instance id"),
            str_opt("clip", "Clip id (base-mix params)"),
            str_opt("media", "Generator media id"),
            str_("param", "Param key"),
            json_("lfo", "Animator, merged over the current one or the defaults", "{shape?, rate?, sync?: \"clip\"|\"beat\"|\"bar\"|\"second\", min?, max?, phase?, chance?, from?, to?} | null"),
        ],
        |p, a| {
            let key = s(a, "param");
            let (owner, schema, field): (String, std::borrow::Cow<'static, engine::params::Schema>, &str) = if tru(a, "effect") {
                let (ptr, i) = locate_effect(p, s(a, "effect"))?;
                let kind = s(&arr_at(p, &ptr)[i], "type").to_string();
                let d = engine::effects::effect(&kind).ok_or_else(|| format!("Unknown effect: {kind}"))?;
                // Its mask's settings (native) animate as its own do.
                let schema = match engine::mask::param_def(key).filter(|_| engine::mask::is_key(key)) {
                    Some(d) => std::borrow::Cow::Owned(vec![d]),
                    None => std::borrow::Cow::Borrowed(&d.params),
                };
                (format!("{ptr}/{i}"), schema, "anim")
            } else if tru(a, "clip") {
                let kid = s(a, "clip");
                let ptr = if kid.starts_with("node_") {
                    let (g, i) = locate_node(p, kid)?;
                    format!("{}/nodes/{i}", g.ptr())
                } else {
                    let (c, t, k) = locate_clip(p, kid)?;
                    format!("/comps/{c}/tracks/{t}/clips/{k}")
                };
                (ptr, std::borrow::Cow::Borrowed(base_params()), "baseAnim")
            } else if tru(a, "media") {
                let i = media(p).iter().position(|m| m["id"] == a["media"]).filter(|i| tru(&media(p)[*i], "generator"));
                let Some(i) = i else { return fail("Only generators (solid, gradient, text) have settings to animate.") };
                // Generators' settings, their colours' channels included (`color.r`: 0–255).
                let kind = s(&media(p)[i]["generator"], "type").to_string();
                let d = engine::generators::param_def(&kind, key).ok_or_else(|| format!("No param \"{key}\"."))?;
                (format!("/media/{i}/generator"), std::borrow::Cow::Owned(vec![d]), "anim")
            } else {
                return fail("param.animate: pass effect, clip or media.");
            };
            let d = schema.iter().find(|d| d.key == key).ok_or_else(|| format!("No param \"{key}\"."))?;
            if !d.animatable || !matches!(d.kind, PKind::Number { .. } | PKind::Enum { .. } | PKind::Bool { .. }) {
                return fail(format!("\"{}\" can't be animated.", d.label));
            }
            let o = at_mut(p, &owner);
            let mut bag = given(o, field).cloned().unwrap_or(json!({}));
            if a["lfo"].is_null() {
                del(&mut bag, key);
            } else {
                let base = given(&bag, key).cloned().unwrap_or_else(default_lfo);
                let lfo = clean_lfo(&spread(Some(&base), Some(&a["lfo"])))?;
                set(&mut bag, key, lfo);
            }
            if bag.as_object().is_some_and(|b| !b.is_empty()) {
                set(o, field, bag);
            } else {
                del(o, field);
            }
            Ok(None)
        },
    );
    let recipe_names: Vec<&str> = engine::still::recipes().iter().map(|(n, _)| *n).collect();
    r.def(
        "recipe.apply",
        "Replace a clip's base mix and chain with a recipe (and set the comp background).",
        vec![str_("clip", "Clip id"), enum_("recipe", "Recipe", &recipe_names)],
        |p, a| {
            let (c, t, k) = locate_clip(p, s(a, "clip"))?;
            let (bg, base, chain) = recipe(s(a, "recipe"))?;
            let clip = clip_mut(p, c, t, k);
            if tru(clip, "graph") {
                return fail("Recipes replace the base mix and chain: turn the graph back into a stack first.");
            }
            // Recipes are base mix + chain: a media clip becomes a mosh clip to take them.
            set(clip, "kind", json!("mosh"));
            set(clip, "base", base);
            set(clip, "chain", chain);
            set(&mut comps_mut(p)[c], "background", json!(bg));
            Ok(None)
        },
    );
    r.def(
        "preset.import",
        "Load a v1 preset JSON into a clip (base and chain) and its comp (seed, long side, aspect, background).",
        vec![str_("clip", "Clip id"), json_("preset", "Preset", "{app:\"moshpit\", v:1, ...}")],
        |p, a| {
            let (c, t, k) = locate_clip(p, s(a, "clip"))?;
            let st = engine::still::import_preset_v1(&a["preset"])?;
            let clip = clip_mut(p, c, t, k);
            if tru(clip, "graph") {
                return fail("Presets replace the base mix and chain: turn the graph back into a stack first.");
            }
            set(clip, "kind", json!("mosh"));
            set(clip, "base", Value::Object(st.clip.base));
            set(clip, "chain", serde_json::to_value(st.clip.chain).unwrap());
            let comp = &mut comps_mut(p)[c];
            set(comp, "seed", num(st.seed));
            set(comp, "longSide", num(st.long_side));
            set(comp, "aspect", json!(st.aspect));
            set(comp, "background", json!(st.background));
            Ok(None)
        },
    );

    // ---------- tempo and markers ----------
    r.def(
        "tempo.set",
        "Set the tempo map: BPM, offset of the first downbeat in seconds, beats per bar.",
        vec![num_opt("bpm", "Beats per minute", 20.0, 400.0), num_opt("offset", "Seconds to the first downbeat", 0.0, NO), int_opt("beatsPerBar", "Beats per bar", 1.0)],
        |p, a| {
            for k in ["bpm", "offset", "beatsPerBar"] {
                if let Some(v) = a.get(k) {
                    set(obj_val(p, "tempo"), k, v.clone());
                }
            }
            Ok(None)
        },
    );
    r.def(
        "marker.add",
        "Add a marker at a frame, or a section (a marker with a length, shown as a band). Returns its id.",
        vec![int_("frame", "Frame", 0.0), str_opt("name", "Label"), int_opt("length", "Section length in frames", 1.0), str_opt("color", "Section colour (a clip colour name)")],
        |p, a| {
            let markers = arr(p, "markers");
            let sections = markers.iter().filter(|m| tru(m, "length")).count();
            let name = match given(a, "name") {
                Some(n) => n.clone(),
                None if tru(a, "length") => json!(format!("Section {}", sections + 1)),
                None => json!(format!("M{}", markers.len() + 1)),
            };
            let mut m = json!({ "id": uid("mk"), "frame": a["frame"], "name": name });
            if tru(a, "length") {
                set(&mut m, "length", a["length"].clone());
            }
            if tru(a, "color") {
                set(&mut m, "color", a["color"].clone());
            }
            let mid = m["id"].clone();
            let markers = arr_mut(p, "markers");
            markers.push(m);
            sort_by_num(markers, "frame");
            Ok(Some(mid))
        },
    );
    r.def("marker.remove", "Remove a marker.", vec![str_("marker", "Marker id")], |p, a| {
        arr_mut(p, "markers").retain(|m| m["id"] != a["marker"]);
        Ok(None)
    });
    r.def(
        "marker.set",
        "Move, rename, resize or recolour a marker (length 0 makes a section a plain marker).",
        vec![
            str_("marker", "Marker id"),
            int_opt("frame", "Frame", 0.0),
            str_opt("name", "Label"),
            int_opt("length", "Section length in frames (0: none)", 0.0),
            str_opt("color", "Colour name, or \"none\""),
        ],
        |p, a| {
            let markers = arr_mut(p, "markers");
            let m = markers.iter_mut().find(|m| m["id"] == a["marker"]).ok_or_else(|| format!("No marker {}.", tpl(a.get("marker"))))?;
            for k in ["frame", "name"] {
                if let Some(v) = a.get(k) {
                    set(m, k, v.clone());
                }
            }
            if a.get("length").is_some() {
                if f(a, "length") > 0.0 {
                    set(m, "length", a["length"].clone());
                } else {
                    del(m, "length");
                }
            }
            if a.get("color").is_some() {
                if tru(a, "color") && !is(a, "color", "none") {
                    set(m, "color", a["color"].clone());
                } else {
                    del(m, "color");
                }
            }
            sort_by_num(markers, "frame");
            Ok(None)
        },
    );
}

/// `p[k]` as an object to change.
fn obj_val<'a>(p: &'a mut Value, k: &str) -> &'a mut Value {
    obj_mut(p, k);
    p.get_mut(k).unwrap()
}

pub fn default_lfo() -> Value {
    json!({ "shape": "sine", "rate": 1, "sync": "clip", "min": 0, "max": 1, "phase": 0, "chance": 1, "from": 0, "to": 1 })
}

/// Validate and clamp an animator.
fn clean_lfo(l: &Value) -> R<Value> {
    let shape = s(l, "shape");
    if !(l["shape"].is_string() && LFO_SHAPES.contains(&shape)) {
        return fail(format!("Unknown LFO shape \"{}\".", tpl(l.get("shape"))));
    }
    if !(l["sync"].is_string() && LFO_SYNCS.contains(&s(l, "sync"))) {
        return fail(format!("Unknown LFO sync \"{}\".", tpl(l.get("sync"))));
    }
    let fin = |k: &str| l.get(k).and_then(Value::as_f64).filter(|v| v.is_finite());
    let u = |k: &str, d: f64| num(fin(k).map(|v| clamp(v, 0.0, 1.0)).unwrap_or(d));
    let rate = fin("rate").map(|v| clamp(v, 1.0 / 64.0, 64.0)).unwrap_or(1.0);
    Ok(json!({
        "shape": shape, "rate": num(rate), "sync": l["sync"], "min": u("min", 0.0), "max": u("max", 1.0), "phase": u("phase", 0.0),
        "chance": u("chance", 1.0), "from": u("from", 0.0), "to": u("to", 1.0),
    }))
}

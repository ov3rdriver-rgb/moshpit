//! editing.ts: editor-style trims and edits (ripple trim, roll, slide, nudge, replace), clip settings, takes,
//! transitions, freeze and flatten, and the lock that refuses edits on locked tracks.

use crate::audio::{linked_sounds, set_time};
use crate::autoselect::ripple_others;
use crate::core::shift_ins;
use crate::doc::*;
use crate::js::*;
use crate::*;
use serde_json::{Value, json};

pub const CLIP_COLORS: [&str; 16] = ["orange", "apricot", "yellow", "lime", "olive", "green", "teal", "navy", "blue", "purple", "violet", "pink", "tan", "beige", "brown", "chocolate"];
pub const TRANSITION_TYPES: [&str; 5] = ["dissolve", "wipe", "bleed", "stutter", "slitscan"];
pub const TRANSITION_DIRS: [&str; 4] = ["right", "left", "down", "up"];
pub const MAX_TRANSITION: f64 = 600.0;

/// Picture-clip commands that respect a track's lock, and which argument names the track. (clip.toGraph and
/// clip.toStack are in TypeScript's list but registered after the lock is wrapped on, so they aren't checked.)
const LOCKED_EDITS: [(&str, &str); 18] = [
    ("clip.move", "clip"),
    ("clip.trim", "clip"),
    ("clip.slip", "clip"),
    ("clip.split", "clip"),
    ("clip.remove", "clip"),
    ("clip.rippleDelete", "clip"),
    ("clip.breakApart", "clip"),
    ("clip.duplicate", "clip"),
    ("clip.add", "track"),
    ("clip.addMedia", "track"),
    ("clip.paste", "track"),
    ("gap.close", "track"),
    ("clip.combine", "clips"),
    ("source.add", "clip"),
    ("source.remove", "clip"),
    ("source.set", "clip"),
    ("source.move", "clip"),
    ("clip.transition", "clip"),
];

/// Throw if a track is locked.
pub fn assert_unlocked(t: &Value) -> R<()> {
    if tru(t, "locked") {
        return fail(format!("{} is locked.", s(t, "name")));
    }
    Ok(())
}

/// The lock check wrapped around the picture-clip edits.
pub fn check_lock(p: &Value, name: &str, a: &Value) -> R<()> {
    let Some((_, by)) = LOCKED_EDITS.iter().find(|(n, _)| *n == name) else { return Ok(()) };
    match *by {
        "clip" => {
            let (c, t, _) = locate_clip(p, &tpl(a.get("clip")))?;
            assert_unlocked(track(p, c, t))
        }
        "clips" => {
            for kid in arr(a, "clips") {
                let (c, t, _) = locate_clip(p, &tpl(Some(kid)))?;
                assert_unlocked(track(p, c, t))?;
            }
            Ok(())
        }
        _ => match comps(p).iter().flat_map(|c| arr(c, "tracks")).find(|t| t.get("id") == a.get("track")) {
            Some(t) => assert_unlocked(t),
            None => Ok(()),
        },
    }
}

/// The clip touching clip `k` of a track on one side (no gap), if any.
fn neighbour(clips: &[Value], k: usize, after: bool) -> Option<usize> {
    let c = &clips[k];
    clips.iter().position(|x| x["id"] != c["id"] && if after { f(x, "start") == end(c) } else { end(x) == f(c, "start") })
}

pub(crate) fn register(r: &mut Reg) {
    r.def(
        "clip.rippleTrim",
        "Trim a clip edge and ripple: later clips on the track move to close (or open) the difference, and auto-selected tracks lose or gain the same frames. Trimming the head keeps the clip's position and moves its in-points.",
        vec![str_("clip", "Clip id"), enum_("edge", "Which edge", &["start", "end"]), int_("frames", "Frames to trim (positive shortens the clip)", NO)],
        |p, a| {
            let (c, t, k) = locate_clip(p, s(a, "clip"))?;
            assert_unlocked(track(p, c, t))?;
            let (media, fps) = (p["media"].clone(), f(&comps(p)[c], "fps"));
            // An edge stops where the clip's sources do (native).
            let room = crate::core::edge_room(&media, &p["comps"], clip(p, c, t, k), fps, is(a, "edge", "start"));
            let clip = clip_mut(p, c, t, k);
            let d = jmax(-room, jmax(-100000.0, jmin(f(clip, "length") - 1.0, f(a, "frames"))));
            let old_end = end(clip);
            if is(a, "edge", "start") {
                // A negative trim extends the head into earlier content (in-points can't go below zero).
                shift_ins(&media, arr_mut(clip, "sources"), d, fps);
            }
            let l = f(clip, "length") - d;
            set(clip, "length", num(l));
            let kid = s(a, "clip");
            for x in clips_mut(p, c, t) {
                if !is(x, "id", kid) && f(x, "start") >= old_end {
                    let v = f(x, "start") - d;
                    set(x, "start", num(v));
                }
            }
            let tid = id(track(p, c, t)).to_string();
            ripple_others(p, c, &tid, old_end, -d)?;
            Ok(None)
        },
    );
    r.def(
        "clip.roll",
        "Roll the edit point between a clip and the clip touching it: one gets longer, the other shorter, nothing else moves.",
        vec![str_("clip", "Clip id"), enum_("edge", "Which of its edit points", &["start", "end"]), int_("frames", "Frames to move the edit point (positive is later)", NO)],
        |p, a| {
            let (c, t, k) = locate_clip(p, s(a, "clip"))?;
            assert_unlocked(track(p, c, t))?;
            let (media, fps) = (p["media"].clone(), f(&comps(p)[c], "fps"));
            let all = p["comps"].clone();
            let clips = clips_mut(p, c, t);
            let (left, right) = if is(a, "edge", "end") { (Some(k), neighbour(clips, k, true)) } else { (neighbour(clips, k, false), Some(k)) };
            let (Some(l), Some(rt)) = (left, right) else { return fail("There is no clip on the other side of that edit point to roll with.") };
            // Neither clip grows past its sources (native).
            let (grow_l, grow_r) = (crate::core::edge_room(&media, &all, &clips[l], fps, false), crate::core::edge_room(&media, &all, &clips[rt], fps, true));
            let d = jmax(-grow_r, jmin(grow_l, jmax(1.0 - f(&clips[l], "length"), jmin(f(&clips[rt], "length") - 1.0, f(a, "frames")))));
            let v = f(&clips[l], "length") + d;
            set(&mut clips[l], "length", num(v));
            let (rs, rl) = (f(&clips[rt], "start"), f(&clips[rt], "length"));
            set(&mut clips[rt], "start", num(rs + d));
            set(&mut clips[rt], "length", num(rl - d));
            shift_ins(&media, arr_mut(&mut clips[rt], "sources"), d, fps);
            Ok(None)
        },
    );
    r.def(
        "clip.slide",
        "Slide a clip between its neighbours: it moves, the clip before it gets longer or shorter to meet it, and the clip after it adjusts its head. Its own content stays the same.",
        vec![str_("clip", "Clip id"), int_("frames", "Frames to slide (positive is later)", NO)],
        |p, a| {
            let (c, t, k) = locate_clip(p, s(a, "clip"))?;
            assert_unlocked(track(p, c, t))?;
            let (media, fps) = (p["media"].clone(), f(&comps(p)[c], "fps"));
            let clips = clips_mut(p, c, t);
            let (before, after) = (neighbour(clips, k, false), neighbour(clips, k, true));
            let mut d = f(a, "frames");
            d = match before {
                Some(b) => jmax(d, 1.0 - f(&clips[b], "length")),
                None => jmax(d, -f(&clips[k], "start")),
            };
            if let Some(x) = after {
                d = jmin(d, f(&clips[x], "length") - 1.0);
            }
            if let Some(b) = before {
                let v = f(&clips[b], "length") + d;
                set(&mut clips[b], "length", num(v));
            }
            let v = f(&clips[k], "start") + d;
            set(&mut clips[k], "start", num(v));
            if let Some(x) = after {
                let (xs, xl) = (f(&clips[x], "start"), f(&clips[x], "length"));
                set(&mut clips[x], "start", num(xs + d));
                set(&mut clips[x], "length", num(xl - d));
                shift_ins(&media, arr_mut(&mut clips[x], "sources"), d, fps);
            }
            Ok(None)
        },
    );
    r.def(
        "clips.nudge",
        "Move clips by a number of frames (they overwrite what they land on). Clips on locked tracks are skipped.",
        vec![json_("clips", "Clip ids", "string[]"), int_("frames", "Frames (negative is earlier)", NO)],
        |p, a| {
            let d = f(a, "frames");
            let ids: Vec<String> = arr(a, "clips").iter().map(|x| tpl(Some(x))).collect();
            for kid in &ids {
                let (c, t, k) = locate_clip(p, kid)?;
                if tru(track(p, c, t), "locked") {
                    continue;
                }
                let clip = clip_mut(p, c, t, k);
                let v = jmax(0.0, f(clip, "start") + d);
                set(clip, "start", num(v));
            }
            // Overwrite: each moved clip wins where it lands, in the order given.
            for kid in &ids {
                let (c, t, k) = locate_clip(p, kid)?;
                if !tru(track(p, c, t), "locked") {
                    let start = clip(p, c, t, k)["start"].clone();
                    apply(p, "clip.move", json!({ "clip": kid, "start": start }))?;
                }
            }
            Ok(None)
        },
    );
    let mut colors = vec!["none"];
    colors.extend(CLIP_COLORS);
    r.def(
        "clip.set",
        "Enable or disable a clip (disabled clips don't render), set its label colour, or how it plays its sources: speed, reverse, and what happens past the source's end.",
        vec![
            str_("clip", "Clip id"),
            bool_opt("disabled", "Disabled"),
            enum_opt("color", "Label colour (or \"none\")", &colors),
            num_opt("speed", "Playback speed (1 is normal)", 0.05, 16.0),
            bool_opt("reverse", "Play backwards"),
            enum_opt("end", "Past the source's end", &["hold", "loop", "ping-pong"]),
        ],
        |p, a| {
            let (c, t, k) = locate_clip(p, s(a, "clip"))?;
            let clip = clip_mut(p, c, t, k);
            if a.get("disabled").is_some() {
                if tru(a, "disabled") {
                    set(clip, "disabled", json!(true));
                } else {
                    del(clip, "disabled");
                }
            }
            if a.get("color").is_some() {
                if is(a, "color", "none") {
                    del(clip, "color");
                } else {
                    set(clip, "color", a["color"].clone());
                }
            }
            if a.get("speed").is_some() || a.get("reverse").is_some() {
                set_time(clip, a);
                let link = so(clip, "link").map(str::to_string);
                // The clip's sound follows its picture (tape-style: the pitch moves with the speed).
                for ptr in linked_sounds(p, link.as_deref()) {
                    set_time(at_mut(p, &ptr), a);
                }
            }
            if a.get("end").is_some() {
                let clip = clip_mut(p, c, t, k);
                if is(a, "end", "hold") {
                    del(clip, "end");
                } else {
                    set(clip, "end", a["end"].clone());
                }
            }
            // Faster, or holding at the end again: the clip stops where its sources now do (native).
            if a.get("speed").is_some() || a.get("end").is_some() {
                crate::core::keep_in_media(p, c, t, k);
            }
            Ok(None)
        },
    );
    let mut types = vec!["none"];
    types.extend(TRANSITION_TYPES);
    r.def(
        "clip.transition",
        "Set or remove the transition from a clip into the clip that starts where it ends: rendered over that clip's first frames, with this one playing on underneath. Nothing shows without a clip right after.",
        vec![
            str_("clip", "Clip id"),
            enum_("type", "Transition (or \"none\" to remove it)", &types),
            int_opt("length", "Frames, from the cut (default: the current length, else half a second)", 1.0),
            enum_opt("dir", "Wipe and slit-scan: which way the edge travels", &TRANSITION_DIRS),
        ],
        |p, a| {
            let (c, t, k) = locate_clip(p, s(a, "clip"))?;
            let fps = f(&comps(p)[c], "fps");
            let clip = clip_mut(p, c, t, k);
            let kind = s(a, "type");
            if kind == "none" {
                del(clip, "transition");
                return Ok(None);
            }
            let cur = given(clip, "transition").cloned();
            let length = given(a, "length").map(|v| nf(Some(v))).or_else(|| cur.as_ref().and_then(|t| given(t, "length")).map(|v| nf(Some(v)))).unwrap_or_else(|| round(fps / 2.0));
            let length = jmin(MAX_TRANSITION, jmax(1.0, length));
            let dir = given(a, "dir").cloned().or_else(|| cur.as_ref().and_then(|t| given(t, "dir")).cloned());
            let mut tr = json!({ "type": kind, "length": num(length) });
            if let Some(d) = dir.filter(|d| truthy(Some(d)) && d != "right" && (kind == "wipe" || kind == "slitscan")) {
                set(&mut tr, "dir", d);
            }
            set(clip, "transition", tr);
            Ok(None)
        },
    );
    r.def(
        "clip.replace",
        "Replace a clip's (first) source, keeping its place, length and effects (Resolve's replace edit).",
        vec![str_("clip", "Clip id"), json_("source", "New source", "{media:id, in?} | {comp:id, in?}")],
        |p, a| {
            let (c, t, k) = locate_clip(p, s(a, "clip"))?;
            assert_unlocked(track(p, c, t))?;
            let src = &a["source"];
            if has(src, "below") {
                return fail("Replace with a media item or comp.");
            }
            if has(src, "media") {
                let m = find_media(p, s(src, "media")).ok_or_else(|| format!("No media {}.", tpl(src.get("media"))))?;
                if tru(m, "audio") && !tru(m, "video") {
                    return fail(format!("{} is audio: put it on an audio track.", s(m, "name")));
                }
            }
            let sources = arr_mut(clip_mut(p, c, t, k), "sources");
            if sources.is_empty() {
                sources.push(src.clone());
            } else {
                sources[0] = src.clone();
            }
            Ok(None)
        },
    );
    r.def(
        "clip.take",
        "Takes (seeds kept on a clip): pick a seed (it joins the takes), step to the next or previous take, forget one, or clear the clip back to the comp seed. Returns the seed the clip is on.",
        vec![
            str_("clip", "Clip id"),
            int_opt("seed", "Pick this seed for the clip (added to its takes)", 0.0),
            int_opt("step", "Cycle the takes: 1 is the next, -1 the previous", NO),
            int_opt("forget", "Drop this seed from the takes", 0.0),
            bool_opt("clear", "Back to the comp seed (the takes stay)"),
        ],
        |p, a| {
            let (c, t, k) = locate_clip(p, s(a, "clip"))?;
            let clip = clip_mut(p, c, t, k);
            let mut takes: Vec<Value> = arr(clip, "takes").clone();
            let same = |x: &Value, y: &Value| x.as_f64().is_some() && x.as_f64() == y.as_f64();
            if let Some(sd) = a.get("seed") {
                if !takes.iter().any(|x| same(x, sd)) {
                    takes.push(sd.clone());
                }
                set(clip, "takes", Value::Array(takes));
                set(clip, "seed", sd.clone());
            } else if a.get("step").is_some() {
                if takes.is_empty() {
                    return fail("This clip has no takes yet: audition some in Variations, or add one in the Clip tab.");
                }
                let (n, step) = (takes.len() as i64, f(a, "step") as i64);
                // Off the list (on the comp seed), next is the first take and previous the last.
                let at = match clip.get("seed") {
                    None => -1,
                    Some(sd) => takes.iter().position(|x| same(x, sd)).map_or(-1, |i| i as i64),
                };
                let from = if at < 0 { if step > 0 { -1 } else { 0 } } else { at };
                let i = (((from + step) % n) + n) % n;
                set(clip, "seed", takes[i as usize].clone());
            } else if let Some(fg) = a.get("forget") {
                takes.retain(|x| !same(x, fg));
                if takes.is_empty() {
                    del(clip, "takes");
                } else {
                    set(clip, "takes", Value::Array(takes));
                }
                if clip.get("seed").is_some_and(|sd| same(sd, fg)) {
                    del(clip, "seed");
                }
            } else if tru(a, "clear") {
                del(clip, "seed");
            } else {
                return fail("clip.take needs seed, step, forget or clear.");
            }
            Ok(clip.get("seed").cloned())
        },
    );
    r.def(
        "track.freeze",
        "Freeze a track: a rendered video of it (a media item already added) plays in place of its clips over comp frames [from, to), and edits to it are refused. Without media: unfreeze (the old video leaves the project).",
        vec![
            str_("track", "Track id"),
            str_opt("media", "The rendered video media item"),
            int_opt("from", "First comp frame it covers", 0.0),
            int_opt("to", "One past the last frame it covers", 1.0),
        ],
        |p, a| {
            let (c, t) = locate_track(p, s(a, "track"))?;
            let old = track(p, c, t).get("frozen").and_then(|z| so(z, "media")).map(str::to_string);
            if tru(a, "media") {
                let m = find_media(p, s(a, "media")).filter(|m| tru(m, "video")).ok_or("A freeze needs a video media item.")?;
                let from = fd(a, "from", 0.0);
                let to = fd(a, "to", from + jmax(1.0, round(f(&m["video"], "duration") * f(&comps(p)[c], "fps"))));
                let frozen = json!({ "media": m["id"], "from": num(from), "to": num(to) });
                set(track_mut(p, c, t), "frozen", frozen);
                let tid = id(track(p, c, t)).to_string();
                let sig = crate::freeze::freeze_signature(p, &tid)?;
                set(&mut track_mut(p, c, t)["frozen"], "sig", json!(sig));
            } else {
                del(track_mut(p, c, t), "frozen");
            }
            if let Some(old) = old.filter(|o| !is(a, "media", o)) {
                arr_mut(p, "media").retain(|m| !is(m, "id", &old));
            }
            Ok(None)
        },
    );
    r.def(
        "track.flatten",
        "Flatten a frozen track: its rendered video becomes the track's one clip (a media clip over the frozen span) and its old clips, transitions and insert go, since the video has them baked in. The video stays in the bin as a resample. Returns the new clip's id.",
        vec![str_("track", "Track id")],
        |p, a| {
            let (c, t) = locate_track(p, s(a, "track"))?;
            let tr = track(p, c, t);
            let Some(fz) = given(tr, "frozen").filter(|z| truthy(Some(z))).cloned() else {
                return fail(format!("{} isn't frozen: freeze it first (❄ on its header), then flatten.", s(tr, "name")));
            };
            let name = s(tr, "name").to_string();
            let mi = media(p).iter().position(|m| m["id"] == fz["media"] ).filter(|i| tru(&media(p)[*i], "video")).ok_or("The frozen video is missing.")?;
            let m = &mut arr_mut(p, "media")[mi];
            set(m, "origin", json!("resample"));
            set(m, "name", json!(format!("{name} (flattened)")));
            let mid = m["id"].clone();
            let clip = new_clip(f(&fz, "from"), jmax(1.0, f(&fz, "to") - f(&fz, "from")), json!([{ "media": mid }]), "media");
            let kid = clip["id"].clone();
            let tr = track_mut(p, c, t);
            set(tr, "clips", json!([clip]));
            del(tr, "chain");
            del(tr, "frozen");
            Ok(Some(kid))
        },
    );
}

//! audio.ts: audio tracks and clips (stems, mixes, videos' sound placed in time).

use crate::doc::*;
use crate::js::*;
use crate::*;
use model::ids::uid;
use serde_json::{Value, json};

pub fn new_audio_track(name: &str) -> Value {
    json!({ "id": uid("atrk"), "name": name, "gain": 1, "mute": false, "solo": false, "clips": [] })
}

/// An audio track by id: (comp, track).
pub fn locate_audio_track(p: &Value, tid: &str) -> R<(usize, usize)> {
    for (ci, c) in comps(p).iter().enumerate() {
        if let Some(i) = arr(c, "audio").iter().position(|t| is(t, "id", tid)) {
            return Ok((ci, i));
        }
    }
    fail(format!("No audio track {tid}."))
}

/// An audio clip by id: (comp, track, clip).
pub fn locate_audio_clip(p: &Value, kid: &str) -> R<(usize, usize, usize)> {
    for (ci, c) in comps(p).iter().enumerate() {
        for (ti, t) in arr(c, "audio").iter().enumerate() {
            if let Some(i) = arr(t, "clips").iter().position(|k| is(k, "id", kid)) {
                return Ok((ci, ti, i));
            }
        }
    }
    fail(format!("No audio clip {kid}."))
}

pub(crate) fn aclips_mut(p: &mut Value, c: usize, t: usize) -> &mut Vec<Value> {
    arr_mut(&mut p["comps"][c]["audio"][t], "clips")
}

/// Seconds of audio a media item has (an audio file, or a video with sound).
pub fn audio_duration(p: &Value, mid: &str) -> R<f64> {
    let m = find_media(p, mid).ok_or_else(|| format!("No media {mid}."))?;
    if tru(m, "audio") {
        return Ok(f(&m["audio"], "duration"));
    }
    if m.get("video").is_some_and(|v| tru(v, "hasAudio")) {
        return Ok(f(&m["video"], "duration"));
    }
    fail(format!("{} has no audio.", s(m, "name")))
}

/// Overwrite edit on an audio track: `keep` wins; what it covers goes, what it overlaps is trimmed or split.
pub(crate) fn settle(clips: &mut Vec<Value>, keep: &str, fps: f64) {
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
            set(&mut tail, "id", json!(uid("aclip")));
            set(&mut tail, "start", num(ke));
            set(&mut tail, "length", num(ce - ke));
            let inn = f(&clips[i], "in") + (ke - cs) / fps;
            set(&mut tail, "in", num(inn));
            clips.push(tail);
            set(&mut clips[i], "length", num(ks - cs));
        } else if cs < ks {
            set(&mut clips[i], "length", num(ks - cs));
        } else {
            let inn = f(&clips[i], "in") + (ke - cs) / fps;
            set(&mut clips[i], "in", num(inn));
            set(&mut clips[i], "length", num(ce - ke));
            set(&mut clips[i], "start", num(ke));
        }
    }
    sort_by_num(clips, "start");
}

/// The longest a sound clip can be before it runs past its audio, at its speed and in-point.
pub fn sound_frames(p: &Value, clip: &Value, fps: f64) -> f64 {
    let Ok(dur) = audio_duration(p, s(clip, "media")) else { return f64::INFINITY };
    jmax(1.0, round((dur - fd(clip, "in", 0.0)) * fps / jmax(0.05, fd(clip, "speed", 1.0))))
}

/// How many frames an edge of a sound clip can still be dragged out before it runs past its audio (native: the
/// start's is its in-point, the end's what is left of the file at the clip's speed).
pub fn sound_room(p: &Value, clip: &Value, fps: f64, start: bool) -> f64 {
    if audio_duration(p, s(clip, "media")).is_err() {
        return f64::INFINITY;
    }
    if start { jmax(0.0, round(fd(clip, "in", 0.0) * fps)) } else { jmax(0.0, sound_frames(p, clip, fps) - f(clip, "length")) }
}

/// Apply speed / reverse arguments to a picture or audio clip (defaults are left out of the file).
pub fn set_time(clip: &mut Value, a: &Value) {
    if a.get("speed").is_some() {
        if f(a, "speed") == 1.0 {
            del(clip, "speed");
        } else {
            set(clip, "speed", a["speed"].clone());
        }
    }
    if a.get("reverse").is_some() {
        if tru(a, "reverse") {
            set(clip, "reverse", json!(true));
        } else {
            del(clip, "reverse");
        }
    }
}

/// Paths of the picture clips sharing a link id.
pub fn linked_pictures(p: &Value, link: Option<&str>) -> Vec<String> {
    let Some(link) = link.filter(|l| !l.is_empty()) else { return vec![] };
    let mut out = vec![];
    for (ci, c) in comps(p).iter().enumerate() {
        for (ti, t) in arr(c, "tracks").iter().enumerate() {
            for (ki, k) in arr(t, "clips").iter().enumerate() {
                if is(k, "link", link) {
                    out.push(format!("/comps/{ci}/tracks/{ti}/clips/{ki}"));
                }
            }
        }
    }
    out
}

/// Paths of the audio clips sharing a link id.
pub fn linked_sounds(p: &Value, link: Option<&str>) -> Vec<String> {
    let Some(link) = link.filter(|l| !l.is_empty()) else { return vec![] };
    let mut out = vec![];
    for (ci, c) in comps(p).iter().enumerate() {
        for (ti, t) in arr(c, "audio").iter().enumerate() {
            for (ki, k) in arr(t, "clips").iter().enumerate() {
                if is(k, "link", link) {
                    out.push(format!("/comps/{ci}/audio/{ti}/clips/{ki}"));
                }
            }
        }
    }
    out
}

/// Audio clips that sound (unmuted, solo-respecting tracks): (clip, track, effective gain).
pub fn audible_clips(c: &Value) -> Vec<(&Value, &Value, f64)> {
    let tracks = arr(c, "audio");
    let solo = tracks.iter().any(|t| tru(t, "solo"));
    tracks
        .iter()
        .filter(|t| !tru(t, "mute") && (!solo || tru(t, "solo")))
        .flat_map(|t| arr(t, "clips").iter().map(move |k| (k, t, f(t, "gain") * f(k, "gain"))))
        .collect()
}

pub(crate) fn register(r: &mut Reg) {
    r.def("audio.addTrack", "Add an audio track to a comp (below the others). Returns its id.", vec![str_("comp", "Comp id"), str_opt("name", "Name")], |p, a| {
        let ci = comp_ix(p, s(a, "comp"))?;
        let n = arr(&comps(p)[ci], "audio").len();
        let t = new_audio_track(&so(a, "name").map(str::to_string).unwrap_or_else(|| format!("Audio {}", n + 1)));
        let tid = t["id"].clone();
        arr_mut(&mut comps_mut(p)[ci], "audio").push(t);
        Ok(Some(tid))
    });
    r.def("audio.removeTrack", "Remove an audio track and its clips.", vec![str_("track", "Audio track id")], |p, a| {
        let (c, t) = locate_audio_track(p, s(a, "track"))?;
        arr_mut(&mut comps_mut(p)[c], "audio").remove(t);
        Ok(None)
    });
    r.def(
        "audio.setTrack",
        "Set an audio track's name, gain (linear, 1 = unchanged), mute, solo or auto-select (ripple edits, inserts and the cut at the playhead on other tracks act on it too).",
        vec![
            str_("track", "Audio track id"),
            str_opt("name", "Name"),
            num_opt("gain", "Linear gain", 0.0, 4.0),
            bool_opt("mute", "Muted"),
            bool_opt("solo", "Soloed"),
            bool_opt("autoSelect", "Auto-select: follows ripple edits, inserts and the playhead cut made on other tracks"),
        ],
        |p, a| {
            let (c, t) = locate_audio_track(p, s(a, "track"))?;
            let tr = &mut p["comps"][c]["audio"][t];
            for k in ["name", "gain", "mute", "solo"] {
                if let Some(v) = a.get(k) {
                    set(tr, k, v.clone());
                }
            }
            if a.get("autoSelect").is_some() {
                if tru(a, "autoSelect") {
                    set(tr, "autoSelect", json!(true));
                } else {
                    del(tr, "autoSelect");
                }
            }
            Ok(None)
        },
    );
    r.def(
        "audio.addClip",
        "Place audio (an audio file, or a video's sound) on an audio track. Length defaults to the rest of the audio. Overwrites what it lands on. Returns its id.",
        vec![
            str_("track", "Audio track id"),
            int_("start", "First comp frame", 0.0),
            str_("media", "Media id"),
            num_opt("in", "Seconds into the audio", 0.0, NO),
            int_opt("length", "Length in frames", 1.0),
            num_opt("gain", "Linear gain", 0.0, 4.0),
        ],
        |p, a| {
            let (c, t) = locate_audio_track(p, s(a, "track"))?;
            let dur = audio_duration(p, s(a, "media"))?;
            let inn = fd(a, "in", 0.0);
            if inn >= dur {
                return fail("The in-point is past the end of the audio.");
            }
            let fps = f(&comps(p)[c], "fps");
            let length = fd(a, "length", jmax(1.0, round((dur - inn) * fps)));
            let clip = json!({
                "id": uid("aclip"), "start": a["start"], "length": num(length), "media": a["media"], "in": num(inn),
                "gain": given(a, "gain").cloned().unwrap_or(json!(1)),
            });
            let kid = clip["id"].clone();
            let start = f(a, "start");
            aclips_mut(p, c, t).push(clip);
            settle(aclips_mut(p, c, t), kid.as_str().unwrap(), fps);
            // A still comp takes the audio's length, so the music sets the timeline when you start with a song.
            let comp = &mut comps_mut(p)[c];
            if f(comp, "frames") <= 1.0 {
                let frames = start + length;
                set(comp, "frames", num(frames));
                for tr in arr_mut(comp, "tracks") {
                    for k in arr_mut(tr, "clips") {
                        if f(k, "start") == 0.0 && f(k, "length") == 1.0 {
                            set(k, "length", num(frames));
                        }
                    }
                }
            }
            Ok(Some(kid))
        },
    );
    r.def(
        "audio.moveClip",
        "Move an audio clip to a start frame, optionally onto another audio track of the same comp.",
        vec![str_("clip", "Audio clip id"), int_("start", "New first frame", 0.0), str_opt("track", "Destination audio track id")],
        |p, a| {
            let (c, t, k) = locate_audio_clip(p, s(a, "clip"))?;
            let fps = f(&comps(p)[c], "fps");
            set(&mut aclips_mut(p, c, t)[k], "start", a["start"].clone());
            let mut dest = t;
            if tru(a, "track") && !is(&p["comps"][c]["audio"][t], "id", s(a, "track")) {
                let (dc, dt) = locate_audio_track(p, s(a, "track"))?;
                if dc != c {
                    return fail("Audio clips move between tracks of the same comp only.");
                }
                let moved = aclips_mut(p, c, t).remove(k);
                aclips_mut(p, dc, dt).push(moved);
                dest = dt;
            }
            settle(aclips_mut(p, c, dest), s(a, "clip"), fps);
            Ok(None)
        },
    );
    r.def(
        "audio.trimClip",
        "Move an audio clip edge to a frame (trimming the start moves its in-point, so the sound stays in place).",
        vec![str_("clip", "Audio clip id"), enum_("edge", "Which edge", &["start", "end"]), int_("frame", "Frame for the edge", 0.0)],
        |p, a| {
            let (c, t, k) = locate_audio_clip(p, s(a, "clip"))?;
            let fps = f(&comps(p)[c], "fps");
            let fr = f(a, "frame");
            // An edge stops where the audio does (native).
            let room = sound_room(p, &p["comps"][c]["audio"][t]["clips"][k], fps, is(a, "edge", "start"));
            let clip = &mut aclips_mut(p, c, t)[k];
            let (cs, ce) = (f(clip, "start"), end(clip));
            if is(a, "edge", "end") {
                set(clip, "length", num(jmax(1.0, jmin(fr, ce + room) - cs)));
            } else {
                let ns = jmax(cs - room, jmax(0.0, jmin(fr, ce - 1.0)));
                let inn = jmax(0.0, f(clip, "in") + (ns - cs) / fps);
                set(clip, "in", num(inn));
                set(clip, "start", num(ns));
                set(clip, "length", num(ce - ns));
            }
            settle(aclips_mut(p, c, t), s(a, "clip"), fps);
            Ok(None)
        },
    );
    r.def(
        "audio.splitClip",
        "Split an audio clip at a comp frame. Returns the id of the second part.",
        vec![str_("clip", "Audio clip id"), int_("frame", "Comp frame", 0.0)],
        |p, a| {
            let (c, t, k) = locate_audio_clip(p, s(a, "clip"))?;
            let fps = f(&comps(p)[c], "fps");
            let fr = f(a, "frame");
            let clips = aclips_mut(p, c, t);
            let (cs, ce) = (f(&clips[k], "start"), end(&clips[k]));
            if fr <= cs || fr >= ce {
                return fail("The split frame must be inside the clip.");
            }
            // The fade-in stays with the first part, the fade-out goes with the second.
            let mut second = clips[k].clone();
            set(&mut second, "id", json!(uid("aclip")));
            set(&mut second, "start", num(fr));
            set(&mut second, "length", num(ce - fr));
            let inn = f(&clips[k], "in") + (fr - cs) / fps;
            set(&mut second, "in", num(inn));
            del(&mut second, "fadeIn");
            del(&mut clips[k], "fadeOut");
            set(&mut clips[k], "length", num(fr - cs));
            let sid = second["id"].clone();
            clips.push(second);
            sort_by_num(clips, "start");
            Ok(Some(sid))
        },
    );
    r.def("audio.removeClip", "Remove an audio clip.", vec![str_("clip", "Audio clip id")], |p, a| {
        let (c, t, k) = locate_audio_clip(p, s(a, "clip"))?;
        aclips_mut(p, c, t).remove(k);
        Ok(None)
    });
    r.def(
        "audio.setClip",
        "Set an audio clip's gain (linear), in-point (seconds; slipping the sound under the clip), fades (frames from each end; 0 removes one), speed (tape-style, the pitch follows) or reverse. Speed and reverse also set a linked picture clip's.",
        vec![
            str_("clip", "Audio clip id"),
            num_opt("gain", "Linear gain", 0.0, 4.0),
            num_opt("in", "Seconds into the audio", 0.0, NO),
            int_opt("fadeIn", "Fade-in length in frames", 0.0),
            int_opt("fadeOut", "Fade-out length in frames", 0.0),
            num_opt("speed", "Playback speed (1 is normal)", 0.05, 16.0),
            bool_opt("reverse", "Play backwards"),
        ],
        |p, a| {
            let (c, t, k) = locate_audio_clip(p, s(a, "clip"))?;
            let clip = &mut aclips_mut(p, c, t)[k];
            for key in ["gain", "in"] {
                if let Some(v) = a.get(key) {
                    set(clip, key, v.clone());
                }
            }
            for key in ["fadeIn", "fadeOut"] {
                if a.get(key).is_some() {
                    let v = jmin(f(clip, "length"), round(f(a, key)));
                    if v > 0.0 {
                        set(clip, key, num(v));
                    } else {
                        del(clip, key);
                    }
                }
            }
            if a.get("speed").is_some() || a.get("reverse").is_some() {
                set_time(clip, a);
                let link = so(clip, "link").map(str::to_string);
                // The picture this is the sound of follows (they play as one).
                for ptr in linked_pictures(p, link.as_deref()) {
                    set_time(at_mut(p, &ptr), a);
                }
            }
            // Faster, or slipped towards the end: the clip stops where its audio does (native). A slip goes no
            // further than the clip's length allows; a speed change cuts the clip back.
            if a.get("speed").is_some() || a.get("in").is_some() {
                let fps = f(&comps(p)[c], "fps");
                let now = aclips_mut(p, c, t)[k].clone();
                if let Ok(dur) = audio_duration(p, s(&now, "media")) {
                    let clip = &mut aclips_mut(p, c, t)[k];
                    if a.get("in").is_some() && a.get("speed").is_none() {
                        let last = jmax(0.0, dur - f(&now, "length") * jmax(0.05, fd(&now, "speed", 1.0)) / fps);
                        if f(&now, "in") > last {
                            set(clip, "in", num(round(last * 1e6) / 1e6));
                        }
                    }
                    let now = aclips_mut(p, c, t)[k].clone();
                    let most = sound_frames(p, &now, fps);
                    let clip = &mut aclips_mut(p, c, t)[k];
                    if f(clip, "length") > most {
                        set(clip, "length", num(most));
                        for key in ["fadeIn", "fadeOut"] {
                            if fd(clip, key, 0.0) > most {
                                set(clip, key, num(most));
                            }
                        }
                    }
                }
            }
            Ok(None)
        },
    );
}

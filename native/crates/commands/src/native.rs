//! Commands only the native app has (TypeScript's registry doesn't list them, and the Electron app ignores what
//! they write): the comp's look.

use crate::doc::*;
use crate::js::*;
use crate::*;
use modulate::look::KNOBS;
use serde_json::{Value, json};

pub(crate) fn register(r: &mut Reg) {
    r.def(
        "look.set",
        "Set knobs of a comp's look, each 0–1: react, chaos, wet (dry/wet), trails, heat, bright, decay, eqLo, eqHi. null puts a knob back to its default.",
        vec![str_("comp", "Comp id"), json_("set", "Knob values", "{react?, chaos?, wet?, trails?, heat?, bright?, decay?, eqLo?, eqHi?}")],
        |p, a| {
            let ci = comp_ix(p, s(a, "comp"))?;
            let Some(knobs) = a["set"].as_object() else { return fail("look.set: \"set\" must be an object of knob values.") };
            for (k, v) in knobs {
                if !KNOBS.iter().any(|x| x.key == k) {
                    return fail(format!("look.set: no knob \"{k}\" (react, chaos, wet, trails, heat, bright, decay, eqLo, eqHi)."));
                }
                if !v.is_null() && !v.as_f64().is_some_and(f64::is_finite) {
                    return fail(format!("look.set: \"{k}\" must be a number 0–1 or null."));
                }
            }
            let c = &mut comps_mut(p)[ci];
            if given(c, "look").is_none() {
                set(c, "look", json!({}));
            }
            let look = c["look"].as_object_mut().unwrap();
            for (k, v) in knobs {
                match v.as_f64() {
                    Some(x) => {
                        look.insert(k.clone(), engine::params::num_value((x.clamp(0.0, 1.0) * 1000.0).round() / 1000.0));
                    }
                    None => {
                        look.remove(k);
                    }
                }
            }
            // A look at every default is no look: the comp renders (and saves) as before.
            let defaults = KNOBS.iter().all(|k| look.get(k.key).and_then(Value::as_f64).is_none_or(|v| (v - k.default).abs() < 1e-9));
            if defaults {
                del(c, "look");
            }
            Ok(None)
        },
    );
    r.def(
        "media.folder",
        "Put media items into a folder of the bin, or take them out. Folders are only names on the items: one with nothing in it is gone.",
        vec![json_("media", "A media id, or a list of them", "string | string[]"), json_("folder", "The folder's name; null or empty takes them out", "string | null")],
        |p, a| {
            let ids: Vec<String> = match &a["media"] {
                Value::String(id) => vec![id.clone()],
                Value::Array(v) => v.iter().filter_map(Value::as_str).map(str::to_string).collect(),
                _ => vec![],
            };
            if ids.is_empty() {
                return fail("media.folder: \"media\" must be an id or a list of ids.");
            }
            if let Some(id) = ids.iter().find(|id| !media(p).iter().any(|m| m["id"] == id.as_str())) {
                return fail(format!("No media {id}."));
            }
            let name = a["folder"].as_str().map(|n| n.split_whitespace().collect::<Vec<_>>().join(" ")).filter(|n| !n.is_empty());
            for m in arr_mut(p, "media").iter_mut().filter(|m| ids.iter().any(|id| m["id"] == id.as_str())) {
                match &name {
                    Some(n) => set(m, "folder", json!(n)),
                    None => del(m, "folder"),
                }
            }
            Ok(None)
        },
    );
    r.def(
        "media.motion",
        "Replace a motion comp's document (an EffectCraft project, edited in the Motion window) and its size, rate and length. Its hash follows the document, so renders of it refresh.",
        vec![
            str_("media", "Media id"),
            json_("motion", "The motion document", "{ project: EffectCraft project JSON; dir?: string }"),
            int_("width", "Width of the main composition", 1.0),
            int_("height", "Height of the main composition", 1.0),
            json_("video", "fps, duration (seconds) and frames of the main composition", "{ fps: number; duration: number; frames: number }"),
        ],
        |p, a| {
            let i = media(p).iter().position(|m| m["id"] == a["media"]).ok_or_else(|| format!("No media {}.", tpl(a.get("media"))))?;
            if !a["motion"]["project"].is_object() {
                return fail("media.motion: \"motion\" needs a project.");
            }
            let m = &mut arr_mut(p, "media")[i];
            if m["origin"] != "motion" {
                return fail("Only motion comps have a motion document.");
            }
            let doc = serde_json::to_string(&a["motion"]).unwrap_or_default();
            set(m, "motion", a["motion"].clone());
            set(m, "width", a["width"].clone());
            set(m, "height", a["height"].clone());
            let mut video = a["video"].clone();
            set(&mut video, "hasAudio", json!(false));
            set(m, "video", video);
            set(m, "hash", json!(format!("motion:{:08x}{:08x}", engine::rng::hash_str(&doc), doc.len())));
            Ok(None)
        },
    );
    r.def(
        "effect.paste",
        "Paste copied effects (their JSON) into a chain, with fresh ids: settings, LFOs, seed modes and seed keys are kept, so they look as they did. Returns the new ids.",
        vec![
            str_("target", "Clip id, track:<trackId>, final:<compId> or node:<nodeId>"),
            json_("effects", "Effects, as copied", "EffectInstance[]"),
            int_opt("index", "Position (default: end)", 0.0),
        ],
        |p, a| {
            let ptr = chain_of(p, s(a, "target"))?;
            let copies = arr(a, "effects").iter().map(crate::core::renew_fx).collect::<R<Vec<_>>>()?;
            if copies.is_empty() {
                return fail("effect.paste: no effects to paste.");
            }
            let ids: Vec<Value> = copies.iter().map(|f| f["id"].clone()).collect();
            let chain = arr_at_mut(p, &ptr);
            let i = (fd(a, "index", chain.len() as f64) as usize).min(chain.len());
            chain.splice(i..i, copies);
            Ok(Some(Value::Array(ids)))
        },
    );
    r.def("effect.reset", "Put every setting of an effect back to its default (its LFOs, seed mode and place in the chain stay).", vec![str_("effect", "Effect instance id")], |p, a| {
        let (ptr, i) = locate_effect(p, s(a, "effect"))?;
        let fresh = make_instance(s(&arr_at(p, &ptr)[i], "type"), &Obj::new())?;
        set(&mut arr_at_mut(p, &ptr)[i], "params", fresh["params"].clone());
        Ok(None)
    });
    r.def(
        "clip.stretch",
        "Stretch or squeeze a clip in time: an edge moves to a frame and the clip's speed changes so it still plays the same part of its sources (Shift-drag an edge). The speed stays within 0.05× to 16×, so the edge may stop short. Linked sound follows, tape-style.",
        vec![str_("clip", "Clip id"), enum_("edge", "Which edge", &["start", "end"]), int_("frame", "Frame for the edge", 0.0)],
        |p, a| {
            let (c, t, k) = locate_clip(p, s(a, "clip"))?;
            stretch_picture(p, c, t, k, is(a, "edge", "end"), f(a, "frame"))
        },
    );
    r.def(
        "audio.stretch",
        "Stretch or squeeze a sound clip in time (Shift-drag an edge): an edge moves to a frame and its speed changes so it still plays the same part of its audio, tape-style (the pitch follows). The picture it is the sound of, where it sits over it, stretches with it.",
        vec![str_("clip", "Audio clip id"), enum_("edge", "Which edge", &["start", "end"]), int_("frame", "Frame for the edge", 0.0)],
        |p, a| {
            let (c, t, k) = crate::audio::locate_audio_clip(p, s(a, "clip"))?;
            let clip = p["comps"][c]["audio"][t]["clips"][k].clone();
            let (cs, ce, len) = (f(&clip, "start"), end(&clip), f(&clip, "length"));
            let to_end = is(a, "edge", "end");
            // Its picture, where it sits over the sound, leads (and takes the sound with it).
            for ptr in crate::audio::linked_pictures(p, so(&clip, "link")) {
                let at: Vec<usize> = ptr.split('/').filter_map(|x| x.parse().ok()).collect();
                let pic = at_mut(p, &ptr);
                if let ([pc, pt, pk], true) = (at.as_slice(), f(pic, "start") == cs && f(pic, "length") == len) {
                    return stretch_picture(p, *pc, *pt, *pk, to_end, f(a, "frame"));
                }
            }
            let Some((ns, new, sp)) = stretched(cs, ce, len, fd(&clip, "speed", 1.0), to_end, f(a, "frame")) else { return Ok(None) };
            let fps = f(&comps(p)[c], "fps");
            let snd = &mut crate::audio::aclips_mut(p, c, t)[k];
            set(snd, "start", num(ns));
            set(snd, "length", num(new));
            crate::audio::set_time(snd, &json!({ "speed": num(sp) }));
            crate::audio::settle(crate::audio::aclips_mut(p, c, t), s(a, "clip"), fps);
            Ok(None)
        },
    );
    r.def(
        "audio.fadeCurve",
        "Bend an audio clip's fades: -1 (quiet for longer, rising late) to 1 (rising early), 0 a straight line.",
        vec![str_("clip", "Audio clip id"), num_opt("in", "The fade-in's curve", -1.0, 1.0), num_opt("out", "The fade-out's curve", -1.0, 1.0)],
        |p, a| {
            let (c, t, k) = crate::audio::locate_audio_clip(p, s(a, "clip"))?;
            let clip = &mut crate::audio::aclips_mut(p, c, t)[k];
            for (arg, key) in [("in", "fadeInCurve"), ("out", "fadeOutCurve")] {
                if a.get(arg).is_some() {
                    let v = f(a, arg).clamp(-1.0, 1.0);
                    if v != 0.0 {
                        set(clip, key, json!(v));
                    } else {
                        del(clip, key);
                    }
                }
            }
            Ok(None)
        },
    );
    r.def(
        "audio.pasteClip",
        "Paste a copied audio clip (its JSON) onto an audio track at a frame, with a fresh id: its in-point, length, gain, fades and direction are kept. Its media must be in this project. Overwrites what it lands on. Returns the new id.",
        vec![str_("track", "Audio track id"), int_("start", "First comp frame", 0.0), json_("clip", "An audio clip, as copied", "AudioClip")],
        |p, a| {
            let (c, t) = locate_audio_track(p, s(a, "track"))?;
            let mut k = a["clip"].clone();
            if !k.is_object() || f(&k, "length") < 1.0 {
                return fail("audio.pasteClip: \"clip\" must be an audio clip.");
            }
            crate::audio::audio_duration(p, s(&k, "media"))?;
            let kid = json!(model::ids::uid("aclip"));
            set(&mut k, "id", kid.clone());
            set(&mut k, "start", a["start"].clone());
            // A link to a picture clip stays with the original.
            del(&mut k, "link");
            let fps = f(&comps(p)[c], "fps");
            let clips = crate::audio::aclips_mut(p, c, t);
            clips.push(k);
            crate::audio::settle(clips, kid.as_str().unwrap(), fps);
            Ok(Some(kid))
        },
    );
    r.def(
        "auto.pasteClip",
        "Paste a copied automation clip (its JSON, and its curve) onto an automation track at a frame, with a fresh id and its own copy of the curve. What it drives must still be in the comp. Returns the new id.",
        vec![
            str_("track", "Automation track id"),
            int_("start", "First frame", 0.0),
            json_("clip", "An automation clip, as copied", "AutomationClip"),
            json_opt("pattern", "The curve it plays (curve clips)", "Pattern"),
        ],
        |p, a| {
            let (c, t) = crate::automation::locate_auto_track(p, s(a, "track"))?;
            let mut k = a["clip"].clone();
            if !k.is_object() || f(&k, "length") < 1.0 {
                return fail("auto.pasteClip: \"clip\" must be an automation clip.");
            }
            crate::automation::check_target(p, c, &k["target"])?;
            if is(&k, "kind", "audio") {
                if !arr(&comps(p)[c], "audio").iter().any(|t| t["id"] == k["audio"]["track"]) {
                    return fail("The audio track this automation follows isn't in this comp.");
                }
            } else {
                // Its own curve: the copied one, or the one it still shares in this project.
                let mut pat = match a.get("pattern").filter(|x| x["points"].is_array()) {
                    Some(x) => x.clone(),
                    None => p["patterns"].get(s(&k, "pattern")).filter(|x| x.is_object()).cloned().ok_or("auto.pasteClip: a curve clip needs its pattern.")?,
                };
                let pid = model::ids::uid("pat");
                set(&mut pat, "id", json!(pid));
                obj_mut(p, "patterns").insert(pid.clone(), pat);
                set(&mut k, "pattern", json!(pid));
            }
            let kid = json!(model::ids::uid("auto"));
            set(&mut k, "id", kid.clone());
            set(&mut k, "start", a["start"].clone());
            let clips = crate::automation::auto_clips(p, c, t);
            clips.push(k);
            crate::automation::settle(clips, kid.as_str().unwrap());
            Ok(Some(kid))
        },
    );
}

/// A stretch of a clip (start, end, length, speed) by moving an edge to a frame: its new start, length and speed
/// (the speed stays within 0.05× to 16×), or None when nothing changes.
fn stretched(cs: f64, ce: f64, len: f64, speed: f64, to_end: bool, frame: f64) -> Option<(f64, f64, f64)> {
    // What the speed's range allows, in whole frames.
    let (least, most) = (jmax(1.0, (len * speed / 16.0).ceil()), jmax(1.0, (len * speed / 0.05).floor()));
    let want = if to_end { frame - cs } else { ce - frame };
    let new = jmax(least, jmin(most, want));
    // (A start can't go before the comp's.)
    let new = if to_end { new } else { jmin(new, ce) };
    if new == len {
        return None;
    }
    Some((if to_end { cs } else { ce - new }, new, jmax(0.05, jmin(16.0, round(speed * len / new * 1e4) / 1e4))))
}

/// clip.stretch: the picture clip, and its sound where it sat under it.
fn stretch_picture(p: &mut Value, c: usize, t: usize, k: usize, to_end: bool, frame: f64) -> R<Option<Value>> {
    crate::editing::assert_unlocked(track(p, c, t))?;
    let clip = clip_mut(p, c, t, k);
    let id = s(clip, "id").to_string();
    let (cs, ce, len) = (f(clip, "start"), end(clip), f(clip, "length"));
    let Some((ns, new, sp)) = stretched(cs, ce, len, fd(clip, "speed", 1.0), to_end, frame) else { return Ok(None) };
    let time = json!({ "speed": num(sp) });
    set(clip, "start", num(ns));
    set(clip, "length", num(new));
    crate::audio::set_time(clip, &time);
    let link = so(clip, "link").map(str::to_string);
    for ptr in crate::audio::linked_sounds(p, link.as_deref()) {
        let snd = at_mut(p, &ptr);
        if f(snd, "start") == cs && f(snd, "length") == len {
            set(snd, "start", num(ns));
            set(snd, "length", num(new));
            crate::audio::set_time(snd, &time);
        }
    }
    crate::core::settle_track(p, c, t, &id)?;
    Ok(None)
}

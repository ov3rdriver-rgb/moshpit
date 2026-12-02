//! The native app's paste and reset commands: copied effects, sound clips and automation clips land with fresh ids
//! and everything they carried; an effect resets to its defaults; the undo history names its steps.

use serde_json::{Value, json};

fn run(p: &Value, name: &str, args: Value) -> (Value, Value) {
    let (p, r) = commands::run_command(p, name, &args).unwrap_or_else(|e| panic!("{name}: {e}"));
    (p, r.unwrap_or(Value::Null))
}

/// A project with a solid on a 100-frame clip, a sound, and (comp id, clip id).
fn project() -> (Value, String, String) {
    let p = commands::new_project(vec![]);
    let comp = p["comps"][0]["id"].as_str().unwrap().to_string();
    let solid = json!({ "id": "gen", "name": "Solid", "hash": "h", "width": 64, "height": 64, "origin": "generator", "generator": { "type": "solid", "params": { "color": "#ff8000", "alpha": 1 } } });
    let song = json!({ "id": "song", "name": "Song", "hash": "s", "origin": "file", "path": "song.wav", "audio": { "duration": 20.0, "sampleRate": 48000, "channels": 2 } });
    let (p, _) = run(&p, "media.add", json!({ "item": solid }));
    let (p, _) = run(&p, "media.add", json!({ "item": song }));
    let (p, _) = run(&p, "comp.set", json!({ "comp": comp, "frames": 300 }));
    let track = p["comps"][0]["tracks"][0]["id"].clone();
    let (p, clip) = run(&p, "clip.addMedia", json!({ "track": track, "start": 0, "source": { "media": "gen" }, "length": 100 }));
    (p, comp, clip.as_str().unwrap().to_string())
}

fn chain<'a>(p: &'a Value, clip: &str) -> &'a Vec<Value> {
    p["comps"][0]["tracks"].as_array().unwrap().iter().flat_map(|t| t["clips"].as_array().unwrap()).find(|k| k["id"] == clip).unwrap()["chain"].as_array().unwrap()
}

#[test]
fn pasted_effects_keep_their_settings_lfos_and_look() {
    let (p, comp, clip) = project();
    let (p, a) = run(&p, "effect.add", json!({ "target": clip, "type": "rgb" }));
    let (p, b) = run(&p, "effect.add", json!({ "target": clip, "type": "noise" }));
    let key = commands::run_command(&p, "param.set", &json!({ "effect": a, "key": "amount", "value": 7 })).map(|x| x.0);
    let p = key.unwrap_or(p);
    let (p, _) = run(&p, "effect.set", json!({ "effect": b, "on": false, "seedMode": { "kind": "everyBeat" } }));
    let copied = chain(&p, &clip).clone();
    assert_eq!(copied.len(), 2);

    // Onto the comp's final chain: both, in order, with new ids.
    let (q, ids) = run(&p, "effect.paste", json!({ "target": format!("final:{comp}"), "effects": copied }));
    let fin = q["comps"][0]["finalChain"].as_array().unwrap();
    assert_eq!(fin.len(), 2);
    assert_eq!(ids.as_array().unwrap().len(), 2);
    for (new, old) in fin.iter().zip(&copied) {
        assert_ne!(new["id"], old["id"], "a pasted effect has its own id");
        assert_eq!(new["id"], ids.as_array().unwrap()[fin.iter().position(|f| f == new).unwrap()]);
        assert_eq!((&new["type"], &new["params"], new.get("on"), new.get("seedMode")), (&old["type"], &old["params"], old.get("on"), old.get("seedMode")));
        // The same randomness as the original: its seed key is the original's id (or the original's key).
        assert_eq!(new["seedKey"], *old.get("seedKey").filter(|k| !k.is_null()).unwrap_or(&old["id"]));
    }
    // The originals are untouched.
    assert_eq!(chain(&q, &clip), &copied);

    // At a place in a chain: between the two.
    let (q, _) = run(&p, "effect.paste", json!({ "target": clip, "effects": [copied[1]], "index": 1 }));
    let types: Vec<&str> = chain(&q, &clip).iter().map(|f| f["type"].as_str().unwrap()).collect();
    assert_eq!(types, ["rgb", "noise", "noise"]);
    assert_eq!(chain(&q, &clip)[2]["id"], copied[1]["id"], "the original moved down");

    // Nothing, an unknown effect, or nowhere: refused, the project unchanged.
    for args in [json!({ "target": clip, "effects": [] }), json!({ "target": clip, "effects": [{ "id": "x", "type": "nope", "params": {} }] }), json!({ "target": "gone", "effects": copied })] {
        assert!(commands::run_command(&p, "effect.paste", &args).is_err(), "{args}");
    }
}

#[test]
fn an_effect_resets_to_its_defaults() {
    let (p, _, clip) = project();
    let (p, fx) = run(&p, "effect.add", json!({ "target": clip, "type": "rgb" }));
    let fresh = chain(&p, &clip)[0].clone();
    let (key, def) = fresh["params"].as_object().unwrap().iter().find(|(_, v)| v.is_number()).map(|(k, v)| (k.clone(), v.clone())).expect("rgb has a number");
    let (p, _) = run(&p, "param.set", json!({ "effect": fx, "key": key, "value": def.as_f64().unwrap() + 1.0 }));
    let (p, _) = run(&p, "effect.set", json!({ "effect": fx, "on": false }));
    assert_ne!(chain(&p, &clip)[0]["params"], fresh["params"]);
    let (p, _) = run(&p, "effect.reset", json!({ "effect": fx }));
    let now = &chain(&p, &clip)[0];
    assert_eq!(now["params"], fresh["params"]);
    assert_eq!((&now["id"], &now["on"]), (&fresh["id"], &json!(false)), "its id and whether it is on stay");
}

#[test]
fn a_pasted_sound_clip_keeps_what_it_carried() {
    let (p, comp, _) = project();
    let (p, track) = run(&p, "audio.addTrack", json!({ "comp": comp }));
    let (p, clip) = run(&p, "audio.addClip", json!({ "track": track, "start": 0, "media": "song", "in": 2.5, "length": 60, "gain": 0.5 }));
    let mut copied = p["comps"][0]["audio"][0]["clips"][0].clone();
    copied["fadeIn"] = json!(6);
    let (q, new) = run(&p, "audio.pasteClip", json!({ "track": track, "start": 120, "clip": copied }));
    let clips = q["comps"][0]["audio"][0]["clips"].as_array().unwrap();
    assert_eq!(clips.len(), 2);
    let k = clips.iter().find(|k| k["id"] == new).unwrap();
    assert_ne!(new, clip);
    assert_eq!((k["start"].as_f64(), k["length"].as_f64(), k["in"].as_f64(), k["gain"].as_f64(), k["fadeIn"].as_f64()), (Some(120.0), Some(60.0), Some(2.5), Some(0.5), Some(6.0)));
    // Onto another clip: it overwrites, as a placed clip does.
    let (q, _) = run(&p, "audio.pasteClip", json!({ "track": track, "start": 30, "clip": copied }));
    let clips = q["comps"][0]["audio"][0]["clips"].as_array().unwrap();
    let first = clips.iter().find(|k| k["id"] == clip).unwrap();
    assert_eq!(first["length"].as_f64(), Some(30.0), "the clip under it was trimmed: {clips:?}");
    // A sound that isn't in this project, or no clip at all.
    let mut alien = copied.clone();
    alien["media"] = json!("elsewhere");
    assert!(commands::run_command(&p, "audio.pasteClip", &json!({ "track": track, "start": 0, "clip": alien })).is_err());
    assert!(commands::run_command(&p, "audio.pasteClip", &json!({ "track": track, "start": 0, "clip": "x" })).is_err());
}

#[test]
fn a_pasted_curve_clip_gets_its_own_curve() {
    let (p, comp, _) = project();
    let (p, track) = run(&p, "auto.addTrack", json!({ "comp": comp }));
    let (p, clip) = run(&p, "auto.addClip", json!({ "track": track, "start": 0, "length": 48, "target": { "media": "gen", "param": "alpha" }, "kind": "curve", "preset": "sine" }));
    let copied = p["comps"][0]["automation"][0]["clips"][0].clone();
    let pat = p["patterns"][copied["pattern"].as_str().unwrap()].clone();
    assert!(pat["points"].as_array().is_some_and(|a| !a.is_empty()));

    // Cut: the clip goes and its curve with it; the copy carried the curve, so it pastes back.
    let (cut, _) = run(&p, "auto.removeClip", json!({ "clip": clip }));
    assert!(cut["patterns"].as_object().is_none_or(|m| m.is_empty()), "the cut clip's curve went with it");
    let (q, new) = run(&cut, "auto.pasteClip", json!({ "track": track, "start": 96, "clip": copied, "pattern": pat }));
    let k = q["comps"][0]["automation"][0]["clips"].as_array().unwrap().iter().find(|k| k["id"] == new).unwrap().clone();
    assert_eq!((k["start"].as_f64(), k["length"].as_f64(), &k["target"]), (Some(96.0), Some(48.0), &copied["target"]));
    let pid = k["pattern"].as_str().unwrap();
    assert_ne!(pid, copied["pattern"].as_str().unwrap(), "its own curve");
    assert_eq!(q["patterns"][pid]["points"], pat["points"]);
    assert_eq!(q["patterns"][pid]["id"], json!(pid));

    // Without the curve in the paste, the one still in the project is copied.
    let (q, new) = run(&p, "auto.pasteClip", json!({ "track": track, "start": 96, "clip": copied }));
    let k = q["comps"][0]["automation"][0]["clips"].as_array().unwrap().iter().find(|k| k["id"] == new).unwrap().clone();
    assert_eq!(q["patterns"][k["pattern"].as_str().unwrap()]["points"], pat["points"]);
    assert_eq!(q["patterns"].as_object().unwrap().len(), 2);
    // With neither, or with what it drove gone: refused.
    assert!(commands::run_command(&cut, "auto.pasteClip", &json!({ "track": track, "start": 0, "clip": copied })).is_err());
    let mut lost = copied.clone();
    lost["target"] = json!({ "media": "gone", "param": "alpha" });
    assert!(commands::run_command(&p, "auto.pasteClip", &json!({ "track": track, "start": 0, "clip": lost, "pattern": pat })).is_err());
}

#[test]
fn the_history_names_its_steps() {
    assert_eq!(commands::step_name("clip.rippleDelete", &json!({ "clip": "c" })), "Ripple delete clip");
    assert_eq!(commands::step_name("effect.add", &json!({ "target": "c", "type": "rgb" })), "Add effect: rgb");
    assert_eq!(commands::step_name("param.set", &json!({ "effect": "e", "key": "amount", "value": 1 })), "Change setting: amount");
    assert_eq!(commands::step_name("auto.moveClip", &json!({})), "Move automation clip");

    let (mut p, _, clip) = project();
    let mut h = commands::History::new(3);
    h.run(&mut p, "effect.add", &json!({ "target": clip, "type": "rgb" })).unwrap();
    h.run(&mut p, "effect.add", &json!({ "target": clip, "type": "noise" })).unwrap();
    assert_eq!(h.undo_names, ["Add effect: rgb", "Add effect: noise"]);
    // A refused command leaves no step.
    assert!(h.run(&mut p, "effect.add", &json!({ "target": "gone", "type": "rgb" })).is_err());
    assert_eq!(h.undo_names.len(), 2);
    assert!(h.undo(&mut p));
    assert_eq!((h.undo_names.as_slice(), h.redo_names.as_slice()), (&["Add effect: rgb".to_string()][..], &["Add effect: noise".to_string()][..]));
    assert!(h.redo(&mut p));
    assert_eq!(h.undo_names, ["Add effect: rgb", "Add effect: noise"]);
    assert!(h.redo_names.is_empty());
    // A new step after an undo drops what redo held; the names stay as long as the steps, past the limit too.
    h.undo(&mut p);
    for kind in ["blur", "glow", "wave"] {
        h.run(&mut p, "effect.add", &json!({ "target": clip, "type": kind })).unwrap();
    }
    assert!(h.redo_names.is_empty());
    assert_eq!(h.undo_names.len(), h.undo.len());
    assert_eq!(h.undo_names, ["Add effect: blur", "Add effect: glow", "Add effect: wave"]);
}
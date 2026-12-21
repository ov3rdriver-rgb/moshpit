//! A picture clip's edges stop where its sources do, and clip.stretch changes its speed instead (native; a clip
//! dragged past its video only froze the last frame).

use serde_json::{Value, json};

/// A comp at 30 fps with a 4 s video (120 frames) on its first track, as a 60-frame clip from 1 s in.
fn project() -> Value {
    let mut p = commands::new_project(vec![]);
    p["media"] = json!([{ "id": "v", "name": "v.mp4", "hash": "h", "width": 64, "height": 64, "origin": "import", "video": { "duration": 4.0, "fps": 30.0 } }]);
    p["comps"][0]["fps"] = json!(30);
    p["comps"][0]["frames"] = json!(600);
    p["comps"][0]["tracks"][0]["clips"] = json!([{ "id": "a", "kind": "mosh", "start": 100, "length": 60, "sources": [{ "media": "v", "in": 1.0 }], "chain": [] }]);
    p
}

fn clip(p: &Value) -> &Value {
    &p["comps"][0]["tracks"][0]["clips"][0]
}

fn run(p: &Value, name: &str, args: Value) -> Value {
    commands::run_command(p, name, &args).unwrap().0
}

fn span(p: &Value) -> (f64, f64) {
    (clip(p)["start"].as_f64().unwrap(), clip(p)["length"].as_f64().unwrap())
}

#[test]
fn an_end_stops_at_the_end_of_the_video() {
    let p = project();
    // 120 frames, 30 used up by the in-point: 90 at most.
    let q = run(&p, "clip.trim", json!({ "clip": "a", "edge": "end", "frame": 400 }));
    assert_eq!(span(&q), (100.0, 90.0));
    // Shorter is as ever.
    assert_eq!(span(&run(&p, "clip.trim", json!({ "clip": "a", "edge": "end", "frame": 130 }))), (100.0, 30.0));
    // At double speed half as many frames fit.
    // At double speed half as many frames fit: speeding the clip up cuts it back to them.
    let fast = run(&p, "clip.set", json!({ "clip": "a", "speed": 2 }));
    assert_eq!(span(&fast), (100.0, 45.0), "faster: the clip ends where its video now does");
    // A clip left looping is as long as it likes; back to holding, it is cut back.
    let long = run(&run(&p, "clip.set", json!({ "clip": "a", "end": "loop" })), "clip.trim", json!({ "clip": "a", "edge": "end", "frame": 400 }));
    assert_eq!(span(&run(&long, "clip.set", json!({ "clip": "a", "end": "hold" }))), (100.0, 90.0));
    // Slower never shortens it.
    assert_eq!(span(&run(&p, "clip.set", json!({ "clip": "a", "speed": 0.5 }))), (100.0, 60.0));
    let fast = run(&run(&fast, "clip.trim", json!({ "clip": "a", "edge": "end", "frame": 110 })), "clip.trim", json!({ "clip": "a", "edge": "end", "frame": 400 }));
    assert_eq!(span(&fast), (100.0, 45.0));
    // A looping clip, and a clip of a picture, go on as far as they are dragged.
    let looped = run(&p, "clip.set", json!({ "clip": "a", "end": "loop" }));
    assert_eq!(span(&run(&looped, "clip.trim", json!({ "clip": "a", "edge": "end", "frame": 400 }))), (100.0, 300.0));
    let mut still = p.clone();
    still["media"][0].as_object_mut().unwrap().remove("video");
    assert_eq!(span(&run(&still, "clip.trim", json!({ "clip": "a", "edge": "end", "frame": 400 }))), (100.0, 300.0));
    // A ripple trim stops there too.
    assert_eq!(span(&run(&p, "clip.rippleTrim", json!({ "clip": "a", "edge": "end", "frames": -200 }))), (100.0, 90.0));
}

#[test]
fn a_start_stops_at_the_start_of_the_video() {
    let p = project();
    // The in-point is 30 frames in: the start goes 30 earlier and no more.
    let q = run(&p, "clip.trim", json!({ "clip": "a", "edge": "start", "frame": 0 }));
    assert_eq!(span(&q), (70.0, 90.0));
    assert_eq!(clip(&q)["sources"][0]["in"], json!(0));
}

#[test]
fn a_stretch_changes_the_speed_and_keeps_the_content() {
    let p = project();
    let q = run(&p, "clip.stretch", json!({ "clip": "a", "edge": "end", "frame": 220 }));
    assert_eq!(span(&q), (100.0, 120.0));
    assert_eq!(clip(&q)["speed"], json!(0.5));
    assert_eq!(clip(&q)["sources"][0]["in"], json!(1.0), "the same part of the video");
    // Squeezed from the start: the end stays.
    let q = run(&p, "clip.stretch", json!({ "clip": "a", "edge": "start", "frame": 130 }));
    assert_eq!(span(&q), (130.0, 30.0));
    assert_eq!(clip(&q)["speed"], json!(2));
    // Back to its own length: speed 1 is no speed at all.
    let back = run(&q, "clip.stretch", json!({ "clip": "a", "edge": "start", "frame": 100 }));
    assert_eq!(span(&back), (100.0, 60.0));
    assert!(clip(&back).get("speed").is_none());
    // The speed's range (0.05× to 16×) stops it.
    let tiny = run(&p, "clip.stretch", json!({ "clip": "a", "edge": "end", "frame": 101 }));
    assert_eq!(span(&tiny), (100.0, 4.0));
    assert_eq!(clip(&tiny)["speed"], json!(15));
    // A stretched clip's end still stops where its video does, at its new speed.
    let slow = run(&p, "clip.stretch", json!({ "clip": "a", "edge": "end", "frame": 220 }));
    assert_eq!(span(&run(&slow, "clip.trim", json!({ "clip": "a", "edge": "end", "frame": 900 }))), (100.0, 179.0));
}

/// The same comp with a 4 s sound on its first audio track: a 60-frame clip from 1 s in.
fn sound() -> Value {
    let mut p = project();
    p["media"].as_array_mut().unwrap().push(json!({ "id": "s", "name": "s.wav", "hash": "hs", "width": 0, "height": 0, "origin": "import", "audio": { "duration": 4.0, "sampleRate": 48000, "channels": 2 } }));
    let t = commands::run_command(&p, "audio.addTrack", &json!({ "comp": p["comps"][0]["id"] })).unwrap();
    let mut p = t.0;
    p["comps"][0]["audio"][0]["clips"] = json!([{ "id": "s1", "start": 100, "length": 60, "media": "s", "in": 1.0, "gain": 1 }]);
    p
}

fn snd(p: &Value) -> (f64, f64, f64) {
    let k = &p["comps"][0]["audio"][0]["clips"][0];
    (k["start"].as_f64().unwrap(), k["length"].as_f64().unwrap(), k["in"].as_f64().unwrap())
}

#[test]
fn a_sound_clip_stops_at_the_ends_of_its_audio() {
    let p = sound();
    // 4 s is 120 frames, 30 behind the in-point: 90 at most; the start goes 30 earlier and no more.
    assert_eq!(snd(&run(&p, "audio.trimClip", json!({ "clip": "s1", "edge": "end", "frame": 400 }))), (100.0, 90.0, 1.0));
    assert_eq!(snd(&run(&p, "audio.trimClip", json!({ "clip": "s1", "edge": "start", "frame": 0 }))), (70.0, 90.0, 0.0));
    assert_eq!(snd(&run(&p, "audio.trimClip", json!({ "clip": "s1", "edge": "end", "frame": 130 }))), (100.0, 30.0, 1.0));
    // Faster cuts it back; a slip stops where the clip would run out of sound.
    let long = run(&p, "audio.trimClip", json!({ "clip": "s1", "edge": "end", "frame": 190 }));
    assert_eq!(snd(&run(&long, "audio.setClip", json!({ "clip": "s1", "speed": 2 }))), (100.0, 45.0, 1.0));
    assert_eq!(snd(&run(&p, "audio.setClip", json!({ "clip": "s1", "in": 3.5 }))), (100.0, 60.0, 2.0));
    assert_eq!(commands::sound_room(&p, &p["comps"][0]["audio"][0]["clips"][0], 30.0, false), 30.0);
}

#[test]
fn a_sound_clip_stretches() {
    let p = sound();
    let q = run(&p, "audio.stretch", json!({ "clip": "s1", "edge": "end", "frame": 220 }));
    assert_eq!(snd(&q), (100.0, 120.0, 1.0));
    assert_eq!(q["comps"][0]["audio"][0]["clips"][0]["speed"], json!(0.5));
    let q = run(&p, "audio.stretch", json!({ "clip": "s1", "edge": "start", "frame": 130 }));
    assert_eq!(snd(&q), (130.0, 30.0, 1.0));
    assert_eq!(q["comps"][0]["audio"][0]["clips"][0]["speed"], json!(2));
    // Linked to the picture over it, the two stretch as one from either.
    let mut l = p.clone();
    l["comps"][0]["tracks"][0]["clips"][0]["link"] = json!("L");
    l["comps"][0]["audio"][0]["clips"][0]["link"] = json!("L");
    let q = run(&l, "audio.stretch", json!({ "clip": "s1", "edge": "end", "frame": 220 }));
    assert_eq!((span(&q), snd(&q)), ((100.0, 120.0), (100.0, 120.0, 1.0)));
    assert_eq!(clip(&q)["speed"], json!(0.5));
}

#[test]
fn a_path_point_is_a_setting() {
    let mut p = project();
    p["comps"][0]["tracks"][0]["clips"][0]["chain"] = json!([{ "id": "fx", "type": "color", "on": true, "params": { "maskOn": true, "maskFrom": "path", "maskPath": [[0.1, 0.1], [0.9, 0.1], [0.5, 0.9]] }, "seedMode": { "kind": "fixed" } }]);
    let fx = |p: &Value| p["comps"][0]["tracks"][0]["clips"][0]["chain"][0].clone();
    let q = run(&p, "param.set", json!({ "effect": "fx", "key": "maskPath.2.y", "value": 0.7 }));
    assert_eq!(fx(&q)["params"]["maskPath"], json!([[0.1, 0.1], [0.9, 0.1], [0.5, 0.7]]));
    assert!(fx(&q)["params"].get("maskPath.2.y").is_none(), "the point lives in the path");
    assert!(commands::run_command(&p, "param.set", &json!({ "effect": "fx", "key": "maskPath.3.x", "value": 0.7 })).is_err(), "no fourth point");
    // It takes an LFO, and is an automation target while it is there.
    let q = run(&p, "param.animate", json!({ "effect": "fx", "param": "maskPath.0.x", "lfo": { "min": 0.1, "max": 0.4 } }));
    assert!(fx(&q)["anim"]["maskPath.0.x"].is_object());
    let comp = &p["comps"][0];
    assert!(commands::target_def(comp, &json!({ "effect": "fx", "param": "maskPath.1.x" }), &[]).is_some_and(|d| d.automatable()));
    assert!(commands::target_def(comp, &json!({ "effect": "fx", "param": "maskPath.7.x" }), &[]).is_none());
    // The Mask effect takes mask settings with nothing else.
    let m = commands::run_command(&p, "effect.add", &json!({ "target": "a", "type": "mask" })).unwrap();
    let id = m.1.clone().unwrap();
    let q = run(&m.0, "param.set", json!({ "effect": id, "key": "maskFrom", "value": "person" }));
    assert_eq!(q["comps"][0]["tracks"][0]["clips"][0]["chain"][1]["params"]["maskFrom"], json!("person"));
}

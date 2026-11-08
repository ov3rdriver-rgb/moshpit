//! The project tests that aren't commands (packages/project/test/project.test.ts), translated: tempo grid and
//! labels, snapping, tap tempo, the pencil's drawn steps, freeze staleness, groups, and undo.

use commands::timing::{Snap, SnapMode, bar_beat, grid_lines, snap, tap_tempo};
use commands::{History, draw_steps, run_command};
use serde_json::{Value, json};

fn run(p: &Value, name: &str, args: Value) -> (Value, Option<Value>) {
    run_command(p, name, &args).unwrap_or_else(|e| panic!("{name}: {e}"))
}

fn main_comp(p: &Value) -> &Value {
    p["comps"].as_array().unwrap().iter().find(|c| c["id"] == p["mainComp"]).unwrap()
}

#[test]
fn beat_grid_and_labels() {
    // 120 bpm at 30 fps: 15 frames a beat, first downbeat at frame 15.
    let tempo = json!({ "bpm": 120, "offset": 0.5, "beatsPerBar": 4 });
    let frames = |bars| grid_lines(&tempo, 30.0, 0.0, if bars { 200.0 } else { 80.0 }, bars).iter().map(|g| g.0).collect::<Vec<_>>();
    assert_eq!(frames(false), [0.0, 15.0, 30.0, 45.0, 60.0, 75.0]);
    assert_eq!(frames(true), [15.0, 75.0, 135.0, 195.0]);
    assert_eq!(bar_beat(&tempo, 30.0, 15.0), "1.1");
    assert_eq!(bar_beat(&tempo, 30.0, 60.0), "1.4");
    assert_eq!(bar_beat(&tempo, 30.0, 75.0), "2.1");
}

#[test]
fn snaps_to_beats_bars_markers_and_edges() {
    let tempo = json!({ "bpm": 120, "offset": 0.5, "beatsPerBar": 4 });
    let at = |frame: f64, mode| snap(frame, &Snap { mode, fps: 30.0, frames: 300.0, tempo: &tempo, markers: &[52.0], playhead: 200.0, edges: &[100.0], tolerance: 4.0 });
    assert_eq!(at(33.0, SnapMode::Beats), 30.0);
    assert_eq!(at(33.0, SnapMode::Off), 33.0);
    assert_eq!(at(70.0, SnapMode::Bars), 75.0);
    assert_eq!(at(54.0, SnapMode::Frames), 52.0);
    assert_eq!(at(98.0, SnapMode::Frames), 100.0);
    assert_eq!(at(90.0, SnapMode::Frames), 90.0);
}

#[test]
fn tap_tempo_needs_three_taps() {
    assert_eq!(tap_tempo(&[0.0, 500.0]), None);
    assert_eq!(tap_tempo(&[0.0, 500.0, 1000.0, 1500.0]), Some(120.0));
}

#[test]
fn draw_steps_writes_holds_and_brings_the_curve_back() {
    let pt = |t: f64, v: f64, shape: &str| json!({ "t": t, "v": v, "shape": shape, "tension": 0 });
    let ramp = vec![pt(0.0, 0.0, "linear"), pt(40.0, 1.0, "linear")];
    let out = draw_steps(&ramp, &[(1, 0.2), (2, 0.9)], 10.0, 40.0, false);
    let tv: Vec<(f64, f64, String)> = out.iter().map(|p| (p["t"].as_f64().unwrap(), p["v"].as_f64().unwrap(), p["shape"].as_str().unwrap().to_string())).collect();
    assert_eq!(tv, [(0.0, 0.0, "linear".into()), (10.0, 0.2, "hold".into()), (20.0, 0.9, "hold".into()), (30.0, 0.75, "linear".into()), (40.0, 1.0, "linear".into())]);
    // The point after the run takes the shape the curve had there.
    let held = vec![pt(0.0, 0.3, "hold"), ramp[1].clone()];
    let o = &draw_steps(&held, &[(1, 0.2)], 10.0, 40.0, false)[2];
    assert_eq!((o["t"].as_f64(), o["v"].as_f64(), o["shape"].as_str()), (Some(20.0), Some(0.3), Some("hold")));
    // Points under the run go; a run to the end of a looping pattern wraps with no point after it.
    let busy = vec![ramp[0].clone(), pt(15.0, 0.5, "linear"), ramp[1].clone()];
    let ts: Vec<f64> = draw_steps(&busy, &[(1, 0.2)], 10.0, 40.0, false).iter().map(|p| p["t"].as_f64().unwrap()).collect();
    assert_eq!(ts, [0.0, 10.0, 20.0, 40.0]);
    let wrap: Vec<(f64, String)> = draw_steps(&ramp, &[(3, 0.1)], 10.0, 40.0, true).iter().map(|p| (p["t"].as_f64().unwrap(), p["shape"].as_str().unwrap().to_string())).collect();
    assert_eq!(wrap, [(0.0, "linear".into()), (30.0, "hold".into())]);
    assert_eq!(draw_steps(&ramp, &[], 10.0, 40.0, true), ramp);
}

fn img() -> Value {
    json!({ "id": "img", "name": "a.png", "hash": "h1", "width": 400, "height": 300, "origin": "file", "path": "/art/a.png" })
}
fn vid(id: &str) -> Value {
    json!({ "id": id, "name": "f.mov", "hash": id, "width": 640, "height": 360, "origin": "resample", "path": "/f.mov", "video": { "fps": 25, "duration": 4, "frames": 100, "hasAudio": false } })
}

#[test]
fn a_freeze_goes_stale_when_what_it_rendered_changes() {
    let p = commands::new_project(vec![img()]);
    let track = main_comp(&p)["tracks"][0]["id"].as_str().unwrap().to_string();
    let (p, _) = run(&p, "media.add", json!({ "item": vid("fz") }));
    let (p, _) = run(&p, "track.freeze", json!({ "track": track, "media": "fz", "from": 0, "to": 100 }));
    let sig = main_comp(&p)["tracks"][0]["frozen"]["sig"].as_str().unwrap().to_string();
    assert!(sig.len() == 8 && sig.chars().all(|c| c.is_ascii_hexdigit()));
    let stale = |p: &Value| commands::freeze::freeze_stale(p, &track).unwrap();
    assert!(!stale(&p));
    // Mixer settings don't count; the comp seed and the tempo do; a media rename doesn't.
    assert!(!stale(&run(&p, "track.set", json!({ "track": track, "opacity": 0.5, "mute": true, "blend": "screen" })).0));
    assert!(stale(&run(&p, "comp.set", json!({ "comp": p["mainComp"], "seed": 9 })).0));
    assert!(stale(&run(&p, "tempo.set", json!({ "bpm": 99 })).0));
    assert!(!stale(&run(&p, "media.set", json!({ "media": "img", "name": "renamed" })).0));
    // Refreezing with a new video takes a fresh signature, and the old video leaves the project.
    let (q, _) = run(&p, "comp.set", json!({ "comp": p["mainComp"], "seed": 9 }));
    let (q, _) = run(&q, "media.add", json!({ "item": vid("fz2") }));
    let (q, _) = run(&q, "track.freeze", json!({ "track": track, "media": "fz2", "from": 0, "to": 100 }));
    assert!(!stale(&q));
    assert!(!q["media"].as_array().unwrap().iter().any(|m| m["id"] == "fz"));
    // Edits to a frozen track are refused until it's unfrozen.
    let clip = main_comp(&q)["tracks"][0]["clips"][0]["id"].clone();
    assert_eq!(run_command(&q, "clip.move", &json!({ "clip": clip, "start": 3 })).unwrap_err(), "Track 1 is frozen.");
}

#[test]
fn groups_hold_their_tracks_and_come_apart() {
    let p = commands::new_project(vec![img()]);
    let main = p["mainComp"].clone();
    let (p, _) = run(&p, "comp.set", json!({ "comp": main, "frames": 100 }));
    let t0 = main_comp(&p)["tracks"][0]["id"].clone();
    let (p, g) = run(&p, "track.group", json!({ "comp": main, "tracks": [t0] }));
    let g = g.unwrap();
    assert!(commands::group_of(&p, g.as_str().unwrap()).unwrap().is_some());
    assert_eq!(p["comps"].as_array().unwrap().len(), 2);
    let (p, ids) = run(&p, "track.ungroup", json!({ "clip": g }));
    assert_eq!(ids.unwrap().as_array().unwrap().len(), 1);
    assert_eq!(p["comps"].as_array().unwrap().len(), 1);
}

#[test]
fn history_undoes_and_redoes() {
    let mut p = commands::new_project(vec![img()]);
    let first = p.clone();
    let mut h = History::new(100);
    let main = p["mainComp"].clone();
    h.run(&mut p, "comp.set", &json!({ "comp": main, "seed": 1 })).unwrap();
    h.run(&mut p, "comp.set", &json!({ "comp": main, "seed": 2 })).unwrap();
    assert!(h.run(&mut p, "comp.set", &json!({ "comp": main, "seed": -1 })).is_err());
    assert_eq!(h.undo.len(), 2);
    assert!(h.undo(&mut p) && h.undo(&mut p));
    assert_eq!(p, first);
    assert!(!h.undo(&mut p));
    assert!(h.redo(&mut p));
    assert_eq!(main_comp(&p)["seed"], 1);
}

#[test]
fn every_command_has_a_description_and_valid_args() {
    let all = commands::commands();
    assert_eq!(all.len(), 108);
    for c in all {
        assert!(!c.description.is_empty(), "{}", c.name);
        for a in &c.args {
            assert!(!a.description.is_empty(), "{}.{}", c.name, a.name);
        }
    }
    assert_eq!(run_command(&json!({}), "nope", &json!({})).unwrap_err(), "Unknown command \"nope\".");
}

//! A colour clip's colour can be automated one channel at a time: `color.r`, `color.g` and `color.b` (0–255) are
//! targets like any number, starting where the colour is.

use serde_json::{Value, json};

fn run(p: &Value, name: &str, args: Value) -> (Value, Option<Value>) {
    commands::run_command(p, name, &args).unwrap_or_else(|e| panic!("{name}: {e}"))
}

fn project() -> (Value, Value) {
    let p = commands::new_project(vec![]);
    let comp = p["comps"][0]["id"].clone();
    let item = json!({ "id": "gen", "name": "Solid colour", "hash": "h", "width": 64, "height": 64, "origin": "generator", "generator": { "type": "solid", "params": { "color": "#ff8000", "alpha": 1 } } });
    (run(&p, "media.add", json!({ "item": item })).0, comp)
}

#[test]
fn a_colour_channel_is_an_automation_target() {
    let (p, comp) = project();
    let (p, track) = run(&p, "auto.addTrack", json!({ "comp": comp }));
    let (p, clip) = run(&p, "auto.addClip", json!({ "track": track.unwrap(), "start": 0, "length": 48, "target": { "media": "gen", "param": "color.g" }, "kind": "curve" }));
    let clip = clip.unwrap();
    let k = p["comps"][0]["automation"][0]["clips"].as_array().unwrap().iter().find(|k| k["id"] == clip).unwrap().clone();
    let pat = &p["patterns"][k["pattern"].as_str().unwrap()];
    // The curve starts at the colour's green: 0x80 of 255.
    let v = pat["points"][0]["v"].as_f64().unwrap();
    assert!((v - 128.0 / 255.0).abs() < 0.01, "starts at the colour's green, {v}");
}

#[test]
fn a_colour_channel_takes_an_lfo() {
    let (p, _) = project();
    let (p, _) = run(&p, "param.animate", json!({ "media": "gen", "param": "color.b", "lfo": { "shape": "sine" } }));
    assert!(p["media"][0]["generator"]["anim"]["color.b"].is_object());
    assert!(commands::run_command(&p, "param.animate", &json!({ "media": "gen", "param": "color.x", "lfo": {} })).is_err(), "only r, g and b");
}

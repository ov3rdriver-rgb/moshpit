//! The comp's look (native): Dry/wet grows effects from neutral, Chaos pushes them, Trails / Heat / Bright add
//! stages after the final chain, React and Decay act on audio followers through `apply_automation`, the EQ window
//! feeds "focus"; and a comp without a look comes out of automation unchanged.

use modulate::look;
use modulate::{Comp, FeatureSampler, SourceLib, Tempo, apply_automation};
use serde_json::{Value, json};
use std::collections::HashMap;

fn comp(look: Value) -> Comp {
    let mut c = json!({
        "id": "c", "fps": 30, "frames": 300, "longSide": 512, "aspect": "1:1", "background": "black", "seed": 1,
        "tracks": [{ "id": "t", "clips": [{ "id": "k", "start": 0, "length": 300, "chain": [
            { "id": "dm", "type": "datamosh", "params": { "amount": 0.4 } },
            { "id": "rgb", "type": "rgb", "params": { "rx": 14, "ry": 0, "bx": -10, "by": 4 } },
            { "id": "asc", "type": "edges", "params": {} },
            { "id": "drv", "type": "glow", "params": { "amount": 0 } }
        ] }] }],
        "audio": [{ "id": "a", "clips": [{ "id": "ac", "start": 0, "length": 300, "media": "m" }] }],
        "automation": [{ "id": "at", "clips": [{ "id": "x", "start": 0, "length": 300, "kind": "audio",
            "target": { "effect": "drv", "param": "amount" },
            "audio": { "track": "a", "feature": "focus", "amount": 0.2, "attack": 5, "release": 100 } }] }]
    });
    if !look.is_null() {
        c["look"] = look;
    }
    serde_json::from_value(c).unwrap()
}

/// Bass at 1, everything else at 0.
struct Bass;
impl FeatureSampler for Bass {
    fn sample(&self, _: &str, feature: &str, _: f64) -> f64 {
        if feature == "bass" { 1.0 } else { 0.0 }
    }
    fn onset_count(&self, _: &str, _: f64) -> f64 {
        0.0
    }
    fn onsets(&self, _: &str) -> Vec<f64> {
        vec![]
    }
}

fn at(c: &Comp) -> Comp {
    apply_automation(c, 30.0, &HashMap::new(), &Tempo::default(), Some(&Bass), &[], SourceLib::default())
}

fn param(c: &Comp, id: &str, key: &str) -> f64 {
    c.effects().into_iter().find(|f| f.id == id).and_then(|f| f.params.get(key)).and_then(Value::as_f64).unwrap_or(f64::NAN)
}

#[test]
fn no_look_no_change() {
    let c = comp(Value::Null);
    let out = at(&c);
    assert!(out.final_chain.is_empty());
    assert_eq!(param(&out, "dm", "amount"), 0.4);
    assert_eq!(param(&out, "rgb", "rx"), 14.0);
    // "focus" means nothing without a look: the follower reads 0.
    assert_eq!(param(&out, "drv", "amount"), 0.0);
}

#[test]
fn dry_wet_grows_from_neutral() {
    let half = at(&comp(json!({ "wet": 0.5 })));
    assert!((param(&half, "dm", "amount") - 0.2).abs() < 1e-9);
    assert!((param(&half, "rgb", "rx") - 7.0).abs() < 1e-9);
    assert!(half.effects().iter().find(|f| f.id == "asc").unwrap().on, "no strength setting: still on at half");
    let dry = at(&comp(json!({ "wet": 0.0 })));
    assert_eq!(param(&dry, "dm", "amount"), 0.0);
    assert_eq!(param(&dry, "rgb", "rx"), 0.0);
    assert!(!dry.effects().iter().find(|f| f.id == "asc").unwrap().on, "dry switches it off");
}

#[test]
fn chaos_pushes_past_the_setting() {
    let wild = at(&comp(json!({ "chaos": 1.0 })));
    assert!((param(&wild, "rgb", "rx") - 28.0).abs() < 1e-9);
    assert!((param(&wild, "dm", "amount") - 0.8).abs() < 1e-9);
    let calm = at(&comp(json!({ "chaos": 0.0 })));
    assert!((param(&calm, "rgb", "rx") - 7.0).abs() < 1e-9);
}

#[test]
fn stages_after_the_final_chain() {
    let out = at(&comp(json!({ "trails": 0.5, "heat": 0.4, "bright": 0.75 })));
    let kinds: Vec<&str> = out.final_chain.iter().map(|f| f.kind.as_str()).collect();
    assert_eq!(kinds, ["color", "glow", "feedback"]);
    assert!((out.final_chain[0].params["bright"].as_f64().unwrap() - 0.3).abs() < 1e-9);
    assert!((out.final_chain[2].params["amount"].as_f64().unwrap() - 0.48).abs() < 0.006);
    // Heat listens to the EQ window: the full window averages bass (1) with seven silent bands; bass alone is 1.
    let wide = at(&comp(json!({ "heat": 1.0 }))).final_chain[0].params["amount"].as_f64().unwrap();
    let bass = at(&comp(json!({ "heat": 1.0, "eqLo": 0.13, "eqHi": 0.2 }))).final_chain[0].params["amount"].as_f64().unwrap();
    assert!(bass > wide * 2.0, "bass {bass} vs wide {wide}");
}

#[test]
fn react_and_the_eq_window_drive_followers() {
    // "focus" over bass only: the follower reads 1 (× amount 0.2 of glow's 0–3 range).
    let base = param(&at(&comp(json!({ "eqLo": 0.13, "eqHi": 0.2 }))), "drv", "amount");
    let hot = param(&at(&comp(json!({ "eqLo": 0.13, "eqHi": 0.2, "react": 1.0 }))), "drv", "amount");
    let off = param(&at(&comp(json!({ "eqLo": 0.13, "eqHi": 0.2, "react": 0.0 }))), "drv", "amount");
    assert!(base > 0.5, "base {base}");
    assert!((hot - base * 3.0).abs() < 0.02, "react 1 triples it: {hot} vs {base}");
    assert_eq!(off, 0.0);
}

#[test]
fn knobs_are_automation_targets() {
    assert!(look::param_def("react").is_some());
    assert!(look::param_def("nope").is_none());
    assert_eq!(look::eq_bands(None), (0, 7));
    assert!(!look::active(json!({ "react": 0.5, "wet": 1 }).as_object()));
    assert!(look::active(json!({ "react": 0.6 }).as_object()));
}

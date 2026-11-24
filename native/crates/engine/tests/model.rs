//! The engine's model against the TypeScript one: every effect's param schema (keys, kinds, ranges, defaults),
//! the base mix's, the recipes, and a project file loaded with the engine's schemas.

use engine::basemix::base_params;
use engine::params::{Kind, ParamDef};
use engine::{Still, apply_recipe, effects};
use serde_json::{Value, json};
use std::path::PathBuf;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}
fn manifest() -> Value {
    serde_json::from_str(&std::fs::read_to_string(root().join("tests/oracle/manifest.json")).unwrap()).unwrap()
}

/// A param as the TypeScript schema dump writes it.
fn as_ts(d: &ParamDef) -> Value {
    let mut o = json!({ "label": d.label, "animatable": d.animatable });
    let m = o.as_object_mut().unwrap();
    match &d.kind {
        Kind::Number { min, max, step, default, pick } => {
            m.insert("kind".into(), json!("number"));
            for (k, v) in [("min", min), ("max", max), ("step", step), ("default", default)] {
                m.insert(k.into(), json!(v));
            }
            if let Some(p) = pick {
                m.insert("pick".into(), json!(p));
            }
        }
        Kind::Enum { options, default } => {
            m.insert("kind".into(), json!("enum"));
            m.insert("options".into(), json!(options));
            m.insert("default".into(), json!(default));
        }
        Kind::Bool { default } => {
            m.insert("kind".into(), json!("bool"));
            m.insert("default".into(), json!(default));
        }
        Kind::Color { default } => {
            m.insert("kind".into(), json!("color"));
            m.insert("default".into(), json!(default));
        }
        Kind::Text { default, multiline, suggest } => {
            m.insert("kind".into(), json!("text"));
            m.insert("default".into(), json!(default));
            if *multiline {
                m.insert("multiline".into(), json!(true));
            }
            if let Some(s) = suggest {
                m.insert("suggest".into(), json!(s));
            }
        }
        Kind::Source { default, allow_self } => {
            m.insert("kind".into(), json!("source"));
            m.insert("default".into(), json!(default));
            m.insert("allowSelf".into(), json!(allow_self));
        }
    }
    o
}

/// Numbers compared as f64 (the dump writes 1, Rust 1.0).
fn norm(v: &Value) -> Value {
    match v {
        Value::Number(n) => json!(n.as_f64().unwrap()),
        Value::Array(a) => Value::Array(a.iter().map(norm).collect()),
        Value::Object(o) => Value::Object(o.iter().map(|(k, v)| (k.clone(), norm(v))).collect()),
        x => x.clone(),
    }
}

/// Effects changed on purpose since the native app took over (DECISIONS.md): their TypeScript schema no longer
/// applies.
const CHANGED: &[&str] = &engine::effects::CHANGED;

#[test]
fn every_effect_schema_matches_typescript() {
    let m = manifest();
    let ts = m["schema"].as_object().unwrap();
    let ours: Vec<&str> = engine::effects::typescript_effects().iter().map(|e| e.kind).collect();
    let theirs: Vec<&str> = ts.keys().map(String::as_str).collect();
    assert_eq!(ours, theirs, "effect list and order");
    assert_eq!(ours.len(), 40);
    for e in engine::effects::typescript_effects() {
        // Changed on purpose since the native app took over (DECISIONS.md): the blob mode left for the Blob tracker.
        if CHANGED.contains(&e.kind) {
            continue;
        }
        let t = &ts[e.kind];
        assert_eq!(t["label"], json!(e.label), "{} label", e.kind);
        assert_eq!(t["temporal"], json!(e.temporal), "{} temporal", e.kind);
        assert_eq!(t["carries"], json!(e.carries), "{} carries", e.kind);
        assert_eq!(norm(&t["maxHistory"]), norm(&json!(e.max_history)), "{} maxHistory", e.kind);
        let tp = t["params"].as_object().unwrap();
        let keys: Vec<&str> = e.params.iter().map(|d| d.key).collect();
        assert_eq!(keys, tp.keys().map(String::as_str).collect::<Vec<_>>(), "{} param keys", e.kind);
        for d in &e.params {
            assert_eq!(norm(&as_ts(d)), norm(&tp[d.key]), "{}.{}", e.kind, d.key);
        }
    }
}

#[test]
fn base_mix_schema_matches_typescript() {
    let m = manifest();
    let tp = m["baseSchema"].as_object().unwrap();
    let keys: Vec<&str> = base_params().iter().map(|d| d.key).collect();
    assert_eq!(keys, tp.keys().map(String::as_str).collect::<Vec<_>>());
    for d in base_params() {
        assert_eq!(norm(&as_ts(d)), norm(&tp[d.key]), "base.{}", d.key);
    }
}

/// A still without its instance ids (fresh per import).
fn without_ids(s: &Still) -> Value {
    let mut v = serde_json::to_value(s).unwrap();
    for fx in v["clip"]["chain"].as_array_mut().unwrap() {
        fx.as_object_mut().unwrap().shift_remove("id");
    }
    norm(&v)
}

#[test]
fn recipes_match_typescript() {
    let m = manifest();
    let mut n = 0;
    for c in m["cases"].as_array().unwrap() {
        let Some(name) = c["recipe"].as_str() else { continue };
        let theirs: Still = serde_json::from_value(c["still"].clone()).unwrap();
        let mut ours = apply_recipe(&Still::default(), name).unwrap();
        ours.seed = theirs.seed;
        n += 1;
        if ours.clip.chain.iter().any(|f| CHANGED.contains(&f.kind.as_str()) || engine::effects::native_only(&f.kind)) {
            continue;
        }
        assert_eq!(without_ids(&ours), without_ids(&theirs), "{name}");
    }
    assert_eq!(n, engine::still::recipes().len());
}

#[test]
fn loads_a_busy_project_exactly_as_the_typescript_loader() {
    let fx = root().join("../model/tests/fixtures");
    let text = std::fs::read_to_string(fx.join("v6-busy.mosh")).unwrap();
    let p = model::from_file(&text, &|r| r.replace("../art/", "/art/"), &engine::Schemas).unwrap();
    let expected: Value = serde_json::from_str(&std::fs::read_to_string(fx.join("v6-busy.expected.json")).unwrap()).unwrap();
    let (mut got, mut want) = (serde_json::to_value(&p).unwrap(), expected);
    without_changed(&mut got);
    without_changed(&mut want);
    assert_eq!(norm(&got), norm(&want));
}

/// Effects changed on purpose keep their place in a project but not their TypeScript settings.
fn without_changed(v: &mut Value) {
    match v {
        Value::Object(o) => {
            if o.get("type").and_then(Value::as_str).is_some_and(|t| CHANGED.contains(&t) || t == "blobs") {
                o.insert("type".into(), json!("changed"));
                o.remove("params");
            }
            for x in o.values_mut() {
                without_changed(x);
            }
        }
        Value::Array(a) => a.iter_mut().for_each(without_changed),
        _ => {}
    }
}

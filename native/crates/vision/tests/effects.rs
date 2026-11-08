//! The effects that use vision, with the native models installed, against the TypeScript engine rendering the same
//! stills with MediaPipe as its vision host (tests/oracle/fx-*.png, from packages/engine/oracle/vision.oracle.ts):
//! the same notes (faces found, the share kept) and pictures within the parity tolerance. Needs the models.

use serde_json::Value;
use std::path::PathBuf;
use std::sync::Arc;

fn dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/oracle")
}

#[test]
fn effects_match_the_typescript_engine_with_mediapipe() {
    let models = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../apps/desktop/resources/models");
    let models = std::env::var_os("MOSHPIT_MODELS").map(PathBuf::from).unwrap_or(models);
    if !models.join("face_landmarker.task").is_file() {
        eprintln!("vision models missing: skipped");
        return;
    }
    engine::vision::set(Some(Arc::new(vision::Host::new(Arc::new(vision::Models::load(&models).unwrap())))));
    let man: Value = serde_json::from_str(&std::fs::read_to_string(dir().join("manifest.json")).unwrap()).unwrap();
    let portrait = engine::io::decode_png(&std::fs::read(dir().join("portrait.png")).unwrap()).unwrap();
    let mut bad = vec![];
    for c in man["effects"].as_array().unwrap() {
        let id = c["id"].as_str().unwrap();
        let still: engine::Still = serde_json::from_value(c["still"].clone()).unwrap();
        let r = engine::pipeline::render_still(&still, std::slice::from_ref(&portrait), 900.0, 0.0, None);
        let want = engine::io::decode_png(&std::fs::read(dir().join(format!("fx-{id}.png"))).unwrap()).unwrap();
        let d = engine::compare::compare(&r.frame, &want);
        let notes: Vec<&String> = r.notes.values().collect();
        let want_notes: Vec<&str> = c["notes"].as_object().unwrap().values().filter_map(Value::as_str).collect();
        eprintln!("{id}: delta {:.3}, ssim {:.4}; notes {notes:?} vs {want_notes:?}", d.delta, d.ssim);
        if std::env::var_os("VISION_SAVE").is_some() {
            let out = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/vision");
            std::fs::create_dir_all(&out).unwrap();
            engine::io::save_png(out.join(format!("fx-{id}.native.png")).to_str().unwrap(), &r.frame).unwrap();
        }
        if notes.iter().map(|s| s.as_str()).collect::<Vec<_>>() != want_notes || d.delta > 1.5 || d.ssim < 0.97 {
            bad.push(id.to_string());
        }
    }
    assert!(bad.is_empty(), "differ from the TypeScript engine: {bad:?}");
}
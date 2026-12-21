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

    // Masks made by the models (native): a person is found in the portrait, their clothes are a smaller part of them
    // (the segmenter finds no face skin in this drawn portrait),
    // and the Mask effect set to person cuts the picture to them as the AI cut-out does.
    let plane = |v: Value, f: &engine::Frame| {
        let m = engine::mask::of(v.as_object().unwrap()).unwrap();
        let p = m.plane(f, 1.0);
        assert!(m.note.borrow().is_none(), "{:?}", m.note.borrow());
        p
    };
    let share = |p: &[f32]| p.iter().sum::<f32>() / p.len() as f32;
    let person = plane(serde_json::json!({ "maskOn": true, "maskFrom": "person" }), &portrait);
    let face = plane(serde_json::json!({ "maskOn": true, "maskFrom": "clothes" }), &portrait);
    eprintln!("person {:.3} of the picture, clothes {:.3}", share(&person), share(&face));
    assert!(share(&person) > 0.1 && share(&person) < 0.9, "a person, and a background");
    assert!(share(&face) > 0.01 && share(&face) < share(&person));
    assert!(face.iter().zip(&person).all(|(f, p)| f <= p), "the clothes are part of the person");
    let fx = engine::still::make_instance("mask", serde_json::json!({ "maskFrom": "person" }).as_object().unwrap()).unwrap();
    assert_eq!(fx.params["maskFrom"], "person");
    let cut = engine::pipeline::run_chain(portrait.clone(), &[fx], 1.0, 0.0, &[], &mut Default::default(), None);
    let kept = cut.data.chunks_exact(4).filter(|q| q[3] > 127).count() as f32 / person.len() as f32;
    assert!((kept - share(&person)).abs() < 0.01, "the Mask effect keeps the person: {kept}");
    // Objects: the street has things in it; "person" alone is fewer of them (or none), never more.
    let street = engine::io::decode_png(&std::fs::read(dir().join("street.png")).unwrap()).unwrap();
    let all = plane(serde_json::json!({ "maskOn": true, "maskFrom": "objects" }), &street);
    let people = plane(serde_json::json!({ "maskOn": true, "maskFrom": "objects", "maskClass": "person" }), &street);
    eprintln!("objects {:.3} of the street, people {:.3}", share(&all), share(&people));
    assert!(share(&all) > 0.0 && share(&all) < 1.0 && share(&people) <= share(&all));
}
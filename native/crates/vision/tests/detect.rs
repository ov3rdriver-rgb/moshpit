//! The object detector and the pose model against MediaPipe Tasks (tests/oracle/detect.json, from
//! packages/engine/oracle/detect.oracle.ts): every object MediaPipe finds with a confidence of 0.2 or more is found
//! here too, the same class, the boxes overlapping and the confidences close; the drawn figure gets a body with
//! its points where MediaPipe's are. Needs the models (pnpm models, or MOSHPIT_MODELS); skipped without them.

use serde_json::Value;
use std::path::PathBuf;
use vision::Models;

fn dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/oracle")
}

fn models_dir() -> PathBuf {
    std::env::var_os("MOSHPIT_MODELS").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../apps/desktop/resources/models"))
}

fn models() -> Option<Models> {
    let d = std::env::var_os("MOSHPIT_MODELS").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../apps/desktop/resources/models"));
    (d.join("face_landmarker.task").is_file() && d.join("efficientdet_lite0.tflite").is_file()).then(|| Models::load(&d).unwrap())
}

fn iou(a: [f64; 4], b: [f64; 4]) -> f64 {
    let iw = ((a[0] + a[2]).min(b[0] + b[2]) - a[0].max(b[0])).max(0.0);
    let ih = ((a[1] + a[3]).min(b[1] + b[3]) - a[1].max(b[1])).max(0.0);
    let i = iw * ih;
    i / (a[2] * a[3] + b[2] * b[3] - i)
}

#[test]
fn objects_and_poses_match_mediapipe() {
    let Some(m) = models() else {
        eprintln!("object models missing: skipped");
        return;
    };
    let man: Value = serde_json::from_str(&std::fs::read_to_string(dir().join("detect.json")).unwrap()).unwrap();
    for name in ["street", "street-wide", "figure"] {
        let f = engine::io::decode_png(&std::fs::read(dir().join(format!("{name}.png"))).unwrap()).unwrap();
        let t = std::time::Instant::now();
        let got = m.objects(&f).unwrap().unwrap();
        let took = t.elapsed();
        for o in &got {
            eprintln!("{name}: {} {:.3} {:?}", engine::vision::OBJECT_CLASSES[o.class], o.score, o.bbox.map(|v| v.round()));
        }
        eprintln!("{name}: {} objects in {took:?}", got.len());
        for w in man[name]["objects"].as_array().unwrap() {
            let score = w["score"].as_f64().unwrap();
            if score < 0.2 {
                continue;
            }
            let class = engine::vision::OBJECT_CLASSES.iter().position(|c| *c == w["label"].as_str().unwrap()).unwrap();
            let bx: Vec<f64> = w["box"].as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect();
            let bx = [bx[0], bx[1], bx[2], bx[3]];
            let best = got.iter().filter(|o| o.class == class).map(|o| (iou(o.bbox, bx), o.score)).max_by(|a, b| a.0.total_cmp(&b.0));
            let (ov, sc) = best.unwrap_or_else(|| panic!("{name}: {} ({score:.2}) not found", w["label"]));
            assert!(ov > 0.85, "{name}: {} box overlaps {ov:.2}", w["label"]);
            assert!((sc - score).abs() < 0.05, "{name}: {} confidence {sc:.3}, MediaPipe {score:.3}", w["label"]);
        }
        let want_poses = man[name]["poses"].as_array().unwrap();
        let host = vision::Host::new(std::sync::Arc::new(Models::load(&models_dir()).unwrap()));
        let poses = engine::vision::Vision::poses(&host, &f).unwrap().unwrap();
        eprintln!("{name}: {} bodies (MediaPipe {})", poses.len(), want_poses.len());
        assert_eq!(poses.len(), want_poses.len(), "{name}: bodies");
        for (p, w) in poses.iter().zip(want_poses) {
            let size = p.bbox[2].max(p.bbox[3]);
            let near: Vec<f64> = (0..33)
                .filter(|&i| w[i][2].as_f64().unwrap() > 0.5)
                .map(|i| ((p.points[i][0] - w[i][0].as_f64().unwrap()).powi(2) + (p.points[i][1] - w[i][1].as_f64().unwrap()).powi(2)).sqrt() / size)
                .collect();
            let mean = near.iter().sum::<f64>() / near.len().max(1) as f64;
            eprintln!("{name}: pose points {:.1}% of the body off on average", mean * 100.0);
            assert!(mean < 0.05, "{name}: pose points too far from MediaPipe's");
        }
    }
}

/// The Blob tracker with the models installed: each model source finds what MediaPipe does, filtered by
/// confidence and kind, and draws it (VISION_SAVE=1 writes the renders to target/vision).
#[test]
fn blob_tracker_uses_the_models() {
    let Some(_) = models() else {
        eprintln!("object models missing: skipped");
        return;
    };
    engine::vision::set(Some(std::sync::Arc::new(vision::Host::new(std::sync::Arc::new(Models::load(&models_dir()).unwrap())))));
    let cases = [
        ("street", r#"{"from": "objects", "minScore": 0.2, "label": "name + confidence", "palette": "poppy", "radius": 10}"#, "4 objects"),
        ("street", r#"{"from": "objects", "minScore": 0.5}"#, "2 objects"),
        ("street", r#"{"from": "objects", "classes": "clock, traffic light", "minScore": 0.2}"#, "2 objects"),
        ("figure", r#"{"from": "pose", "links": "none", "marker": "dot", "label": "confidence"}"#, "1 person"),
        ("portrait", r#"{"from": "faces", "shape": "corners", "label": "name"}"#, "1 face"),
        // The segmenter loses this drawn portrait's neck: the head and the two shoulders, too far apart to join.
        ("portrait", r#"{"from": "people", "output": "black", "fill": "invert"}"#, "3 people"),
    ];
    for (pic, params, want) in cases {
        let f = engine::io::decode_png(&std::fs::read(dir().join(format!("{pic}.png"))).unwrap()).unwrap();
        let still: engine::Still = serde_json::from_value(serde_json::json!({
            "version": 1, "seed": 3, "longSide": 960, "aspect": "first image", "background": "black",
            "clip": { "base": { "mode": "single", "a": 0 }, "chain": [{ "id": "fx", "type": "blobs", "params": serde_json::from_str::<Value>(params).unwrap(), "on": true }] }
        }))
        .unwrap();
        let r = engine::pipeline::render_still(&still, std::slice::from_ref(&f), 960.0, 0.0, None);
        let note = r.notes.values().next().cloned().unwrap_or_default();
        if std::env::var_os("VISION_SAVE").is_some() {
            let out = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/vision");
            std::fs::create_dir_all(&out).unwrap();
            let name = format!("blobs-{pic}-{}.png", want.replace(' ', "-"));
            engine::io::save_png(out.join(name).to_str().unwrap(), &r.frame).unwrap();
        }
        assert_eq!(note, want, "{pic} {params}");
    }
}
//! The native-only image modes (effects/modes.rs): each one against a stored golden (written on the first run, or
//! with GOLDEN_UPDATE=1, to tests/goldens/modes), the same pixels twice, alpha kept, a half-size render that looks
//! like the full one, and the settings that must loop or do nothing.

use engine::compare::compare;
use engine::frame::Frame;
use engine::io::{load_png, save_png};
use engine::pipeline::render_still;
use engine::still::Still;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../packages/engine/test/goldens")
}

fn sources() -> Vec<Frame> {
    (0..3).map(|i| load_png(root().join(format!("sources/src{i}.png"))).unwrap()).collect()
}

fn render(kind: &str, params: Value, long: f64) -> Frame {
    let still: Still = serde_json::from_value(json!({
        "version": 1, "seed": 4417, "longSide": long, "aspect": "4:5", "background": "black",
        "clip": { "base": { "mode": "single", "a": 1 }, "chain": [{ "id": "fx", "type": kind, "params": params, "on": true }] }
    }))
    .unwrap();
    render_still(&still, &sources(), long, 0.0, None).frame
}

/// Half the size, each pixel the mean of four.
fn half(f: &Frame) -> Frame {
    let (w, h) = (f.width / 2, f.height / 2);
    let mut o = Frame::new(w, h);
    for y in 0..h {
        for x in 0..w {
            for c in 0..4 {
                let s: u32 = [(0, 0), (1, 0), (0, 1), (1, 1)].iter().map(|(dx, dy)| f.data[((2 * y + dy) * f.width + 2 * x + dx) * 4 + c] as u32).sum();
                o.data[(y * w + x) * 4 + c] = ((s + 2) / 4) as u8;
            }
        }
    }
    o
}

const CASES: &[(&str, &str)] = &[
    ("droste", r#"{"zoom": 0.3, "spin": 12}"#),
    ("shatter", r#"{}"#),
    ("halftone", r#"{}"#),
    ("halftone-colour", r#"{"mode": "colour", "cell": 6}"#),
    ("threshold", r#"{"soft": 0.1}"#),
    ("vhs", r#"{}"#),
    ("coral", r#"{}"#),
    ("coral-warp", r#"{"mode": "warp", "pattern": "maze"}"#),
    ("tiles", r#"{"shift": 0.5, "scramble": 0.4, "gap": 4}"#),
    ("twist", r#"{"pinch": 0.4}"#),
    ("flyeye", r#"{}"#),
    ("flyeye-whole", r#"{"mode": "whole", "size": 120}"#),
    ("wrap3d", r#"{"spin": 40}"#),
    ("wrap3d-tunnel", r#"{"shape": "tunnel", "repeat": 3, "travel": 0.2}"#),
    ("wrap3d-cylinder", r#"{"shape": "cylinder", "behind": "clear"}"#),
];

fn kind(id: &str) -> &str {
    id.split('-').next().unwrap()
}

#[test]
fn goldens() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/goldens/modes");
    std::fs::create_dir_all(&dir).unwrap();
    let plain = render("color", json!({}), 384.0);
    let mut bad = vec![];
    for (id, p) in CASES {
        let out = render(kind(id), serde_json::from_str(p).unwrap(), 384.0);
        if std::env::var("MODES_SAVE").is_ok() {
            let d = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/modes");
            std::fs::create_dir_all(&d).unwrap();
            save_png(d.join(format!("{id}.png")), &out).unwrap();
        }
        assert_eq!(out, render(kind(id), serde_json::from_str(p).unwrap(), 384.0), "{id}: the same pixels twice");
        if std::env::var("MODES_SAVE").is_err() {
            assert!(compare(&out, &plain).delta > 2.0, "{id} changes the picture ({:.2})", compare(&out, &plain).delta);
        }
        if !id.ends_with("cylinder") {
            assert!(out.data.chunks_exact(4).all(|q| q[3] == 255), "{id} keeps alpha");
        }
        let file = dir.join(format!("{id}.png"));
        if std::env::var("GOLDEN_UPDATE").is_ok() || !file.exists() {
            save_png(&file, &out).unwrap();
            continue;
        }
        let d = compare(&out, &load_png(&file).unwrap());
        if d.delta > 1.5 || d.ssim < 0.97 {
            bad.push(format!("{id}: delta {:.2} ssim {:.3}", d.delta, d.ssim));
        }
    }
    assert!(bad.is_empty(), "against the goldens: {bad:?}");
}

#[test]
fn half_size_looks_the_same() {
    for (id, p) in CASES {
        if kind(id) == "vhs" {
            continue; // per-row noise and jitter: the same look, not the same pixels
        }
        // Seen from a step back (a light blur): dot screens and cracks land on different pixels at each size.
        let mut full = half(&render(kind(id), serde_json::from_str(p).unwrap(), 512.0));
        let mut small = render(kind(id), serde_json::from_str(p).unwrap(), 256.0);
        engine::effects::look::box_blur(&mut full, 3.0, 2);
        engine::effects::look::box_blur(&mut small, 3.0, 2);
        let d = compare(&full, &small);
        assert!(d.delta < 12.0 && d.ssim > 0.55, "{id}: half size delta {:.2} ssim {:.3}", d.delta, d.ssim);
    }
}

#[test]
fn settings_that_loop_or_do_nothing() {
    let plain = render("color", json!({}), 256.0);
    let same = |a: &Frame, b: &Frame, what: &str| {
        let d = compare(a, b);
        assert!(d.delta < 0.6, "{what}: delta {:.2}", d.delta);
    };
    same(&render("droste", json!({ "zoom": 0 }), 256.0), &render("droste", json!({ "zoom": 1 }), 256.0), "droste zoom loops");
    same(&render("droste", json!({ "zoom": 0, "spin": 30 }), 256.0), &render("droste", json!({ "zoom": 1, "spin": 30 }), 256.0), "droste zoom loops with spin");
    same(&render("wrap3d", json!({ "spin": 0 }), 256.0), &render("wrap3d", json!({ "spin": 360 }), 256.0), "sphere spin loops");
    same(&render("wrap3d", json!({ "shape": "tunnel", "travel": 0 }), 256.0), &render("wrap3d", json!({ "shape": "tunnel", "travel": 1 }), 256.0), "tunnel travel loops");
    same(&render("tiles", json!({ "count": 1, "mirror": false }), 256.0), &plain, "one tile is the picture");
    same(&render("twist", json!({ "angle": 0 }), 256.0), &plain, "no twist");
    same(&render("shatter", json!({ "amount": 0, "spin": 0, "crack": 0 }), 256.0), &plain, "unbroken glass");
    for k in ["halftone", "threshold", "vhs", "coral"] {
        same(&render(k, json!({ "amount": 0 }), 256.0), &plain, &format!("{k} at amount 0"));
    }
    // Threshold with no softness: only its two colours.
    let t = render("threshold", json!({ "soft": 0, "dark": "#102030", "light": "#f0e0d0" }), 256.0);
    assert!(t.data.chunks_exact(4).all(|q| q[..3] == [16, 32, 48] || q[..3] == [240, 224, 208]));
}

#[test]
fn registered_after_typescripts() {
    let all: Vec<&str> = engine::effects::effects().iter().map(|e| e.kind).collect();
    let ts = engine::effects::typescript_effects().len();
    assert_eq!(&all[ts..], engine::effects::modes::KINDS);
    assert!(engine::effects::native_only("vhs") && !engine::effects::native_only("rgb"));
}

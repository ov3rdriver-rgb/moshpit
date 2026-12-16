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
    ("ascii", r#"{}"#),
    ("ascii-soft", r#"{"chars": "soft", "cell": 8}"#),
    ("ascii-kana", r#"{"chars": "kana", "colour": "steps"}"#),
    ("ascii-braille", r##"{"chars": "braille", "bg": "dim picture", "colour": "single", "ink": "#39ff6a"}"##),
    ("ascii-strokes", r#"{"chars": "strokes", "colour": "gradient", "cell": 10}"#),
    ("ascii-techgrid", r#"{"chars": "tech grid", "sizeMap": "detail", "sizeAmt": 0.8}"#),
    ("ascii-halftone", r##"{"chars": "halftone", "mixWith": "pixel", "mix": 0.4, "bg": "colour", "bgColor": "#101018"}"##),
    ("ascii-data", r#"{"chars": "data", "glitch": 0.8, "offset": 0.6, "lines": 0.5, "flicker": 0.3}"#),
    ("ascii-ripple", r#"{"chars": "ripple", "sizeMap": "brightness", "blend": "screen", "bg": "picture"}"#),
    ("ascii-dither", r#"{"chars": "dither", "cell": 6, "colour": "steps"}"#),
    ("ascii-waveform", r#"{"chars": "waveform"}"#),
    ("ascii-quadrants", r#"{"chars": "quadrants", "colour": "single"}"#),
    ("ascii-shapes", r#"{"chars": "shapes", "cell": 16}"#),
    ("ascii-lines", r#"{"chars": "lines & circles", "cell": 14}"#),
    ("ascii-pinstripe", r#"{"chars": "pinstripe", "colour": "gradient"}"#),
    ("ascii-bars", r#"{"chars": "vertical bars", "mixWith": "horizontal bars", "mix": 0.5}"#),
    ("pixelsort", r#"{}"#),
    ("pixelsort-angle", r#"{"mode": "advanced", "angle": 30, "sortBy": "hue"}"#),
    ("pixelsort-stretch", r#"{"mode": "advanced", "stretch": true, "factor": 3, "pop": 0.8, "popWhere": "gradually"}"#),
    ("pixelsort-grid", r#"{"mode": "advanced", "blockW": 40, "blockH": 40, "angle": 0}"#),
    ("pixelsort-pixel", r#"{"mode": "advanced", "res": 8, "resBg": true}"#),
    ("pixelsort-noise", r#"{"mode": "advanced", "noise": 0.6, "mirror": true, "featherEnd": 0.5}"#),
    ("pixelsort-gradient", r#"{"mode": "advanced", "output": "gradient", "angle": -45}"#),
    ("pixelsort-matte", r#"{"mode": "advanced", "output": "matte", "affect": "outside"}"#),
    ("pixelsort-offset", r#"{"mode": "advanced", "offsetRand": 80, "growth": 0.6, "cycle": 0.3}"#),
    ("glitchmap", r#"{}"#),
    ("glitchmap-source", r#"{"map": 2, "level": 0.3, "shift": 0.6, "tear": 0.5, "smear": 0.5}"#),
    ("glitchmap-smooth", r#"{"mode": "smooth", "invert": true, "level": 0.6, "split": 0.8, "quantize": 0.8}"#),
    ("crt", r#"{}"#),
    ("crt-shadow", r#"{"mask": "shadow mask", "maskSize": 3, "maskAmt": 0.8, "curve": 0.7, "bloom": 0.7}"#),
    ("crt-slot", r#"{"mask": "slot mask", "maskSize": 4, "scan": 0.8, "chroma": 0.8, "vignette": 0.8}"#),
    ("crt-broken", r#"{"roll": 0.5, "interference": 0.8, "dropout": 0.8, "flicker": 0.6}"#),
    ("blobs", r#"{}"#),
    ("blobs-tree", r#"{"shape": "ellipse", "fill": "x-ray", "marker": "polygon", "links": "tree", "route": "smooth bend", "label": "coordinates", "grid": "edge"}"#),
    ("blobs-traces", r#"{"from": "every colour", "shape": "corners", "fill": "hatch", "marker": "cross", "stretch": true, "links": "full", "route": "traces", "label": "matrix", "grid": "cartesian", "units": "percent", "palette": "blob colour"}"#),
    ("blobs-glitch", r#"{"from": "dark", "thr": 150, "shape": "circle", "fill": "glitch", "links": "star", "route": "step bend", "label": "hex", "marker": "dot"}"#),
    ("blobs-patch", r#"{"fill": "random patch", "links": "nearest", "route": "spline", "label": "area", "count": 20, "minSize": 2}"#),
    ("blobs-saliency", r#"{"from": "saliency", "thr": 120, "heat": 0.5, "palette": "neon", "radius": 12, "label": "name + confidence"}"#),
    ("blobs-black", r##"{"output": "black", "palette": "poppy", "fill": "solid", "fillOwn": true, "fillColor": "#ff00ff", "radius": 30, "links": "tree"}"##),
    ("blobs-palette", r#"{"from": "every colour", "shape": "square", "radius": 8, "palette": "turbo", "label": "name", "fill": "duotone"}"#),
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
            // MODES_LONG: save the renders at another size (to look at; the goldens stay at 384).
            let out = match std::env::var("MODES_LONG").ok().and_then(|v| v.parse::<f64>().ok()) {
                Some(l) => render(kind(id), serde_json::from_str(p).unwrap(), l),
                None => out.clone(),
            };
            let d = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/modes");
            std::fs::create_dir_all(&d).unwrap();
            save_png(d.join(format!("{id}.png")), &out).unwrap();
        }
        assert_eq!(out, render(kind(id), serde_json::from_str(p).unwrap(), 384.0), "{id}: the same pixels twice");
        if std::env::var("MODES_SAVE").is_err() {
            // Overlays draw thin lines on the picture: a smaller change.
            let least = if kind(id) == "blobs" { 0.1 } else { 2.0 };
            assert!(compare(&out, &plain).delta > least, "{id} changes the picture ({:.2})", compare(&out, &plain).delta);
        }
        if !id.ends_with("cylinder") {
            assert!(out.data.chunks_exact(4).all(|q| q[3] == 255), "{id} keeps alpha");
        }
        let file = dir.join(format!("{id}.png"));
        if std::env::var("GOLDEN_UPDATE").is_ok() || !file.exists() {
            save_png(&file, &out).unwrap();
            continue;
        }
        // Text is drawn with the system's fonts, and the goldens were made on Windows: elsewhere the glyphs
        // differ (the checks above still run).
        if (kind(id) == "ascii" || *id == "blobs-traces") && !cfg!(windows) {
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
        // Blob trackers find blobs on a grid of the picture: a few more or fewer at half size, with their readouts.
        let limit = if matches!(kind(id), "blobs" | "ascii" | "pixelsort" | "crt" | "glitchmap") { 16.0 } else { 12.0 };
        assert!(d.delta < limit && d.ssim > 0.55, "{id}: half size delta {:.2} ssim {:.3}", d.delta, d.ssim);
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
    assert_eq!(&all[ts..], engine::effects::NATIVE);
    assert!(engine::effects::native_only("vhs") && !engine::effects::native_only("rgb"));
}

#[test]
fn blob_tracker_outputs() {
    // On nothing: only the graphics (and the fills inside the boxes) are opaque.
    let clear = render("blobs", json!({ "output": "transparent" }), 256.0);
    let opaque = clear.data.chunks_exact(4).filter(|q| q[3] > 0).count();
    assert!(opaque > 50 && opaque < clear.len() / 2, "transparent: {opaque} opaque pixels");
    // Matte: the picture unchanged inside the boxes, transparent outside, nothing drawn.
    let plain = render("color", json!({}), 256.0);
    let matte = render("blobs", json!({ "output": "matte", "pad": 4 }), 256.0);
    let kept: Vec<usize> = (0..matte.len()).filter(|&i| matte.data[i * 4 + 3] == 255).collect();
    assert!(!kept.is_empty() && kept.len() < matte.len(), "matte keeps the boxes ({} pixels)", kept.len());
    assert!(kept.iter().all(|&i| matte.data[i * 4..i * 4 + 3] == plain.data[i * 4..i * 4 + 3]), "matte draws nothing");
    assert!(matte.data.chunks_exact(4).all(|q| q[3] == 0 || q[3] == 255));
    // Rounded corners keep less of the box.
    let round = render("blobs", json!({ "output": "matte", "pad": 4, "radius": 40 }), 256.0);
    let rk = round.data.chunks_exact(4).filter(|q| q[3] == 255).count();
    assert!(rk < kept.len(), "rounded corners keep {rk} of {}", kept.len());
    // A model source with no models installed (tests never install one) finds nothing and says why.
    let none = render("blobs", json!({ "from": "objects" }), 256.0);
    assert_eq!(compare(&none, &plain).delta, 0.0, "no object model: nothing drawn");
}

#[test]
fn old_blob_overlays_open_as_blob_trackers() {
    let (_, p) = engine::effects::blobs::upgrade("blobs", json!({ "byBlob": true, "count": 3 }).as_object().unwrap()).expect("converted");
    assert_eq!((&p["palette"], &p["count"], p.get("byBlob")), (&json!("blob colour"), &json!(3), None));
    assert!(engine::effects::blobs::upgrade("blobs", json!({ "count": 3 }).as_object().unwrap()).is_none());
    let old = json!({ "mode": "blobs", "from": "dark", "color": "blob colour", "labels": false, "invert": true, "count": 5 });
    let (kind, p) = engine::effects::blobs::upgrade("tracker", old.as_object().unwrap()).expect("converted");
    assert_eq!(kind, "blobs");
    assert_eq!((&p["from"], &p["count"], &p["palette"], &p["label"], &p["fill"]), (&json!("dark"), &json!(5), &json!("blob colour"), &json!("none"), &json!("invert")));
    assert!(engine::effects::blobs::upgrade("tracker", json!({ "mode": "mesh" }).as_object().unwrap()).is_none());
    // Through the project loader, as a file opens.
    let file = json!({ "app": "moshpit", "version": 6, "mainComp": "c", "patterns": {}, "media": [], "comps": [{ "id": "c", "name": "Main", "fps": 24, "frames": 10, "longSide": 512,
        "aspect": "1:1", "background": "black", "seed": 1, "tracks": [{ "id": "t", "name": "T", "clips": [{ "id": "k", "kind": "media", "start": 0, "length": 10, "sources": [],
        "base": {}, "chain": [{ "id": "fx", "type": "tracker", "params": old, "on": true }] }] }] }] });
    let p = model::from_file(&file.to_string(), &|r| r.to_string(), &engine::Schemas).unwrap();
    let fx = &p.comps[0].tracks[0].clips[0].chain[0];
    assert_eq!(fx.kind, "blobs");
    assert_eq!(fx.params["shape"], json!("rectangle"), "filled out with the Blob tracker's defaults");
}

#[test]
fn old_ascii_opens_as_glyphs() {
    let old = json!({ "cell": 10, "chars": "blocks", "colorize": false, "invert": true, "bg": "picture" });
    let (kind, p) = engine::effects::glyphs::upgrade("ascii", old.as_object().unwrap()).expect("converted");
    assert_eq!(kind, "ascii");
    assert_eq!((&p["colour"], &p["chars"], &p["cell"], &p["invert"], &p["bg"]), (&json!("single"), &json!("blocks"), &json!(10), &json!(true), &json!("picture")));
    assert!(!p.contains_key("colorize"));
    assert!(engine::effects::glyphs::upgrade("ascii", json!({ "colour": "steps" }).as_object().unwrap()).is_none(), "new settings are left alone");
}

#[test]
fn old_pixel_sorts_open_as_today() {
    let old = json!({ "dir": "horizontal", "key": "hue", "lo": 51, "hi": 204, "chunk": 120, "rev": true });
    let (kind, p) = engine::effects::sort::upgrade("pixelsort", old.as_object().unwrap()).expect("converted");
    assert_eq!(kind, "pixelsort");
    assert_eq!((&p["angle"], &p["trigger"], &p["sortBy"], &p["blockW"], &p["invert"], &p["mode"]), (&json!(0), &json!("hue"), &json!("hue"), &json!(120.0), &json!(true), &json!("advanced")));
    assert!((p["lo"].as_f64().unwrap() - 0.2).abs() < 1e-9 && (p["hi"].as_f64().unwrap() - 0.8).abs() < 1e-9);
    assert!(engine::effects::sort::upgrade("pixelsort", json!({ "angle": 45 }).as_object().unwrap()).is_none(), "new settings are left alone");
}

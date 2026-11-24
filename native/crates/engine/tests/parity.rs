//! Parity with the TypeScript engine (docs/NATIVE-PLAN.md §6). Two reference sets:
//! - packages/engine/test/goldens: the prototype goldens (15 effects alone and in more modes, 6 base mixes,
//!   6 recipes), which the TypeScript engine matches too;
//! - tests/oracle: renders from the TypeScript engine (pnpm --filter @moshpit/engine oracle) of every other
//!   effect, more modes, seeds and seed modes, temporal effects over a synthetic history, and every recipe.
//! Each must match within mean delta < 1.5 and SSIM > 0.97, unless listed in KNOWN (and in DECISIONS.md).
//! Renders that miss are written to target/parity/ next to their reference.

use engine::basemix::base_params;
use engine::compare::compare;
use engine::io::{load_png, save_png};
use engine::params::{Params, resolve};
use engine::pipeline::{fit_sources, frame_size, render_still};
use engine::util::js_round;
use engine::{Frame, Still, apply_recipe, import_preset_v1};
use serde_json::Value;
use std::path::PathBuf;

const MAX_DELTA: f64 = 1.5;
const MIN_SSIM: f64 = 0.97;

/// Intentional deviations: (case id, max delta, min ssim, why). Each is listed in docs/DECISIONS.md.
/// Cases whose effects were changed on purpose since the native app took over (the Electron app is not kept in
/// step; DECISIONS.md): their TypeScript references no longer apply, so they are skipped.
const CHANGED: &[&str] = &[
    // The Tracking overlay's blob mode became the Blob tracker (effects/blobs.rs).
    "x-tracker-blobs",
    "x-tracker-colour",
    "tracker-trail",
    "tracker-bright-blobs",
    "recipe-blob-tracker",
    "recipe-colour-blob-tracker",
    // ASCII became Glyphs (effects/glyphs.rs): stencils, new styles and controls.
    "fx-ascii",
    "ascii-blocks",
    "ascii-picture",
];

const KNOWN: &[(&str, f64, f64, &str)] = &[
    // ASCII draws 4–5 px glyphs: Chrome's are hinted by DirectWrite (snapped, heavier) and its shade glyphs
    // (░▒▓) rasterise to its own patterns at that size; outlines filled here can't follow. Bounds catch
    // regressions; the look (characters by brightness, coloured from the picture) is the same.
    ("fx-ascii", 2.5, 0.80, "small glyphs (hinting)"),
    ("ascii-blocks", 13.0, 0.60, "small shade glyphs (hinting)"),
    ("ascii-picture", 9.0, 0.90, "small glyphs (hinting)"),
];

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}
fn goldens() -> PathBuf {
    root().join("../../../packages/engine/test/goldens")
}
fn sources() -> Vec<Frame> {
    (0..3).map(|i| load_png(goldens().join(format!("sources/src{i}.png"))).unwrap()).collect()
}

/// Wrap-shift a frame by (dx, dy) pixels.
fn shifted(f: &Frame, dx: i64, dy: i64) -> Frame {
    let (w, h) = (f.width as i64, f.height as i64);
    let s = f.to_u32();
    let mut o = vec![0u32; s.len()];
    for y in 0..h {
        for x in 0..w {
            o[(y * w + x) as usize] = s[((y - dy).rem_euclid(h) * w + (x - dx).rem_euclid(w)) as usize];
        }
    }
    Frame::from_u32(f.width, f.height, &o)
}

struct Row {
    id: String,
    delta: f64,
    ssim: f64,
    ok: bool,
    note: &'static str,
}

fn check(id: &str, out: &Frame, reference: &Frame, rows: &mut Vec<Row>) {
    if CHANGED.contains(&id) {
        return;
    }
    let r = compare(out, reference);
    if std::env::var("PARITY_DIFF").is_ok() && out.width == reference.width && out.height == reference.height {
        // Where the differences are: a histogram of the largest channel delta per pixel, and a few samples.
        let mut hist = [0usize; 9];
        let mut shown = 0;
        for i in 0..out.len() {
            let a = &out.data[i * 4..i * 4 + 4];
            let b = &reference.data[i * 4..i * 4 + 4];
            let d = (0..4).map(|c| (a[c] as i32 - b[c] as i32).abs()).max().unwrap();
            hist[match d { 0 => 0, 1 => 1, 2 => 2, 3..=4 => 3, 5..=8 => 4, 9..=16 => 5, 17..=32 => 6, 33..=64 => 7, _ => 8 }] += 1;
            if d > 2 && shown < 12 {
                shown += 1;
                println!("  {id} ({}, {}): rust {:?} ref {:?}", i % out.width, i / out.width, a, b);
            }
        }
        println!("  {id} max delta histogram [0,1,2,3-4,5-8,9-16,17-32,33-64,65+]: {hist:?}");
    }
    let known = KNOWN.iter().find(|k| k.0 == id);
    let (md, ms) = known.map(|k| (k.1, k.2)).unwrap_or((MAX_DELTA, MIN_SSIM));
    let ok = r.delta < md && r.ssim > ms;
    if !ok || std::env::var("PARITY_SAVE").is_ok() {
        let dir = root().join("../../target/parity");
        std::fs::create_dir_all(&dir).unwrap();
        save_png(dir.join(format!("{id}.rust.png")), out).unwrap();
        save_png(dir.join(format!("{id}.ref.png")), reference).unwrap();
    }
    rows.push(Row { id: id.into(), delta: r.delta, ssim: r.ssim, ok, note: known.map(|k| k.3).unwrap_or("") });
}

fn report(name: &str, rows: &[Row]) {
    println!("\n{name}: {} cases", rows.len());
    println!("{:<34} {:>8} {:>8}  ", "case", "delta", "ssim");
    for r in rows {
        println!("{:<34} {:>8.3} {:>8.4}  {}{}", r.id, r.delta, r.ssim, if r.ok { "" } else { "FAIL " }, r.note);
    }
    let bad: Vec<&str> = rows.iter().filter(|r| !r.ok).map(|r| r.id.as_str()).collect();
    assert!(bad.is_empty(), "{} of {} cases miss: {}", bad.len(), rows.len(), bad.join(", "));
}

fn filter() -> Option<String> {
    std::env::var("PARITY_ONLY").ok()
}

#[test]
fn prototype_goldens() {
    let m: Value = serde_json::from_str(&std::fs::read_to_string(goldens().join("manifest.json")).unwrap()).unwrap();
    let (seed, long) = (m["seed"].as_f64().unwrap(), m["longSide"].as_f64().unwrap());
    let srcs = sources();
    let mut rows = Vec::new();
    for c in m["cases"].as_array().unwrap() {
        let id = c["id"].as_str().unwrap();
        if filter().is_some_and(|f| !id.contains(&f)) {
            continue;
        }
        // Uses an effect changed on purpose: its reference no longer applies.
        if engine::effects::uses_changed(&c.to_string()) {
            continue;
        }
        let mut still = import_preset_v1(&c["preset"]).unwrap();
        if let Some(r) = c.get("recipe").and_then(Value::as_str) {
            still = apply_recipe(&still, r).unwrap();
            still.seed = seed;
        }
        let out = render_still(&still, &srcs, long, 0.0, None).frame;
        check(id, &out, &load_png(goldens().join(format!("{id}.png"))).unwrap(), &mut rows);
    }
    report("prototype goldens", &rows);
}

#[test]
fn typescript_oracle() {
    let dir = root().join("tests/oracle");
    let m: Value = serde_json::from_str(&std::fs::read_to_string(dir.join("manifest.json")).unwrap()).unwrap();
    let long = m["longSide"].as_f64().unwrap();
    let srcs = sources();
    let mut rows = Vec::new();
    for c in m["cases"].as_array().unwrap() {
        let id = c["id"].as_str().unwrap();
        if filter().is_some_and(|f| !id.contains(&f)) {
            continue;
        }
        // Uses an effect changed on purpose: its reference no longer applies.
        if engine::effects::uses_changed(&c.to_string()) {
            continue;
        }
        let still: Still = serde_json::from_value(c["still"].clone()).unwrap();
        let frame = c["frame"].as_f64().unwrap_or(0.0);
        let out = match c.get("history").filter(|h| !h.is_null()) {
            Some(h) => {
                let (dx, dy) = (h["dx"].as_i64().unwrap(), h["dy"].as_i64().unwrap());
                let (w, hh) = frame_size(long, &still.aspect, Some((srcs[0].width, srcs[0].height)));
                let base = Params(resolve(base_params(), &still.clip.base));
                let mix = fit_sources(&srcs, w, hh, &base)[js_round(base.num("a")) as usize].frame.clone();
                let hist = move |_i: usize, n: usize| if n as f64 <= frame { Some(shifted(&mix, dx * n as i64, dy * n as i64)) } else { None };
                render_still(&still, &srcs, long, frame, Some(&hist)).frame
            }
            None => render_still(&still, &srcs, long, frame, None).frame,
        };
        check(id, &out, &load_png(dir.join(format!("{id}.png"))).unwrap(), &mut rows);
    }
    report("TypeScript oracle", &rows);
}

/// Debug aid: which fitted source each pixel of a row came from, in the Rust render and the reference.
#[test]
#[ignore]
fn debug_sources_row() {
    let id = std::env::var("CASE").unwrap();
    let row: usize = std::env::var("ROW").map(|r| r.parse().unwrap()).unwrap_or(0);
    let dir = root().join("tests/oracle");
    let m: Value = serde_json::from_str(&std::fs::read_to_string(dir.join("manifest.json")).unwrap()).unwrap();
    let c = m["cases"].as_array().unwrap().iter().find(|c| c["id"] == id.as_str()).unwrap();
    let still: Still = serde_json::from_value(c["still"].clone()).unwrap();
    let srcs = sources();
    let long = m["longSide"].as_f64().unwrap();
    let out = render_still(&still, &srcs, long, 0.0, None).frame;
    let reference = load_png(dir.join(format!("{id}.png"))).unwrap();
    let (w, h) = (out.width, out.height);
    let base = Params(resolve(base_params(), &still.clip.base));
    let fitted = fit_sources(&srcs, w, h, &base);
    let which = |f: &Frame, x: usize| -> char {
        let i = (row * w + x) * 4;
        let mut best = ('?', i32::MAX);
        for (k, s) in fitted.iter().enumerate() {
            let d: i32 = (0..3).map(|c| (s.frame.data[i + c] as i32 - f.data[i + c] as i32).abs()).sum();
            if d < best.1 {
                best = ((b'0' + k as u8) as char, d);
            }
        }
        if best.1 > 6 { '.' } else { best.0 }
    };
    let rs: String = (0..w).map(|x| which(&out, x)).collect();
    let rf: String = (0..w).map(|x| which(&reference, x)).collect();
    println!("rust {rs}\nref  {rf}");
    let _ = h;
}
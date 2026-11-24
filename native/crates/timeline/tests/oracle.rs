//! Whole comps over time against the TypeScript timeline (packages/engine/oracle/timeline.oracle.ts): tracks and
//! clip timing, transitions, returns and freezes, graphs, automation, triggers, generators, and temporal effects
//! played in order (one stage cache across the run) and cold. Video is a synthetic pattern both sides draw the
//! same way; audio features are synthetic analysis data.
//!
//! PARITY_ONLY=<case id> filters; PARITY_SAVE=1 writes renders next to the references in target/timeline-parity.

use engine::compare::compare;
use engine::io::load_png;
use engine::Frame;
use modulate::{FeatureData, FileSampler, Media, Timeline};
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use timeline::{Provider, Session};

fn dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/oracle")
}

/// timeline.oracle.ts `synthVideo`.
fn synth_video(salt: i64, index: i64, w: usize, h: usize) -> Frame {
    let mut d = vec![0u8; w * h * 4];
    let (wi, hi) = (w as i64, h as i64);
    let (cx, cy) = ((index * 7 + salt * 50) % wi, (index * 5 + salt * 30) % hi);
    let rr = (hi / 5) * (hi / 5);
    for y in 0..hi {
        for x in 0..wi {
            let (u, v) = ((x * 256) / wi, (y * 256) / hi);
            let j = ((y * wi + x) * 4) as usize;
            let mut r = (u + index * 6 + salt * 40) & 255;
            let mut b = ((u ^ v) + index * 9 + salt * 77) & 255;
            let g = (v * 2 + ((u >> 4) & 1) * 60 + index * 3) & 255;
            if (x - cx) * (x - cx) + (y - cy) * (y - cy) < rr {
                r = 255 - r;
                b = 40;
            }
            d[j..j + 4].copy_from_slice(&[r as u8, g as u8, b as u8, 255]);
        }
    }
    Frame::from_data(w, h, d)
}

/// timeline.oracle.ts `synthAnalysis`.
fn synth_analysis() -> FeatureData {
    let n = 1000usize;
    let a = |f: &dyn Fn(usize) -> usize| (0..n).map(|i| (f(i) % 256) as f64).collect::<Vec<f64>>();
    FeatureData {
        rate: 100.0,
        rms: a(&|i| i * 37 + (i >> 3) * 11),
        bands: (0..8).map(|b| a(&|i| i * (b + 3) * 7 + b * 50)).collect(),
        flux: a(&|i| i * 13),
        onsets: vec![0.25, 0.61, 1.0, 1.37, 1.92, 2.5, 3.1, 3.6, 4.4],
        ..Default::default()
    }
}

struct Synth {
    images: HashMap<String, Frame>,
}

impl Provider for Synth {
    fn image(&self, m: &Media) -> Option<Frame> {
        self.images.get(&m.id).cloned()
    }
    fn video(&self, m: &Media, index: i64, _fps: f64, w: usize, h: usize) -> Option<Frame> {
        let salt = match m.id.as_str() {
            "vidA" => 0,
            "vidB" => 1,
            "frz" => 2,
            _ => return None,
        };
        Some(synth_video(salt, index, w, h))
    }
}

fn load(case: &str) -> Timeline {
    let path = dir().join(format!("{case}.mosh"));
    let json: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    let base = path.parent().unwrap().to_path_buf();
    let abs = |r: &str| {
        let p = Path::new(r);
        if p.is_absolute() || r.starts_with('/') { r.to_string() } else { base.join(p).to_string_lossy().into_owned() }
    };
    let project = model::from_value(&json, &abs, &engine::Schemas).unwrap();
    Timeline::of(&project).unwrap()
}

#[test]
fn typescript_timeline() {
    let manifest: Value = serde_json::from_str(&std::fs::read_to_string(dir().join("manifest.json")).unwrap()).unwrap();
    let only = std::env::var("PARITY_ONLY").ok();
    let save = std::env::var("PARITY_SAVE").is_ok();
    let out_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/timeline-parity");
    if save {
        std::fs::create_dir_all(&out_dir).unwrap();
    }
    let mut failures = Vec::new();
    let mut rows = Vec::new();
    for case in manifest["cases"].as_array().unwrap() {
        let id = case["id"].as_str().unwrap();
        if only.as_deref().is_some_and(|o| o != id) {
            continue;
        }
        let tl = load(id);
        let changed = engine::effects::uses_changed(&std::fs::read_to_string(dir().join(format!("{id}.mosh"))).unwrap());
        let images = tl
            .media
            .iter()
            .filter(|m| m.video.is_none() && m.generator.is_none() && m.path.as_deref().is_some_and(|p| p.ends_with(".png")))
            .map(|m| (m.id.clone(), load_png(m.path.as_ref().unwrap()).unwrap()))
            .collect();
        let provider = Synth { images };
        let hashes: Vec<(String, String)> = tl.media.iter().map(|m| (m.id.clone(), m.hash.clone())).collect();
        let sampler = FileSampler::new(&tl.comps, &hashes, HashMap::from([("songhash".to_string(), synth_analysis())]));
        let frames = case["frames"].as_array().unwrap();
        // In order: one session with a cache, every frame from 0 rendered.
        let ordered: Vec<f64> = frames.iter().filter(|f| f["mode"] == "order").map(|f| f["frame"].as_f64().unwrap()).collect();
        let mut rendered: HashMap<String, Frame> = HashMap::new();
        if let Some(last) = ordered.iter().cloned().fold(None, |m: Option<f64>, f| Some(m.map_or(f, |m| m.max(f)))) {
            let s = Session::new(&tl, &provider).with_sampler(&sampler).with_cache(1 << 30);
            let mut f = 0.0;
            while f <= last {
                let img = s.render("main", f, None).unwrap();
                if ordered.contains(&f) {
                    rendered.insert(format!("{id}-order-{f}"), img);
                }
                f += 1.0;
            }
        }
        for fr in frames {
            let f = fr["frame"].as_f64().unwrap();
            let file = fr["file"].as_str().unwrap();
            let name = file.trim_end_matches(".png").to_string();
            let img = match rendered.remove(&name) {
                Some(i) => i,
                None => Session::new(&tl, &provider).with_sampler(&sampler).render("main", f, None).unwrap(),
            };
            // A case using an effect changed on purpose is held to the native engine's own golden (written on the
            // first run, or with GOLDEN_UPDATE=1), so it still catches changes nobody meant.
            let want = if changed {
                let native = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/oracle-native");
                std::fs::create_dir_all(&native).unwrap();
                if std::env::var("GOLDEN_UPDATE").is_ok() || !native.join(file).exists() {
                    engine::io::save_png(native.join(file), &img).unwrap();
                }
                load_png(native.join(file)).unwrap()
            } else {
                load_png(dir().join(file)).unwrap()
            };
            if save {
                engine::io::save_png(out_dir.join(file), &img).unwrap();
                std::fs::copy(dir().join(file), out_dir.join(format!("{name}.ref.png"))).unwrap();
            }
            let r = compare(&img, &want);
            let ok = r.delta < 1.5 && r.ssim > 0.97;
            rows.push(format!("{name:28} delta {:7.3} ssim {:.4}{}", r.delta, r.ssim, if ok { "" } else { "  FAIL" }));
            if !ok {
                failures.push(name);
            }
        }
    }
    println!("{}", rows.join("\n"));
    assert!(failures.is_empty(), "{} of {} frames off: {failures:?}", failures.len(), rows.len());
}

/// The in-order references of the temporal case really differ from the cold ones (carrying effects continue from
/// their cached output instead of replaying their window), so matching both proves the cache path works.
#[test]
fn in_order_differs_from_cold() {
    for (case, f) in [("carry-feedback", 8), ("carry-feedback", 12), ("carry-bleed", 10)] {
        let a = load_png(dir().join(format!("{case}-order-{f}.png"))).unwrap();
        let b = load_png(dir().join(format!("{case}-cold-{f}.png"))).unwrap();
        let r = compare(&a, &b);
        println!("{case} {f}: order vs cold delta {:.2} ssim {:.3}", r.delta, r.ssim);
        assert!(r.delta > 5.0, "{case} {f}: in order and cold are too close ({})", r.delta);
    }
}

/// Whole comps rendered with the GPU (kernels, track blends, dissolves and wipes) against the CPU. Comps with
/// Noise are left out: its GPU grain differs by design.
#[test]
fn gpu_matches_cpu_on_whole_comps() {
    let Some(g) = gpu::WgpuGpu::new() else {
        println!("no GPU adapter: skipped");
        return;
    };
    println!("GPU: {}", g.adapter);
    let mut rows = vec![];
    let mut fails = vec![];
    for (case, frames) in [("transitions", vec![2.0, 10.0, 18.0, 27.0, 41.0]), ("returns", vec![0.0, 10.0, 24.0]), ("graphs", vec![6.0, 13.0]), ("temporal", vec![5.0, 9.0]), ("carry-feedback", vec![8.0])] {
        let tl = load(case);
        let images = tl
            .media
            .iter()
            .filter(|m| m.video.is_none() && m.generator.is_none() && m.path.as_deref().is_some_and(|p| p.ends_with(".png")))
            .map(|m| (m.id.clone(), load_png(m.path.as_ref().unwrap()).unwrap()))
            .collect();
        let provider = Synth { images };
        for f in frames {
            let cpu = Session::new(&tl, &provider).render("main", f, None).unwrap();
            let on = Session::new(&tl, &provider).with_gpu(Some(&g)).render("main", f, None).unwrap();
            let r = compare(&on, &cpu);
            let ok = r.delta < 1.5 && r.ssim > 0.97;
            rows.push(format!("{case:16} {f:3} delta {:.3} ssim {:.4}{}", r.delta, r.ssim, if ok { "" } else { "  FAIL" }));
            if !ok {
                fails.push(format!("{case} {f}"));
            }
        }
    }
    println!("{}", rows.join("\n"));
    assert!(fails.is_empty(), "off: {fails:?}");
}

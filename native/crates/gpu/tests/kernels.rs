//! The GPU kernels against the CPU reference (the engine's effects, the canvas blends, the transition maths).
//! Thresholds follow what TypeScript's WebGL kernels promise: exact or within rounding, except Noise (its grain is
//! hashed per pixel: same strength and seed behaviour, different grains), Crush above 16 px (sampled averages),
//! Kaleido and Transform (float trigonometry and the GPU's bilinear filter).

use engine::compare::compare;
use engine::gpu::Gpu;
use engine::io::load_png;
use engine::pipeline::render_still_with;
use engine::still::{Still, make_instance};
use engine::Frame;
use gpu::WgpuGpu;
use serde_json::{Value, json};
use std::path::PathBuf;

fn sources() -> Vec<Frame> {
    let g = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../packages/engine/test/goldens/sources");
    (0..3).map(|i| load_png(g.join(format!("src{i}.png"))).unwrap()).collect()
}

fn still(chain: &[(&str, Value)]) -> Still {
    let mut s = Still::default();
    s.clip.base.insert("mode".into(), json!("single"));
    s.clip.chain = chain.iter().map(|(k, p)| make_instance(k, p.as_object().unwrap()).unwrap()).collect();
    for (i, fx) in s.clip.chain.iter_mut().enumerate() {
        fx.seed_key = Some(format!("{i}:{}", fx.kind));
    }
    s
}

fn gpu() -> Option<WgpuGpu> {
    let g = WgpuGpu::new();
    match &g {
        Some(g) => println!("GPU: {}", g.adapter),
        None => println!("no GPU adapter: skipped"),
    }
    g
}

#[test]
fn effects_match_the_cpu() {
    let Some(g) = gpu() else { return };
    let srcs = sources();
    // (name, chain, max delta, min ssim)
    let cases: Vec<(&str, Vec<(&str, Value)>, f64, f64)> = vec![
        ("rgb", vec![("rgb", json!({}))], 0.01, 0.999),
        ("rgb-far", vec![("rgb", json!({ "rx": 30, "ry": -12, "bx": -20, "by": 8 }))], 0.01, 0.999),
        ("slices-shift", vec![("slices", json!({ "prob": 0.6 }))], 0.01, 0.999),
        ("slices-split", vec![("slices", json!({ "mode": "rgb split", "prob": 0.6 }))], 0.01, 0.999),
        ("slices-smear", vec![("slices", json!({ "mode": "smear", "prob": 0.6 }))], 0.01, 0.999),
        ("mirror-lr", vec![("mirror", json!({ "mode": "left → right" }))], 0.01, 0.999),
        ("mirror-rl", vec![("mirror", json!({ "mode": "right → left" }))], 0.01, 0.999),
        ("mirror-tb", vec![("mirror", json!({ "mode": "top → bottom" }))], 0.01, 0.999),
        ("mirror-bt", vec![("mirror", json!({ "mode": "bottom → top" }))], 0.01, 0.999),
        ("mirror-quad", vec![("mirror", json!({ "mode": "quad" }))], 0.01, 0.999),
        ("mirror-kaleido", vec![("mirror", json!({ "mode": "kaleido", "seg": 7, "rot": 20, "zoom": 1.3 }))], 1.5, 0.97),
        ("crush-8", vec![("crush", json!({ "block": 8 }))], 0.5, 0.995),
        ("crush-40", vec![("crush", json!({ "block": 40 }))], 0.5, 0.995),
        ("crush-60-sampled", vec![("crush", json!({ "block": 60 }))], 3.0, 0.97),
        ("crush-levels", vec![("crush", json!({ "levels": 5 }))], 0.5, 0.995),
        ("crush-mono", vec![("crush", json!({ "mono": true, "levels": 8 }))], 0.5, 0.995),
        ("wave", vec![("wave", json!({}))], 0.05, 0.999),
        ("wave-vertical", vec![("wave", json!({ "dir": "vertical", "amount": 40, "size": 90, "phase": 0.3 }))], 0.05, 0.999),
        ("transform", vec![("transform", json!({ "x": 0.2, "y": -0.1, "zoom": 1.3, "rot": 20 }))], 1.5, 0.97),
        ("transform-clear", vec![("transform", json!({ "x": -0.1, "zoom": 0.6, "rot": -15, "edge": "clear" }))], 1.5, 0.97),
        ("datamosh", vec![("datamosh", json!({}))], 0.01, 0.999),
        ("datamosh-motion", vec![("datamosh", json!({ "motion": 1, "frames": 9 }))], 0.01, 0.999),
        // Runs: GPU steps back to back, a CPU step between, and Datamosh reading the pixels mid-run.
        ("run-gpu", vec![("rgb", json!({ "rx": 14 })), ("slices", json!({})), ("mirror", json!({ "mode": "quad" })), ("wave", json!({}))], 0.05, 0.999),
        ("run-mixed", vec![("rgb", json!({})), ("pixelsort", json!({})), ("crush", json!({ "block": 6 })), ("datamosh", json!({}))], 0.5, 0.995),
    ];
    let mut rows = vec![];
    let mut fails = vec![];
    for (name, chain, max_d, min_s) in &cases {
        let s = still(chain);
        let cpu = render_still_with(&s, &srcs, 384.0, 0.0, None, None, None, None).frame;
        let gpu = render_still_with(&s, &srcs, 384.0, 0.0, None, None, None, Some(&g as &dyn Gpu)).frame;
        let r = compare(&gpu, &cpu);
        let ok = r.delta <= *max_d && r.ssim >= *min_s;
        rows.push(format!("{name:20} delta {:7.4} ssim {:.4}{}", r.delta, r.ssim, if ok { "" } else { "  FAIL" }));
        if !ok {
            fails.push(*name);
        }
    }
    // Noise: different grains by design; the same strength, scanlines and no shift.
    for (name, p) in [("noise", json!({})), ("noise-colour", json!({ "mono": false, "grain": 0.4 }))] {
        let s = still(&[("noise", p)]);
        let base = render_still_with(&still(&[]), &srcs, 384.0, 0.0, None, None, None, None).frame;
        let cpu = render_still_with(&s, &srcs, 384.0, 0.0, None, None, None, None).frame;
        let gpu = render_still_with(&s, &srcs, 384.0, 0.0, None, None, None, Some(&g as &dyn Gpu)).frame;
        let stats = |f: &Frame| {
            let d: Vec<f64> = f.data.iter().zip(&base.data).enumerate().filter(|(i, _)| i % 4 != 3).map(|(_, (a, b))| *a as f64 - *b as f64).collect();
            let m = d.iter().sum::<f64>() / d.len() as f64;
            (m, (d.iter().map(|v| (v - m) * (v - m)).sum::<f64>() / d.len() as f64).sqrt())
        };
        let ((mc, sc), (mg, sg)) = (stats(&cpu), stats(&gpu));
        let ok = (mc - mg).abs() < 0.5 && (sc - sg).abs() / sc < 0.1;
        rows.push(format!("{name:20} shift cpu {mc:+.2} gpu {mg:+.2}, spread cpu {sc:.2} gpu {sg:.2}{}", if ok { "" } else { "  FAIL" }));
        if !ok {
            fails.push(name);
        }
    }
    println!("{}", rows.join("\n"));
    assert!(fails.is_empty(), "off: {fails:?}");
}

/// A frame with an alpha ramp, so blends see partial alpha.
fn with_alpha(f: &Frame) -> Frame {
    let mut o = f.clone();
    let w = o.width;
    for (i, p) in o.data.chunks_exact_mut(4).enumerate() {
        p[3] = (((i % w) * 255) / w) as u8;
    }
    o
}

#[test]
fn blends_and_transitions_match_the_cpu() {
    let Some(g) = gpu() else { return };
    let srcs = sources();
    let fit = |i: usize| render_still_with(&Still { clip: engine::still::StillClip { base: json!({ "mode": "single", "a": i }).as_object().unwrap().clone(), chain: vec![] }, ..Still::default() }, &srcs, 320.0, 0.0, None, None, None, None).frame;
    let (a, b) = (fit(0), with_alpha(&fit(1)));
    let (w, h) = (a.width, a.height);
    let mut rows = vec![];
    let mut fails = vec![];
    for mode in ["normal", "screen", "multiply", "difference", "exclusion", "overlay", "hard-light", "lighter", "hue", "color-dodge"] {
        // The canvas path (the CPU reference) against the kernel.
        let mut c = engine::canvas::Canvas::from_frame(&a);
        let l = engine::canvas::Canvas::from_frame(&b);
        {
            let mut x = c.ctx();
            x.set_alpha(0.7);
            x.set_composite(if mode == "normal" { "source-over" } else { mode });
            x.draw_image(&l.pix, 0.0, 0.0);
        }
        let cpu = c.to_frame();
        let gpu = g.composite(&a, &b, mode, 0.7).unwrap();
        let r = compare(&gpu, &cpu);
        let ok = r.delta < 1.0 && r.ssim > 0.99;
        rows.push(format!("blend {mode:12} delta {:.3} ssim {:.4}{}", r.delta, r.ssim, if ok { "" } else { "  FAIL" }));
        if !ok {
            fails.push(mode.to_string());
        }
    }
    for (kind, dir) in [("dissolve", None), ("wipe", Some("right")), ("wipe", Some("left")), ("wipe", Some("down")), ("wipe", Some("up"))] {
        let tr = modulate::Transition { kind: kind.into(), length: 10.0, dir: dir.map(String::from) };
        let cpu = timeline::transitions::render_transition(&tr, Some(a.clone()), Some(b.clone()), None, None, 3.0, 1, None).unwrap();
        let gpu = timeline::transitions::render_transition(&tr, Some(a.clone()), Some(b.clone()), None, None, 3.0, 1, Some(&g as &dyn Gpu)).unwrap();
        let r = compare(&gpu, &cpu);
        let ok = r.delta < 0.5;
        rows.push(format!("{kind} {:6} delta {:.3}{}", dir.unwrap_or(""), r.delta, if ok { "" } else { "  FAIL" }));
        if !ok {
            fails.push(format!("{kind} {dir:?}"));
        }
    }
    let _ = (w, h);
    println!("{}", rows.join("\n"));
    assert!(fails.is_empty(), "off: {fails:?}");
}

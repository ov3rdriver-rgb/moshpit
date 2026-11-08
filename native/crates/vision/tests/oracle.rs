//! The native models against MediaPipe Tasks itself (tests/oracle, from packages/engine/oracle/vision.oracle.ts):
//! the same faces found, their 478 points close, the detector's boxes overlapping, and the segmentation classes
//! agreeing. Needs the models (pnpm models, or MOSHPIT_MODELS); skipped without them.

use serde_json::Value;
use std::path::PathBuf;
use vision::Models;

fn dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/oracle")
}

fn models() -> Option<Models> {
    let d = std::env::var_os("MOSHPIT_MODELS").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../apps/desktop/resources/models"));
    d.join("face_landmarker.task").is_file().then(|| Models::load(&d).unwrap())
}

fn iou(a: [f64; 4], b: [f64; 4]) -> f64 {
    let iw = ((a[0] + a[2]).min(b[0] + b[2]) - a[0].max(b[0])).max(0.0);
    let ih = ((a[1] + a[3]).min(b[1] + b[3]) - a[1].max(b[1])).max(0.0);
    let i = iw * ih;
    i / (a[2] * a[3] + b[2] * b[3] - i)
}

#[test]
fn matches_mediapipe() {
    let Some(m) = models() else {
        eprintln!("vision models missing: skipped");
        return;
    };
    let man: Value = serde_json::from_str(&std::fs::read_to_string(dir().join("manifest.json")).unwrap()).unwrap();
    let mut report = vec![];
    for name in ["portrait", "portrait-square", "portrait-wide", "noface"] {
        let f = engine::io::decode_png(&std::fs::read(dir().join(format!("{name}.png"))).unwrap()).unwrap();
        let want = &man[name];
        let t = std::time::Instant::now();
        let faces = m.faces(&f).unwrap();
        let tf = t.elapsed();
        let want_faces = want["faces"].as_array().unwrap();
        assert_eq!(faces.len(), want_faces.len(), "{name}: faces");
        for (got, w) in faces.iter().zip(want_faces) {
            let pts: Vec<[f64; 2]> = w["points"].as_array().unwrap().iter().map(|p| [p[0].as_f64().unwrap(), p[1].as_f64().unwrap()]).collect();
            let size = w["box"]["w"].as_f64().unwrap().max(w["box"]["h"].as_f64().unwrap());
            let mean = got.points.iter().zip(&pts).map(|(a, b)| ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)).sqrt()).sum::<f64>() / pts.len() as f64;
            report.push(format!("{name}: points {:.2} px off on average ({:.2}% of the face), {:?}", mean, 100.0 * mean / size, tf));
            assert!(mean / size < 0.03, "{name}: points {mean:.2} px off");
        }
        let boxes = m.face_boxes(&f).unwrap();
        let want_boxes: Vec<[f64; 4]> = want["boxes"].as_array().unwrap().iter().map(|b| [b["x"].as_f64().unwrap(), b["y"].as_f64().unwrap(), b["w"].as_f64().unwrap(), b["h"].as_f64().unwrap()]).collect();
        assert_eq!(boxes.len(), want_boxes.len(), "{name}: boxes");
        for (a, b) in boxes.iter().zip(&want_boxes) {
            report.push(format!("{name}: box IoU {:.3} ({a:?} vs {b:?})", iou(*a, *b)));
            assert!(iou(*a, *b) > 0.85, "{name}: box");
        }
        let t = std::time::Instant::now();
        let seg = m.segment(&f).unwrap();
        let ts = t.elapsed();
        let ref_seg = engine::io::decode_png(&std::fs::read(dir().join(format!("{name}.seg.png"))).unwrap()).unwrap();
        if std::env::var_os("VISION_SAVE").is_some() {
            let out = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/vision");
            std::fs::create_dir_all(&out).unwrap();
            let pal = [[0u8, 0, 0], [140, 70, 20], [240, 180, 140], [255, 220, 0], [40, 90, 220], [200, 0, 200]];
            let paint = |m: &dyn Fn(usize) -> u8| { let mut d = vec![255u8; f.width * f.height * 4]; for i in 0..f.width * f.height { d[i * 4..i * 4 + 3].copy_from_slice(&pal[m(i) as usize % 6]); } engine::Frame::from_data(f.width, f.height, d) };
            engine::io::save_png(out.join(format!("{name}.native.png")).to_str().unwrap(), &paint(&|i| seg[i])).unwrap();
            engine::io::save_png(out.join(format!("{name}.mediapipe.png")).to_str().unwrap(), &paint(&|i| ref_seg.data[i * 4])).unwrap();
        }
        let same = seg.iter().enumerate().filter(|(i, c)| ref_seg.data[i * 4] == **c).count();
        let agree = same as f64 / seg.len() as f64;
        let mut per = String::new();
        for c in 0..6u8 {
            let (mut both, mut either) = (0usize, 0usize);
            for (i, g) in seg.iter().enumerate() {
                let r = ref_seg.data[i * 4];
                if *g == c && r == c {
                    both += 1;
                }
                if *g == c || r == c {
                    either += 1;
                }
            }
            if either > 0 {
                per += &format!(" {}:{:.3}", vision::SEG_CLASSES[c as usize], both as f64 / either as f64);
            }
        }
        report.push(format!("{name}: segmentation agrees on {:.2}% of pixels; IoU{per}; {ts:?}", agree * 100.0));
        assert!(agree > 0.99, "{name}: segmentation agrees on {:.2}%", agree * 100.0);
    }
    eprintln!("segmenter on {}", m.segmenter_device());
    eprintln!("{}", report.join("\n"));
}

/// The GPU segmenter (where there is a GPU) gives the CPU interpreter's classes.
#[test]
fn gpu_segmenter_matches_the_cpu() {
    let Some(gpu) = models() else { return };
    let dir = std::env::var_os("MOSHPIT_MODELS").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../apps/desktop/resources/models"));
    if gpu.segmenter_device() == "CPU" {
        eprintln!("no GPU: skipped");
        return;
    }
    // SAFETY: this test reads the variable only in Models::load, below, on this thread.
    unsafe { std::env::set_var("MOSHPIT_VISION_GPU", "off") };
    let cpu = Models::load(&dir).unwrap();
    unsafe { std::env::remove_var("MOSHPIT_VISION_GPU") };
    assert_eq!(cpu.segmenter_device(), "CPU");
    let f = engine::io::decode_png(&std::fs::read(dir_oracle().join("portrait.png")).unwrap()).unwrap();
    let (a, b) = (gpu.segment(&f).unwrap(), cpu.segment(&f).unwrap());
    let same = a.iter().zip(&b).filter(|(x, y)| x == y).count() as f64 / a.len() as f64;
    eprintln!("GPU ({}) and CPU classes agree on {:.4}% of pixels", gpu.segmenter_device(), same * 100.0);
    assert!(same > 0.9999);
}

fn dir_oracle() -> PathBuf {
    dir()
}
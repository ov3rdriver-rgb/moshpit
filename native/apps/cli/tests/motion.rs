//! The EffectCraft spike: a motion-graphics composition (EffectCraft's text animators, shape layers, a repeater and
//! an AE expression) saved as an .ecproj, imported as the app imports media, placed on a track and glitched by
//! Moshpit's own effects, then rendered through the timeline. Writes PNGs to target/motion-spike and prints timings.
#![cfg(feature = "motion")]

use engine::Frame;
use serde_json::{Value, json};
use session::files::{Files, probe};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;
use modulate::Timeline;
use timeline::Session;

fn out_dir() -> PathBuf {
    let d = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/motion-spike");
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn run(p: &Value, name: &str, args: Value) -> (Value, Option<Value>) {
    commands::run_command(p, name, &args).unwrap_or_else(|e| panic!("{name}: {e:?}"))
}

/// Pixels that are clearly lit (the title, the frame and the stars on the dark solid).
fn lit(f: &Frame) -> usize {
    f.data.chunks_exact(4).filter(|p| p[0] as u32 + p[1] as u32 + p[2] as u32 > 300).count()
}

fn mean_diff(a: &Frame, b: &Frame) -> f64 {
    assert_eq!((a.width, a.height), (b.width, b.height));
    a.data.iter().zip(&b.data).map(|(x, y)| (*x as f64 - *y as f64).abs()).sum::<f64>() / a.data.len() as f64
}

#[test]
fn an_effectcraft_comp_plays_as_a_clip_under_a_glitch() {
    let dir = out_dir();
    let ec = dir.join("titles.ecproj");
    let ec = ec.to_str().unwrap();
    motion::demo::write(ec).unwrap();

    // EffectCraft alone: the first frame (opens the project) and the steady per-frame cost at 1280x720.
    let t = Instant::now();
    let first = motion::frame(ec, 0.0, 1280, 720).unwrap();
    let cold = t.elapsed().as_secs_f64() * 1000.0;
    let t = Instant::now();
    for i in 0..30 {
        motion::frame(ec, i as f64 / 30.0, 1280, 720).unwrap();
    }
    let warm = t.elapsed().as_secs_f64() * 1000.0 / 30.0;
    let t = Instant::now();
    for i in 0..30 {
        motion::frame(ec, i as f64 / 30.0, 1920, 1080).unwrap();
    }
    let hd = t.elapsed().as_secs_f64() * 1000.0 / 30.0;
    let end = motion::frame(ec, 3.0, 1280, 720).unwrap();
    engine::io::save_png(dir.join("motion.png").to_str().unwrap(), &end).unwrap();
    // The title types on: more is lit at 3 s than at 0 s, and the expression turns the stars.
    assert!(lit(&end) > lit(&first) + 5000, "lit at 0 s {} at 3 s {}", lit(&first), lit(&end));
    let spun = motion::frame(ec, 3.0 + 1.0 / 30.0, 1280, 720).unwrap();
    assert!(mean_diff(&end, &spun) > 0.05, "the stars turn frame to frame");

    // Imported as the app imports a file: a silent 1280x720 video, 30 fps, 120 frames.
    let lib = Arc::new(media::Library::new());
    let item = probe(&lib, ec).unwrap();
    assert_eq!((item["width"].as_u64(), item["height"].as_u64()), (Some(1280), Some(720)));
    assert_eq!(item["video"]["frames"].as_i64(), Some(120));
    assert_eq!(item["video"]["hasAudio"].as_bool(), Some(false));

    // A project with the comp as a media clip on a track.
    let mut p = commands::new_project(vec![]);
    p["comps"][0]["tracks"][0]["clips"] = json!([]);
    let track = p["comps"][0]["tracks"][0]["id"].as_str().unwrap().to_string();
    let (q, _) = run(&p, "media.add", json!({ "item": item }));
    let (q, clip) = run(&q, "clip.addMedia", json!({ "track": track, "start": 0, "source": { "media": item["id"] } }));
    let clip = clip.unwrap();
    let comp = q["comps"][0]["id"].as_str().unwrap().to_string();
    assert_eq!(q["comps"][0]["frames"].as_f64(), Some(120.0), "the comp takes the clip's length");

    let render = |p: &Value, frame: f64| -> (Frame, f64, Vec<String>) {
        let mut p = p.clone();
        (p["app"], p["version"]) = (json!("moshpit"), json!(model::format::PROJECT_VERSION));
        let project = model::from_value(&p, &|s: &str| s.to_string(), &engine::Schemas).unwrap();
        let tl = Timeline::of(&project).unwrap();
        let files = Files::new(lib.clone());
        let t = Instant::now();
        let f = Session::new(&tl, &files).render(&comp, frame, Some(1280.0)).unwrap();
        let ms = t.elapsed().as_secs_f64() * 1000.0;
        (f, ms, files.errors.into_inner())
    };

    // Unglitched, the clip is the comp's picture.
    let (plain, _, errors) = render(&q, 90.0);
    assert!(errors.is_empty(), "{errors:?}");
    engine::io::save_png(dir.join("clip.png").to_str().unwrap(), &plain).unwrap();
    let d = mean_diff(&plain, &end);
    assert!(d < 1.0, "the clip shows the comp (mean difference {d})");

    // Glitched: pixel sort, JPEG corruption and an RGB split over the motion graphics.
    let mut g = q.clone();
    for (kind, params) in [("pixelsort", json!({ "lo": 150, "hi": 255 })), ("jpeg", json!({ "quality": 0.35, "hits": 10 })), ("rgb", json!({ "rx": 18, "bx": -12 }))] {
        g = run(&g, "effect.add", json!({ "target": clip, "type": kind, "params": params })).0;
    }
    let (glitched, ms, errors) = render(&g, 90.0);
    assert!(errors.is_empty(), "{errors:?}");
    engine::io::save_png(dir.join("glitched.png").to_str().unwrap(), &glitched).unwrap();
    let d = mean_diff(&glitched, &plain);
    assert!(d > 5.0, "the glitch changes the picture (mean difference {d})");
    // Kept as a project for `cli render target/motion-spike/glitched.mosh -o glitched.mp4`.
    (g["app"], g["version"]) = (json!("moshpit"), json!(model::format::PROJECT_VERSION));
    std::fs::write(dir.join("glitched.mosh"), serde_json::to_string_pretty(&g).unwrap()).unwrap();

    println!("EffectCraft comp at 1280x720: first frame {cold:.1} ms, then {warm:.1} ms a frame ({hd:.1} ms at 1920x1080); glitched clip through the timeline {ms:.1} ms");
}

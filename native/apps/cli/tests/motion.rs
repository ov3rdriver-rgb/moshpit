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

/// A pixel of a frame.
fn px(f: &Frame, x: usize, y: usize) -> [u8; 4] {
    let i = (y * f.width + x) * 4;
    [f.data[i], f.data[i + 1], f.data[i + 2], f.data[i + 3]]
}

fn near(a: [u8; 4], b: [u8; 3], tol: i32) -> bool {
    (0..3).all(|k| (a[k] as i32 - b[k] as i32).abs() <= tol)
}

/// The colour of frame `i` of the test video.
fn shade(i: usize) -> [u8; 3] {
    [(i * 4) as u8, (255 - i * 4) as u8, 128]
}

#[test]
fn footage_inside_an_effectcraft_comp_draws_through_our_decoders() {
    let dir = out_dir().join("footage");
    std::fs::create_dir_all(&dir).unwrap();
    // A 2 s, 30 fps video whose every frame is one flat colour, and a red still beside the project.
    let video = dir.join("clip.mp4");
    let video = video.to_str().unwrap();
    let mut ex = media::export::Exporter::create_full(media::export::Format::H264, video, 320, 240, 30.0, None, media::export::Effort::Fast, media::export::Encoder::Software).unwrap();
    for i in 0..60 {
        let c = shade(i);
        let data = (0..320 * 240).flat_map(|_| [c[0], c[1], c[2], 255]).collect();
        ex.write(&Frame::from_data(320, 240, data)).unwrap();
    }
    ex.finish().unwrap();
    let still = Frame::from_data(200, 100, (0..200 * 100).flat_map(|_| [230u8, 20, 30, 255]).collect());
    engine::io::save_png(dir.join("still.png").to_str().unwrap(), &still).unwrap();

    // The still by a path relative to the project, the video by its full path.
    let ec = dir.join("footage.ecproj");
    let ec = ec.to_str().unwrap();
    let p = motion::demo::footage_project((video, (320, 240), 30.0, 2.0), ("still.png", (200, 100)));
    std::fs::write(ec, p.to_json()).unwrap();

    let lib = Arc::new(media::Library::new());
    let m = session::files::MotionMedia(&lib);
    for (t, i) in [(0.5, 15), (1.5, 45)] {
        let (f, problems) = motion::frame_with(ec, t, 1280, 720, &m).unwrap();
        assert!(problems.is_empty(), "{problems:?}");
        // The video fills the frame (away from the still and the title), showing the frame of that time.
        let v = px(&f, 1000, 300);
        assert!(near(v, shade(i), 6), "video at {t} s: {v:?}, frame {i} is {:?}", shade(i));
        // The still covers the top-left quarter.
        let s = px(&f, 320, 180);
        assert!(near(s, [230, 20, 30], 3), "still: {s:?}");
        engine::io::save_png(dir.join(format!("footage_{i}.png")).to_str().unwrap(), &f).unwrap();
    }
    // Without media (the plain `frame`) footage draws nothing: the video's area is empty.
    let bare = motion::frame(ec, 0.5, 1280, 720).unwrap();
    assert_eq!(px(&bare, 1000, 300)[3], 0);

    // Missing footage is reported, once, and the rest still draws.
    let gone = dir.join("missing.ecproj");
    let gone = gone.to_str().unwrap();
    std::fs::write(gone, motion::demo::footage_project((video, (320, 240), 30.0, 2.0), ("nowhere.png", (200, 100))).to_json()).unwrap();
    let (f, problems) = motion::frame_with(gone, 0.5, 1280, 720, &m).unwrap();
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(problems[0].contains("nowhere.png"), "{problems:?}");
    assert!(near(px(&f, 1000, 300), shade(15), 6));

    // On the timeline, through the session's files, as the app plays it.
    let item = probe(&lib, ec).unwrap();
    let mut p = commands::new_project(vec![]);
    p["comps"][0]["tracks"][0]["clips"] = json!([]);
    let track = p["comps"][0]["tracks"][0]["id"].as_str().unwrap().to_string();
    let (q, _) = run(&p, "media.add", json!({ "item": item }));
    let (mut q, _) = run(&q, "clip.addMedia", json!({ "track": track, "start": 0, "source": { "media": item["id"] } }));
    let comp = q["comps"][0]["id"].as_str().unwrap().to_string();
    (q["app"], q["version"]) = (json!("moshpit"), json!(model::format::PROJECT_VERSION));
    let project = model::from_value(&q, &|s: &str| s.to_string(), &engine::Schemas).unwrap();
    let tl = Timeline::of(&project).unwrap();
    let files = Files::new(lib.clone());
    let f = Session::new(&tl, &files).render(&comp, 45.0, Some(1280.0)).unwrap();
    let errors = files.errors.into_inner();
    assert!(errors.is_empty(), "{errors:?}");
    assert!(near(px(&f, 1000, 300), shade(45), 6), "{:?}", px(&f, 1000, 300));
}

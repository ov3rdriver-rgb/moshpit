//! `cli bench`: the ARCHITECTURE.md performance budgets, measured on media the bench makes itself (a 1080p
//! H.264 clip encoded with our own encoder, the golden source images), so it runs anywhere:
//! - a still edit at 1024 px with the default chain (Classic mosh): under 120 ms per change;
//! - 1080p preview at half resolution with a GPU-only chain: 30 fps or better;
//! - the same with one CPU-heavy effect (pixel sort): 12 fps or better;
//! - a final 1080p30 render of the default chain: no slower than 2× real time (66 ms a frame).

use anyhow::{Result, anyhow};
use engine::Frame;
use engine::pipeline::{ChainCache, StageStore, render_still_with};
use engine::still::{Still, apply_recipe};
use media::export::{Exporter, Format};
use modulate::Timeline;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::time::Instant;
use timeline::{Session, StageCache};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// A moving 1080p test pattern (bands, a disc and noise-free gradients), `n` frames at 30 fps.
fn make_clip(path: &Path, n: usize) -> Result<()> {
    let (w, h) = (1920, 1080);
    let mut ex = Exporter::create(Format::H264, path.to_str().unwrap(), w, h, 30.0, None).map_err(|e| anyhow!(e))?;
    for i in 0..n {
        let mut d = vec![0u8; w * h * 4];
        let (cx, cy) = ((i * 23) % w, (i * 11) % h);
        for y in 0..h {
            for x in 0..w {
                let j = (y * w + x) * 4;
                let (u, v) = (x * 256 / w, y * 256 / h);
                let mut p = [((u + i * 4) & 255) as u8, ((v * 2 + ((u >> 4) & 1) * 60) & 255) as u8, (((u ^ v) + i * 7) & 255) as u8, 255];
                let (dx, dy) = (x as i64 - cx as i64, y as i64 - cy as i64);
                if dx * dx + dy * dy < 200 * 200 {
                    p = [255 - p[0], p[1], 40, 255];
                }
                d[j..j + 4].copy_from_slice(&p);
            }
        }
        ex.write(&Frame::from_data(w, h, d)).map_err(|e| anyhow!(e))?;
    }
    ex.finish().map_err(|e| anyhow!(e))
}

fn write_tone(path: &Path, secs: f64) -> Result<()> {
    let n = (48000.0 * secs) as usize;
    let mut d = Vec::with_capacity(44 + n * 4);
    d.extend_from_slice(b"RIFF");
    d.extend_from_slice(&(36 + n as u32 * 4).to_le_bytes());
    d.extend_from_slice(b"WAVEfmt ");
    for v in [16u32.to_le_bytes().to_vec(), 1u16.to_le_bytes().to_vec(), 2u16.to_le_bytes().to_vec(), 48000u32.to_le_bytes().to_vec(), (48000u32 * 4).to_le_bytes().to_vec(), 4u16.to_le_bytes().to_vec(), 16u16.to_le_bytes().to_vec()] {
        d.extend_from_slice(&v);
    }
    d.extend_from_slice(b"data");
    d.extend_from_slice(&(n as u32 * 4).to_le_bytes());
    for i in 0..n {
        let s = ((i as f64 / 48000.0 * 440.0 * std::f64::consts::TAU).sin() * 0.3 * 32767.0) as i16;
        d.extend_from_slice(&s.to_le_bytes());
        d.extend_from_slice(&s.to_le_bytes());
    }
    std::fs::write(path, d)?;
    Ok(())
}

fn fx(id: &str, kind: &str, params: Value) -> Value {
    json!({ "id": id, "type": kind, "on": true, "params": params, "seedMode": { "kind": "everyFrame" } })
}

fn project(clip: &Path, frames: usize, chain: Vec<Value>, mosh: bool) -> Value {
    let g = root().join("../packages/engine/test/goldens/sources");
    let img = |i: usize, w: u32, h: u32| json!({ "id": format!("img{i}"), "name": format!("src{i}.png"), "hash": format!("h{i}"), "width": w, "height": h, "origin": "file", "path": g.join(format!("src{i}.png")).to_string_lossy() });
    let sources = if mosh { json!([{ "media": "vid" }, { "media": "img0" }, { "media": "img1" }]) } else { json!([{ "media": "vid" }]) };
    json!({
        "app": "moshpit", "version": 6, "mainComp": "main",
        "media": [
            { "id": "vid", "name": "clip.mp4", "hash": "vid", "width": 1920, "height": 1080, "origin": "file", "path": clip.to_string_lossy(),
              "video": { "fps": 30, "duration": frames as f64 / 30.0, "frames": frames, "hasAudio": false } },
            img(0, 900, 1125), img(1, 1200, 900)
        ],
        "comps": [{ "id": "main", "name": "Main", "fps": 30, "frames": frames, "longSide": 1920, "aspect": "16:9", "background": "black", "seed": 4417,
            "tracks": [{ "id": "t", "name": "T", "blend": "normal", "opacity": 1, "mute": false, "solo": false,
                "clips": [{ "id": "k", "kind": if mosh { "mosh" } else { "media" }, "start": 0, "length": frames, "sources": sources,
                    "base": { "mode": "strips", "count": 6 }, "chain": chain }] }],
            "finalChain": [], "audio": [], "automation": [] }],
        "tempo": { "bpm": 120, "offset": 0, "beatsPerBar": 4 }, "markers": [], "patterns": {}
    })
}

fn timeline_of(v: &Value) -> Result<Timeline> {
    let p = model::from_value(v, &|s: &str| s.to_string(), &engine::Schemas)?;
    Timeline::of(&p).map_err(|e| anyhow!(e))
}

pub(crate) struct Files(std::sync::Arc<media::Library>);
impl timeline::Provider for Files {
    fn image(&self, m: &modulate::Media) -> Option<Frame> {
        crate::load_image(m.path.as_deref()?).ok()
    }
    fn video(&self, m: &modulate::Media, index: i64, fps: f64, w: usize, h: usize) -> Option<Frame> {
        self.0.video_frame(m.path.as_deref()?, index as f64 / fps, w, h).ok()
    }
}

/// Render frames 0..n in order; the mean milliseconds per frame (after the first, which warms the decoder).
fn play(tl: &Timeline, files: &Files, gpu: Option<&dyn engine::gpu::Gpu>, long: f64, n: usize) -> Result<f64> {
    let s = Session::new(tl, files).with_cache(2 << 30).with_gpu(gpu);
    s.render("main", 0.0, Some(long)).map_err(|e| anyhow!(e))?;
    let t = Instant::now();
    for f in 1..n {
        s.render("main", f as f64, Some(long)).map_err(|e| anyhow!(e))?;
    }
    Ok(t.elapsed().as_secs_f64() * 1000.0 / (n - 1) as f64)
}

pub fn run(gpu_too: bool) -> Result<()> {
    let dir = root().join("target/bench");
    std::fs::create_dir_all(&dir)?;
    let clip = dir.join("clip-1080p-150.mp4");
    let n = 150;
    if !clip.exists() {
        eprintln!("encoding a {n}-frame 1080p test clip…");
        make_clip(&clip, n)?;
    }
    let files = Files(std::sync::Arc::new(media::Library::new()));
    let gpu = if gpu_too { gpu::WgpuGpu::new() } else { None };
    let mut rows: Vec<(String, f64, f64, &str)> = vec![];

    // 1. A still edit at 1024 px: the default chain, then one change with the stage cache.
    {
        let g = root().join("../packages/engine/test/goldens/sources");
        let srcs: Vec<Frame> = (0..3).map(|i| engine::io::load_png(g.join(format!("src{i}.png")))).collect::<Result<_, _>>().map_err(|e| anyhow!(e))?;
        let mut still = apply_recipe(&Still::default(), "Classic mosh").map_err(|e| anyhow!(e))?;
        let store = StageCache::new(2 << 30);
        let cache = ChainCache { store: &store as &dyn StageStore, key: "bench".into(), temporal_sig: String::new() };
        let t = Instant::now();
        render_still_with(&still, &srcs, 1024.0, 0.0, None, None, Some(&cache), None);
        let cold = t.elapsed().as_secs_f64() * 1000.0;
        // Change the RGB split (step 5 of 6): only it and the noise after it run again.
        let mut times = vec![];
        for rx in [12, 18, 24, 30] {
            still.clip.chain[4].params.insert("rx".into(), json!(rx));
            let t = Instant::now();
            render_still_with(&still, &srcs, 1024.0, 0.0, None, None, Some(&cache), None);
            times.push(t.elapsed().as_secs_f64() * 1000.0);
        }
        let change = times.iter().sum::<f64>() / times.len() as f64;
        rows.push(("still 1024 px, default chain: a change".into(), change, 120.0, "ms"));
        rows.push(("still 1024 px, default chain: from scratch".into(), cold, f64::NAN, "ms"));
    }

    // 2. and 3. Preview at half resolution (960 px) of a 1080p comp.
    let gpu_chain = vec![fx("a", "rgb", json!({ "rx": 14 })), fx("b", "slices", json!({})), fx("c", "mirror", json!({ "mode": "quad" })), fx("d", "wave", json!({})), fx("e", "noise", json!({}))];
    let mut heavy = gpu_chain.clone();
    heavy.insert(2, fx("p", "pixelsort", json!({})));
    for (name, chain, budget) in [("preview 1080p at 1/2, no effects", vec![], f64::NAN), ("preview 1080p at 1/2, GPU-only chain", gpu_chain, 30.0), ("preview 1080p at 1/2, with pixel sort", heavy, 12.0)] {
        let tl = timeline_of(&project(&clip, n, chain, false))?;
        let ms = play(&tl, &files, None, 960.0, 30)?;
        rows.push((format!("{name} (CPU)"), 1000.0 / ms, budget, "fps"));
        if let Some(g) = &gpu {
            let ms = play(&tl, &files, Some(g), 960.0, 30)?;
            rows.push((format!("{name} (GPU)"), 1000.0 / ms, budget, "fps"));
        }
    }

    // Pieces of a frame.
    {
        let time = |f: &mut dyn FnMut()| { f(); let t = Instant::now(); for _ in 0..5 { f(); } t.elapsed().as_secs_f64() * 1000.0 / 5.0 };
        let lib = media::Library::new();
        let mut k = 0.0;
        rows.push(("  decode a 1080p frame (to RGBA)".into(), time(&mut || { k += 1.0; lib.video_frame(clip.to_str().unwrap(), k / 30.0, 1920, 1080).unwrap(); }), f64::NAN, "ms"));
        let img = engine::io::load_png(root().join("../packages/engine/test/goldens/sources/src0.png")).map_err(|e| anyhow!(e))?;
        let cover = engine::params::Params(engine::params::resolve(engine::basemix::base_params(), &model::Obj::new()));
        rows.push(("  fit a 900x1125 still to 1920x1080".into(), time(&mut || { engine::pipeline::fit_sources(std::slice::from_ref(&img), 1920, 1080, &cover); }), f64::NAN, "ms"));
        let big = Frame::new(1920, 1080);
        rows.push(("  canvas from a 1080p frame".into(), time(&mut || { engine::canvas::Canvas::from_frame(&big); }), f64::NAN, "ms"));
        let cv = engine::canvas::Canvas::from_frame(&big);
        rows.push(("  canvas back to a 1080p frame".into(), time(&mut || { cv.to_frame(); }), f64::NAN, "ms"));
        let srcs = engine::pipeline::fit_sources(&[img.clone(), img.clone(), img.clone()], 1920, 1080, &cover);
        let base = engine::params::Params(engine::params::resolve(engine::basemix::base_params(), serde_json::json!({ "mode": "strips", "count": 6 }).as_object().unwrap()));
        rows.push(("  strips mix of 3 sources at 1080p".into(), time(&mut || { engine::basemix::base_mix(&srcs, 1920, 1080, &mut engine::rng::base_mix_rng(1.0), &base, 1.875); }), f64::NAN, "ms"));
    }

    if std::env::var("BENCH_SCALING").is_ok() {
        let path = clip.to_str().unwrap().to_string();
        for th in [1usize, 4, 20] {
            let lib = media::Library::new();
            lib.video_frame(&path, 0.0, 1920, 1080).map_err(|e| anyhow!(e))?;
            let t = Instant::now();
            std::thread::scope(|s| {
                for k in 0..th {
                    let (lib, path) = (&lib, &path);
                    s.spawn(move || {
                        let mut i = k;
                        while i < 60 {
                            lib.video_frame(path, i as f64 / 30.0, 1920, 1080).unwrap();
                            i += th;
                        }
                    });
                }
            });
            rows.push((format!("  decode 60 frames, {th} threads interleaved"), t.elapsed().as_secs_f64() * 1000.0 / 60.0, f64::NAN, "ms/frame"));
        }
    }

    if std::env::var("BENCH_EFFECTS").is_ok() {
        let img = engine::io::load_png(root().join("../packages/engine/test/goldens/sources/src1.png")).map_err(|e| anyhow!(e))?;
        let cover = engine::params::Params(engine::params::resolve(engine::basemix::base_params(), &model::Obj::new()));
        let srcs = engine::pipeline::fit_sources(std::slice::from_ref(&img), 1920, 1080, &cover);
        let f = srcs[0].frame.clone();
        for kind in ["face", "datamosh", "jpeg", "pixelsort", "rgb", "noise"] {
            let def = engine::effect(kind).unwrap();
            let p = engine::params::Params(engine::params::defaults(&def.params));
            let mut times = vec![];
            for _ in 0..4 {
                let mut ctx = engine::Ctx { rng: engine::rng::Rng::new(7), k: 1.875, sources: &srcs, frame: 0.0, history: None, previous: None, note: None };
                let t = Instant::now();
                (def.run)(f.clone(), &p, &mut ctx);
                times.push(t.elapsed().as_secs_f64() * 1000.0);
            }
            rows.push((format!("  {kind} at 1080p"), times[1..].iter().sum::<f64>() / 3.0, f64::NAN, "ms"));
        }
        for (name, preset) in [("speed", filmcraft_h264enc::Preset::Speed), ("balanced", filmcraft_h264enc::Preset::Balanced)] {
            let mut cfg = filmcraft_h264enc::EncoderConfig::new(1920, 1080, 30, 1);
            cfg.preset = preset;
            cfg.slices = 17;
            cfg.rate = filmcraft_h264enc::RateControl::Vbr { target_kbps: 16000, max_kbps: 24000 };
            let mut enc = filmcraft_h264enc::Encoder::new(cfg).map_err(|e| anyhow!(e.to_string()))?;
            let (y, u, v) = media::yuv::rgba_to_420_8(&f.data, 1920, 1080);
            let fr = filmcraft_h264enc::YuvFrame { y: &y, u: &u, v: &v, y_stride: 1920, uv_stride: 960 };
            let t = Instant::now();
            for i in 0..10 { enc.encode(&fr, i).map_err(|e| anyhow!(e.to_string()))?; }
            rows.push((format!("  H.264 {name} at 1080p"), t.elapsed().as_secs_f64() * 100.0, f64::NAN, "ms"));
            let t = Instant::now();
            for _ in 0..10 { media::yuv::rgba_to_420_8(&f.data, 1920, 1080); }
            if name == "speed" { rows.push(("  RGBA to 4:2:0 at 1080p".into(), t.elapsed().as_secs_f64() * 100.0, f64::NAN, "ms")); }
        }
    }

    // Parallel decoding alone: the mosh clip with no chain, on every thread.
    {
        let tl = timeline_of(&project(&clip, n, vec![], true))?;
        let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
        let lib = std::sync::Arc::new(media::Library::new());
        let make = || Files(lib.clone());
        let list: Vec<f64> = (0..30).map(|f| f as f64).collect();
        for th in [1, threads] {
            let t = Instant::now();
            timeline::parallel::render_frames(&tl, "main", &list, None, th, 2 << 30, None, &make, &mut |_, _| Ok(())).map_err(|e| anyhow!(e))?;
            rows.push((format!("  mosh clip, no chain, {th} threads"), t.elapsed().as_secs_f64() * 1000.0 / 30.0, f64::NAN, "ms/frame"));
        }
    }

    // Real-time playback at half resolution through the player (frames rendered ahead of the clock on all cores),
    // with a tone on an audio track so the audio clock leads (muted).
    for (name, chain) in [("playback 1080p at 1/2, GPU-only chain (player)", vec![fx("a", "rgb", json!({ "rx": 14 })), fx("b", "slices", json!({})), fx("c", "mirror", json!({ "mode": "quad" })), fx("d", "wave", json!({})), fx("e", "noise", json!({}))])] {
        let mut v = project(&clip, n, chain, false);
        let wav = dir.join("tone.wav");
        write_tone(&wav, 6.0)?;
        v["media"].as_array_mut().unwrap().push(json!({ "id": "tone", "name": "tone.wav", "hash": "bench-tone", "width": 0, "height": 0, "origin": "file", "path": wav.to_string_lossy(), "audio": { "duration": 6, "sampleRate": 48000, "channels": 2 } }));
        v["comps"][0]["audio"] = json!([{ "id": "at", "name": "Tone", "gain": 1, "mute": false, "solo": false, "clips": [{ "id": "ac", "start": 0, "length": n, "media": "tone", "in": 0, "gain": 1 }] }]);
        let tl = std::sync::Arc::new(timeline_of(&v)?);
        let lib = std::sync::Arc::new(media::Library::new());
        let c = tl.comp("main").unwrap();
        let sound = std::sync::Arc::new(media::mix::mixdown(&lib, &tl, c, 0.0, c.frames));
        let l2 = lib.clone();
        let make: session::player::MakeProvider = std::sync::Arc::new(move || Box::new(Files(l2.clone())));
        let threads = std::env::var("BENCH_THREADS").ok().and_then(|v| v.parse().ok()).unwrap_or(6);
        let opts = session::player::Options { comp: "main".into(), from: 0, long_side: Some(960.0), threads, looping: false, muted: true, to: None, loop_from: None, cache_bytes: 2 << 30 };
        let mut player = session::player::Player::start(tl.clone(), opts, make, None, Some(sound)).map_err(|e| anyhow!(e))?;
        let t = Instant::now();
        let mut picks = vec![];
        while t.elapsed().as_secs_f64() < 5.0 && !player.finished() {
            if let Some((f, _)) = player.take() {
                picks.push(f);
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        // Measured on the clock: frames shown per second of comp time that passed.
        let el = player.clock.now();
        let s = player.stats();
        let clock = if player.clock.following_audio() { "audio clock" } else if player.clock.device().is_some() { "audio stalled, wall time" } else { "frame clock" };
        if std::env::var("BENCH_PICKS").is_ok() {
            eprintln!("first {:?} last {:?}", &picks[..8.min(picks.len())], &picks[picks.len().saturating_sub(8)..]);
        }
        let stopped = Instant::now();
        player.stop();
        rows.push((format!("{name}, {threads} threads, {clock}"), s.shown as f64 / el, 30.0, "fps"));
        rows.push((format!("  dropped {} of {} frames ({} skipped between shown ones), shown {:.0} ms after their time; stopping took {} ms", s.dropped, s.shown + s.dropped, s.skipped, s.late_ms, stopped.elapsed().as_millis()), f64::NAN, f64::NAN, ""));
    }

    // 4. Final 1080p30 render of the default chain (a mosh clip over the clip and two stills) to H.264.
    {
        let still = apply_recipe(&Still::default(), "Classic mosh").map_err(|e| anyhow!(e))?;
        let chain: Vec<Value> = still.clip.chain.iter().map(|f| serde_json::to_value(f).unwrap()).collect();
        let tl = timeline_of(&project(&clip, n, chain, true))?;
        // BENCH_FINAL_FRAMES: a longer export (each thread's first frame pays for fitting stills and opening the video).
        let frames: usize = std::env::var("BENCH_FINAL_FRAMES").ok().and_then(|v| v.parse().ok()).unwrap_or(30).min(n);
        let s = Session::new(&tl, &files).with_cache(2 << 30);
        let t = Instant::now();
        for f in 0..10 {
            s.render("main", 100.0 + f as f64 - 100.0 + 30.0, None).map_err(|e| anyhow!(e))?;
        }
        rows.push(("  of which rendering alone".into(), t.elapsed().as_secs_f64() * 1000.0 / 10.0, f64::NAN, "ms/frame"));
        let mut ex = Exporter::create(Format::H264, dir.join("final.mp4").to_str().unwrap(), 1920, 1080, 30.0, None).map_err(|e| anyhow!(e))?;
        let t = Instant::now();
        let blank = Frame::new(1920, 1080);
        for _ in 0..10 {
            ex.write(&blank).map_err(|e| anyhow!(e))?;
        }
        rows.push(("  of which encoding alone (blank frames)".into(), t.elapsed().as_secs_f64() * 1000.0 / 10.0, f64::NAN, "ms/frame"));
        let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
        if std::env::var("BENCH_SCALING").is_ok() {
            let lib = std::sync::Arc::new(media::Library::new());
            let make = || Files(lib.clone());
            let list: Vec<f64> = (0..24).map(|f| f as f64).collect();
            for th in [1, 2, 4, 8, threads] {
                let t = Instant::now();
                timeline::parallel::render_frames(&tl, "main", &list, None, th, 2 << 30, None, &make, &mut |_, _| Ok(())).map_err(|e| anyhow!(e))?;
                rows.push((format!("  default chain, render only, {th} threads"), t.elapsed().as_secs_f64() * 1000.0 / 24.0, f64::NAN, "ms/frame"));
            }
        }
        let mut ex = Exporter::create(Format::H264, dir.join("final.mp4").to_str().unwrap(), 1920, 1080, 30.0, None).map_err(|e| anyhow!(e))?;
        let threads = std::env::var("BENCH_THREADS").ok().and_then(|v| v.parse().ok()).unwrap_or(threads);
        let lib = std::sync::Arc::new(media::Library::new());
        let make = || Files(lib.clone());
        let list: Vec<f64> = (0..frames).map(|f| f as f64).collect();
        let t = Instant::now();
        let mut in_sink = 0.0;
        timeline::parallel::render_frames(&tl, "main", &list, None, threads, 2 << 30, None, &make, &mut |_, img| {
            let t = Instant::now();
            let r = ex.write(&img);
            in_sink += t.elapsed().as_secs_f64() * 1000.0;
            r
        })
        .map_err(|e| anyhow!(e))?;
        ex.finish().map_err(|e| anyhow!(e))?;
        rows.push(("  of which encoding, under load".into(), in_sink / frames as f64, f64::NAN, "ms/frame"));
        // As the Electron bench measures it: the default chain on one video clip.
        let one = timeline_of(&project(&clip, n, still.clip.chain.iter().map(|f| serde_json::to_value(f).unwrap()).collect(), false))?;
        let mut ex1 = Exporter::create(Format::H264, dir.join("final1.mp4").to_str().unwrap(), 1920, 1080, 30.0, None).map_err(|e| anyhow!(e))?;
        let t1 = Instant::now();
        timeline::parallel::render_frames(&one, "main", &list, None, threads, 2 << 30, None, &make, &mut |_, img| ex1.write(&img)).map_err(|e| anyhow!(e))?;
        ex1.finish().map_err(|e| anyhow!(e))?;
        rows.push((format!("final 1080p30, default chain on one video ({threads} threads)"), t1.elapsed().as_secs_f64() * 1000.0 / frames as f64, 66.7, "ms/frame"));
        if std::env::var("BENCH_SCALING").is_ok() {
            let rendered: Vec<Frame> = (0..8).map(|f| s.render("main", f as f64, None).unwrap()).collect();
            for preset in [filmcraft_h264enc::Preset::Balanced, filmcraft_h264enc::Preset::Speed] {
                let mut cfg = filmcraft_h264enc::EncoderConfig::new(1920, 1080, 30, 1);
                cfg.preset = preset;
                cfg.slices = 17;
                cfg.rate = filmcraft_h264enc::RateControl::Vbr { target_kbps: 16000, max_kbps: 24000 };
                let mut enc = filmcraft_h264enc::Encoder::new(cfg).map_err(|e| anyhow!(e.to_string()))?;
                let t = Instant::now();
                for (i, f) in rendered.iter().enumerate() {
                    let (y, u, v) = media::yuv::rgba_to_420_8(&f.data, 1920, 1080);
                    enc.encode(&filmcraft_h264enc::YuvFrame { y: &y, u: &u, v: &v, y_stride: 1920, uv_stride: 960 }, i as i64).map_err(|e| anyhow!(e.to_string()))?;
                }
                rows.push((format!("  encoding rendered frames alone ({preset:?})"), t.elapsed().as_secs_f64() * 1000.0 / 8.0, f64::NAN, "ms/frame"));
            }
        }        let ms = t.elapsed().as_secs_f64() * 1000.0 / frames as f64;
        rows.push((format!("final 1080p30 render, default chain, to H.264 ({threads} threads)"), ms, 66.7, "ms/frame"));
    }

    println!("{:<52} {:>10} {:>10}", "", "measured", "budget");
    for (name, v, b, unit) in rows {
        let ok = if b.is_nan() {
            ""
        } else if unit == "fps" {
            if v >= b { "ok" } else { "OVER" }
        } else if v <= b {
            "ok"
        } else {
            "OVER"
        };
        let budget = if b.is_nan() { String::new() } else { format!("{b:.0}") };
        println!("{name:<52} {v:>8.1} {unit:<8} {budget:>6} {ok}");
    }
    Ok(())
}

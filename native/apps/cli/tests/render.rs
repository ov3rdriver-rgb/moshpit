//! `cli render` end to end: a .mosh comp against the TypeScript timeline's render of it, a prototype preset
//! against its golden, and exports (H.264 + AAC, ProRes 4444 + PCM, PNG sequences) read back through FilmCraft's
//! decoders, including an exported MP4 used as a video source.

use engine::compare::compare;
use engine::io::load_png;
use engine::Frame;
use serde_json::{Value, json};
use std::path::PathBuf;
use std::process::Command;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}
fn out_dir() -> PathBuf {
    let d = root().join("../../target/cli-test");
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn run(args: &[&str]) -> (bool, String) {
    // The references are the TypeScript engine without vision models.
    let o = Command::new(env!("CARGO_BIN_EXE_cli")).env("MOSHPIT_VISION", "off").args(args).output().unwrap();
    (o.status.success(), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
}

#[test]
fn renders_a_project_comp_as_the_typescript_timeline() {
    let out = out_dir().join("comp.png");
    let (ok, log) = run(&["render", root().join("tests/fixtures/comp.mosh").to_str().unwrap(), "-o", out.to_str().unwrap()]);
    assert!(ok, "{log}");
    let r = compare(&load_png(&out).unwrap(), &load_png(root().join("tests/fixtures/comp.expected.png")).unwrap());
    println!("comp: delta {:.3} ssim {:.4}", r.delta, r.ssim);
    assert!(r.delta < 1.5 && r.ssim > 0.97, "delta {} ssim {}", r.delta, r.ssim);
}

#[test]
fn renders_a_prototype_preset_with_a_recipe() {
    let g = root().join("../../../packages/engine/test/goldens");
    let preset = out_dir().join("preset.json");
    std::fs::write(&preset, r#"{ "app": "moshpit", "v": 1, "seed": 4417, "aspect": "first image", "bg": "transparent", "base": { "mode": "strips" }, "stack": [] }"#).unwrap();
    let out = out_dir().join("classic.png");
    let srcs: Vec<String> = (0..3).map(|i| g.join(format!("sources/src{i}.png")).to_string_lossy().into_owned()).collect();
    let mut args = vec!["render", preset.to_str().unwrap(), "-o", out.to_str().unwrap(), "--recipe", "Classic mosh", "--size", "512"];
    for s in &srcs {
        args.push("--source");
        args.push(s);
    }
    let (ok, log) = run(&args);
    assert!(ok, "{log}");
    // Classic mosh uses Pixel sort, rebuilt since the TypeScript reference: held to the native render (written
    // on the first run, or with GOLDEN_UPDATE=1), the same within rounding.
    let golden = root().join("tests/goldens/recipe-classic-mosh.png");
    std::fs::create_dir_all(golden.parent().unwrap()).unwrap();
    if std::env::var("GOLDEN_UPDATE").is_ok() || !golden.exists() {
        std::fs::copy(&out, &golden).unwrap();
    }
    let _ = g;
    let r = compare(&load_png(&out).unwrap(), &load_png(&golden).unwrap());
    assert!(r.delta < 0.01 && r.ssim > 0.999, "delta {} ssim {}", r.delta, r.ssim);
}

#[test]
fn refuses_what_it_cannot_do() {
    let comp = root().join("tests/fixtures/comp.mosh");
    let (ok, log) = run(&["render", comp.to_str().unwrap(), "-o", "x.avi"]);
    assert!(!ok && log.contains(".png, .mp4, .mov, .webm or .gif"),"{log}");
    let (ok, log) = run(&["render", comp.to_str().unwrap(), "-o", "x.png", "--frame", "5"]);
    assert!(!ok && log.contains("outside"), "{log}");
    let (ok, log) = run(&["render", comp.to_str().unwrap(), "-o", "x.mp4", "--from", "3", "--to", "3"]);
    assert!(!ok && log.contains("nothing to render"), "{log}");
    let (ok, _) = run(&["nope"]);
    assert!(!ok);
}

/// A 48 kHz stereo 16-bit WAV: a sine at `hz` and `amp` for `secs`.
fn write_wav(path: &PathBuf, hz: f64, amp: f64, secs: f64) {
    let n = (48000.0 * secs) as usize;
    let mut d = Vec::new();
    let data = (n * 4) as u32;
    d.extend_from_slice(b"RIFF");
    d.extend_from_slice(&(36 + data).to_le_bytes());
    d.extend_from_slice(b"WAVEfmt ");
    d.extend_from_slice(&16u32.to_le_bytes());
    d.extend_from_slice(&1u16.to_le_bytes());
    d.extend_from_slice(&2u16.to_le_bytes());
    d.extend_from_slice(&48000u32.to_le_bytes());
    d.extend_from_slice(&(48000u32 * 4).to_le_bytes());
    d.extend_from_slice(&4u16.to_le_bytes());
    d.extend_from_slice(&16u16.to_le_bytes());
    d.extend_from_slice(b"data");
    d.extend_from_slice(&data.to_le_bytes());
    for i in 0..n {
        let s = ((i as f64 / 48000.0 * hz * std::f64::consts::TAU).sin() * amp * 32767.0) as i16;
        d.extend_from_slice(&s.to_le_bytes());
        d.extend_from_slice(&s.to_le_bytes());
    }
    std::fs::write(path, d).unwrap();
}

/// The comp fixture made 12 frames long at 25 fps with a re-rolling final noise and a tone on an audio track.
fn moving_project(dir: &PathBuf) -> PathBuf {
    let mut p: Value = serde_json::from_str(&std::fs::read_to_string(root().join("tests/fixtures/comp.mosh")).unwrap()).unwrap();
    // Media paths in the fixture are relative to tests/fixtures.
    for m in p["media"].as_array_mut().unwrap() {
        let rel = m["path"].as_str().unwrap().to_string();
        m["path"] = json!(root().join("tests/fixtures").join(rel).canonicalize().unwrap().to_string_lossy());
    }
    write_wav(&dir.join("tone.wav"), 440.0, 0.5, 1.0);
    p["media"].as_array_mut().unwrap().push(json!({
        "id": "tone", "name": "tone.wav", "hash": "tone", "width": 0, "height": 0, "origin": "file",
        "path": dir.join("tone.wav").to_string_lossy(), "audio": { "duration": 1, "sampleRate": 48000, "channels": 2 }
    }));
    let c = &mut p["comps"][0];
    c["frames"] = json!(12);
    c["fps"] = json!(25);
    for t in c["tracks"].as_array_mut().unwrap() {
        for k in t["clips"].as_array_mut().unwrap() {
            k["length"] = json!(12);
        }
    }
    c["finalChain"][0]["seedMode"] = json!({ "kind": "everyFrame" });
    c["audio"] = json!([{ "id": "at", "name": "Tone", "gain": 1, "mute": false, "solo": false,
        "clips": [{ "id": "ac", "start": 0, "length": 12, "media": "tone", "in": 0, "gain": 0.8, "fadeIn": 3 }] }]);
    let path = dir.join("moving.mosh");
    std::fs::write(&path, serde_json::to_string(&p).unwrap()).unwrap();
    path
}

fn frame_png(project: &PathBuf, f: usize, name: &str, flatten: bool) -> Frame {
    let out = out_dir().join(name);
    let f = f.to_string();
    let mut args = vec!["render", project.to_str().unwrap(), "-o", out.to_str().unwrap(), "--frame", &f];
    if !flatten {
        args.push("--no-flatten");
    }
    let (ok, log) = run(&args);
    assert!(ok, "{log}");
    load_png(&out).unwrap()
}

#[test]
fn exports_video_with_sound_and_reads_it_back() {
    let dir = out_dir().join("export");
    std::fs::create_dir_all(&dir).unwrap();
    let project = moving_project(&dir);
    let lib = media::Library::new();

    // H.264 + AAC in MP4, through the OS's hardware encoder when there is one (auto) and through FilmCraft's.
    let mp4 = dir.join("moving.mp4");
    for enc in ["software", "auto"] {
    let mp4 = if enc == "auto" { mp4.clone() } else { dir.join("moving-software.mp4") };
    let (ok, log) = run(&["render", project.to_str().unwrap(), "-o", mp4.to_str().unwrap(), "--encoder", enc]);
    assert!(ok, "{log}");
    println!("{enc} encoder:");
    let src = lib.open(mp4.to_str().unwrap()).unwrap();
    let info = src.info();
    let v = info.video.as_ref().expect("a video track");
    println!("mp4: {}x{} {} at {}/{} fps, {:.3} s, audio {:?}", v.width, v.height, v.codec, v.frame_rate.num, v.frame_rate.den, info.duration.seconds(), info.audio().map(|a| (&a.codec, a.sample_rate, a.channels)));
    assert_eq!((v.frame_rate.num, v.frame_rate.den), (25, 1));
    assert!((info.duration.seconds() - 12.0 / 25.0).abs() < 0.05, "duration {}", info.duration.seconds());
    let want = frame_png(&project, 7, "moving-7.png", false);
    let got = lib.video_frame(mp4.to_str().unwrap(), 7.0 / 25.0, want.width, want.height).unwrap();
    let r = compare(&got, &opaque(&want));
    println!("mp4 frame 7: delta {:.3} ssim {:.4}", r.delta, r.ssim);
    // Lossy (the grain re-rolls every frame), but the right frame: closer than its neighbours, colours unchanged.
    for k in [6usize, 8] {
        let o = compare(&got, &opaque(&frame_png(&project, k, "neighbour.png", false))).delta;
        assert!(o > r.delta + 0.5, "frame {k} matches as well as 7 ({o} vs {})", r.delta);
    }
    let mean = |f: &Frame, c: usize| f.data.chunks_exact(4).map(|p| p[c] as f64).sum::<f64>() / (f.data.len() / 4) as f64;
    for c in 0..3 {
        assert!((mean(&got, c) - mean(&opaque(&want), c)).abs() < 1.5, "channel {c} shifted");
    }
    assert!(r.ssim > 0.97, "H.264 frame 7 too far: {} / {}", r.delta, r.ssim);
    // The sound: the tone at gain 0.8 after its fade-in (peak 0.4), for the comp's length.
    let [l, _] = lib.audio(mp4.to_str().unwrap(), 0.3, 0.1).unwrap();
    let rms = (l.iter().map(|s| s * s).sum::<f32>() / l.len() as f32).sqrt();
    println!("mp4 audio rms {rms:.3} (want {:.3})", 0.4 / 2f32.sqrt());
    assert!((rms - 0.4 / 2f32.sqrt()).abs() < 0.03, "rms {rms}");
    }

    // ProRes 4444 + PCM in MOV: near-lossless, alpha kept.
    let mov = dir.join("moving.mov");
    let (ok, log) = run(&["render", project.to_str().unwrap(), "-o", mov.to_str().unwrap(), "--from", "2", "--to", "8"]);
    assert!(ok, "{log}");
    let info = lib.open(mov.to_str().unwrap()).unwrap().info().clone();
    println!("mov: {:?} {:.3} s, audio {:?}", info.video.as_ref().map(|v| (&v.codec, v.has_alpha)), info.duration.seconds(), info.audio().map(|a| (&a.codec, a.sample_rate)));
    assert!((info.duration.seconds() - 6.0 / 25.0).abs() < 0.05);
    let want = frame_png(&project, 5, "moving-5.png", false);
    let got = lib.video_frame(mov.to_str().unwrap(), 3.0 / 25.0, want.width, want.height).unwrap();
    let r = compare(&got, &want);
    println!("mov frame 5: delta {:.3} ssim {:.4}", r.delta, r.ssim);
    // Lossy on the per-frame grain (about 5% of pixels move by more than 8), but unbiased and with alpha.
    assert!(r.ssim > 0.99, "ProRes frame too far: {} / {}", r.delta, r.ssim);
    let bias = |c: usize| got.data.chunks_exact(4).zip(want.data.chunks_exact(4)).map(|(a, b)| a[c] as f64 - b[c] as f64).sum::<f64>() / (got.data.len() / 4) as f64;
    assert!((0..3).all(|c| bias(c).abs() < 0.5), "ProRes shifted the colours");
    assert!(info.video.as_ref().is_some_and(|v| v.has_alpha), "ProRes 4444 should carry alpha");
    let [l, _] = lib.audio(mov.to_str().unwrap(), 0.1, 0.1).unwrap();
    let rms = (l.iter().map(|s| s * s).sum::<f32>() / l.len() as f32).sqrt();
    assert!((rms - 0.4 / 2f32.sqrt()).abs() < 0.02, "mov rms {rms}");

    // A PNG sequence, numbered from 1, each frame as the single render.
    let seq = dir.join("seq_%04d.png");
    let (ok, log) = run(&["render", project.to_str().unwrap(), "-o", seq.to_str().unwrap(), "--to", "4"]);
    assert!(ok, "{log}");
    let third = load_png(dir.join("seq_0003.png")).unwrap();
    assert_eq!(third.data, frame_png(&project, 2, "moving-2.png", false).data);
    assert!(!dir.join("seq_0005.png").exists());

    // VP9 + Opus in WebM: the right frame, the sound.
    let webm = dir.join("moving.webm");
    let (ok, log) = run(&["render", project.to_str().unwrap(), "-o", webm.to_str().unwrap()]);
    assert!(ok, "{log}");
    let info = lib.open(webm.to_str().unwrap()).unwrap().info().clone();
    let v = info.video.as_ref().expect("a video track");
    println!("webm: {}x{} {} alpha {} {:.3} s, audio {:?}", v.width, v.height, v.codec, v.has_alpha, info.duration.seconds(), info.audio().map(|a| (&a.codec, a.sample_rate)));
    assert!((info.duration.seconds() - 12.0 / 25.0).abs() < 0.05, "webm duration {}", info.duration.seconds());
    assert!(v.has_alpha && v.codec.contains("VP9"), "VP9 with alpha");
    let want = opaque(&frame_png(&project, 7, "moving-7.png", false));
    let got = lib.video_frame(webm.to_str().unwrap(), 7.0 / 25.0, want.width, want.height).unwrap();
    let r = compare(&got, &want);
    println!("webm frame 7: delta {:.3} ssim {:.4}", r.delta, r.ssim);
    for k in [6usize, 8] {
        let o = compare(&got, &opaque(&frame_png(&project, k, "neighbour.png", false))).delta;
        assert!(o > r.delta + 0.5, "webm frame {k} matches as well as 7 ({o} vs {})", r.delta);
    }
    assert!(r.ssim > 0.9, "VP9 frame 7 too far: {} / {}", r.delta, r.ssim);
    let [l, _] = lib.audio(webm.to_str().unwrap(), 0.3, 0.1).unwrap();
    let rms = (l.iter().map(|s| s * s).sum::<f32>() / l.len() as f32).sqrt();
    println!("webm audio rms {rms:.3}");
    assert!((rms - 0.4 / 2f32.sqrt()).abs() < 0.05, "webm rms {rms}");

    // A GIF: one image per frame, each with a graphic control block (delay, transparency), looping.
    let gif = dir.join("moving.gif");
    let (ok, log) = run(&["render", project.to_str().unwrap(), "-o", gif.to_str().unwrap()]);
    assert!(ok, "{log}");
    let bytes = std::fs::read(&gif).unwrap();
    assert_eq!(&bytes[..6], b"GIF89a");
    assert!(bytes.windows(11).any(|w| w == b"NETSCAPE2.0"), "a looping GIF");
    let controls = bytes.windows(3).filter(|w| w == &[0x21, 0xF9, 0x04]).count();
    assert!(controls >= 12, "12 frames, found {controls} control blocks");

    // The MP4 as a video source: a media clip showing it renders the decoded frames.
    let (w, h) = {
        let v = lib.open(mp4.to_str().unwrap()).unwrap().info().video.clone().unwrap();
        (v.width, v.height)
    };
    let mut p2: Value = serde_json::from_str(&std::fs::read_to_string(&project).unwrap()).unwrap();
    p2["media"].as_array_mut().unwrap().push(json!({
        "id": "vid", "name": "moving.mp4", "hash": "vid", "width": w, "height": h, "origin": "file", "path": mp4.to_string_lossy(),
        "video": { "fps": 25, "duration": 0.48, "frames": 12, "hasAudio": true }
    }));
    let c = &mut p2["comps"][0];
    c["finalChain"] = json!([]);
    c["audio"] = json!([]);
    c["tracks"] = json!([{ "id": "t", "name": "T", "blend": "normal", "opacity": 1, "mute": false, "solo": false,
        "clips": [{ "id": "k", "kind": "media", "start": 0, "length": 12, "sources": [{ "media": "vid" }], "base": {}, "chain": [] }] }]);
    c["aspect"] = json!(format!("{w}:{h}"));
    let p2_path = dir.join("from-video.mosh");
    std::fs::write(&p2_path, serde_json::to_string(&p2).unwrap()).unwrap();
    // Its own sound as the soundtrack (--audio video): the project has no audio tracks.
    let with_sound = dir.join("from-video-sound.mp4");
    let (ok, log) = run(&["render", p2_path.to_str().unwrap(), "-o", with_sound.to_str().unwrap(), "--audio", "video", "--encoder", "software"]);
    assert!(ok, "{log}");
    let [l, _] = lib.audio(with_sound.to_str().unwrap(), 0.3, 0.1).unwrap();
    let rms = (l.iter().map(|s| s * s).sum::<f32>() / l.len() as f32).sqrt();
    assert!((rms - 0.4 / 2f32.sqrt()).abs() < 0.05, "the video's own sound: rms {rms}");
    let silent = dir.join("from-video-none.mp4");
    assert!(run(&["render", p2_path.to_str().unwrap(), "-o", silent.to_str().unwrap(), "--audio", "none"]).0);
    assert!(lib.open(silent.to_str().unwrap()).unwrap().info().audio().is_none(), "--audio none: no sound track");
    let shown = frame_png(&p2_path, 7, "from-video-7.png", true);
    let decoded = lib.video_frame(mp4.to_str().unwrap(), 7.0 / 25.0, shown.width, shown.height).unwrap();
    let r = compare(&shown, &decoded);
    println!("video source frame 7: delta {:.3}", r.delta);
    assert!(r.delta < 1.0, "a video source should render its decoded frame: {}", r.delta);
}

/// H.264 keeps the straight colour and drops alpha.
fn opaque(f: &Frame) -> Frame {
    let mut o = f.clone();
    o.data.chunks_exact_mut(4).for_each(|p| p[3] = 255);
    o
}

#[test]
fn audio_followers_read_the_songs_analysis() {
    let dir = out_dir().join("follow");
    std::fs::create_dir_all(&dir).unwrap();
    let base = moving_project(&dir);
    let mut p: Value = serde_json::from_str(&std::fs::read_to_string(&base).unwrap()).unwrap();
    let fx = p["comps"][0]["finalChain"][0]["id"].as_str().unwrap().to_string();
    p["comps"][0]["automation"] = json!([{ "id": "au", "name": "Follow", "mute": false, "clips": [{ "id": "f", "start": 0, "length": 12, "kind": "audio",
        "target": { "effect": fx, "param": "grain" }, "audio": { "track": "at", "feature": "level", "amount": 0.8, "attack": 5, "release": 50, "invert": false } }] }]);
    let followed = dir.join("followed.mosh");
    std::fs::write(&followed, serde_json::to_string(&p).unwrap()).unwrap();
    let plain = frame_png(&base, 8, "follow-plain.png", false);
    let moved = frame_png(&followed, 8, "follow-moved.png", false);
    let r = compare(&plain, &moved);
    println!("grain following the tone's level: delta {:.2} from the same frame without it", r.delta);
    assert!(r.delta > 1.0, "the follower should change the grain");
}

#[test]
fn exports_sound_alone_and_at_another_frame_rate() {
    let dir = out_dir().join("export-extra");
    std::fs::create_dir_all(&dir).unwrap();
    let project = moving_project(&dir);
    let lib = media::Library::new();

    // WAV: the comp's sound alone, 24-bit stereo at 48 kHz, the comp's length (12 frames at 25 fps).
    let wav = dir.join("moving.wav");
    let (ok, log) = run(&["render", project.to_str().unwrap(), "-o", wav.to_str().unwrap()]);
    assert!(ok, "{log}");
    let d = std::fs::read(&wav).unwrap();
    assert_eq!((&d[..4], &d[8..16]), (&b"RIFF"[..], &b"WAVEfmt "[..]));
    let u16_at = |i: usize| u16::from_le_bytes([d[i], d[i + 1]]);
    let u32_at = |i: usize| u32::from_le_bytes([d[i], d[i + 1], d[i + 2], d[i + 3]]);
    assert_eq!((u16_at(20), u16_at(22), u32_at(24), u16_at(34)), (1, 2, 48000, 24));
    assert_eq!(u32_at(40) as usize, d.len() - 44);
    let samples = (d.len() - 44) / 6;
    assert!((samples as f64 - 48000.0 * 12.0 / 25.0).abs() <= 1.0, "{samples} samples");
    // The same sound as the MP4 test hears: the tone at peak 0.4 after its fade-in.
    let [l, _] = lib.audio(wav.to_str().unwrap(), 0.3, 0.1).unwrap();
    let rms = (l.iter().map(|s| s * s).sum::<f32>() / l.len() as f32).sqrt();
    assert!((rms - 0.4 / 2f32.sqrt()).abs() < 0.01, "rms {rms}");

    // Another frame rate: the same length in seconds, at that rate; a frame halfway is the comp's frame there.
    let mp4 = dir.join("moving-50.mp4");
    let (ok, log) = run(&["render", project.to_str().unwrap(), "-o", mp4.to_str().unwrap(), "--fps", "50", "--encoder", "software"]);
    assert!(ok, "{log}");
    let src = lib.open(mp4.to_str().unwrap()).unwrap();
    let info = src.info();
    let v = info.video.as_ref().expect("a video track");
    assert_eq!((v.frame_rate.num, v.frame_rate.den), (50, 1));
    assert!((info.duration.seconds() - 12.0 / 25.0).abs() < 0.05, "duration {}", info.duration.seconds());
    let want = frame_png(&project, 7, "moving-7.png", false);
    // Comp frame 7 is file frames 14 and 15.
    let got = lib.video_frame(mp4.to_str().unwrap(), 14.5 / 50.0, want.width, want.height).unwrap();
    let r = compare(&got, &opaque(&want));
    assert!(r.ssim > 0.97, "frame 7 at 50 fps too far: {} / {}", r.delta, r.ssim);

    let (ok, log) = run(&["render", project.to_str().unwrap(), "-o", mp4.to_str().unwrap(), "--fps", "0"]);
    assert!(!ok && log.contains("--fps"), "{log}");
}

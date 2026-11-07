//! N0 spike (docs/NATIVE-PLAN.md): decode H.264 with FilmCraft's pure-Rust decoder, mosh it live, show it in
//! egui through a wgpu texture.
//!
//!   spike decode <a.mp4>                       decode every frame headless and report the speed
//!   spike mosh <a.mp4> <b.mp4> <out-dir>       headless mosh run: splice and drop keys, save PNGs, report errors
//!   spike view <a.mp4> [b.mp4] [c.mp4]         the window: K drop keys, 1/2/3 splice to a clip, R restart, Space pause

mod clip;
mod mosh;
mod view;
mod yuv;

use anyhow::{Result, anyhow, bail};
use clip::Clip;
use mosh::{Cmd, Feed, Stats};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Instant;

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let arg = |i: usize, what: &str| args.get(i).cloned().ok_or_else(|| anyhow!("missing {what}"));
    match args.first().map(String::as_str) {
        Some("decode") => decode(&arg(1, "clip")?),
        Some("mosh") => mosh_test(&arg(1, "clip a")?, &arg(2, "clip b")?, &arg(3, "out dir")?),
        Some("view") => view::run(args[1..].to_vec()),
        _ => bail!("usage: spike decode <a.mp4> | mosh <a.mp4> <b.mp4> <out-dir> | view <a.mp4> [b.mp4] [c.mp4]"),
    }
}

fn decode(path: &str) -> Result<()> {
    let t0 = Instant::now();
    let clip = Clip::open(path)?;
    let read = t0.elapsed();
    println!("{}: {}x{} at {:.3} fps, {} frames, {} keyframes (read in {:.0} ms)", clip.name, clip.width, clip.height, clip.fps, clip.aus.len(), clip.keyframes(), read.as_secs_f64() * 1e3);
    let mut dec = filmcraft_h264::Decoder::from_avcc(&clip.avcc).map_err(|e| anyhow!("{e}"))?;
    let t1 = Instant::now();
    let mut pictures = 0usize;
    for au in &clip.aus {
        pictures += dec.decode(&au.data, au.pts).map_err(|e| anyhow!("{e}"))?.len();
    }
    pictures += dec.flush().len();
    let secs = t1.elapsed().as_secs_f64();
    println!("decoded {pictures} pictures in {:.2} s: {:.0} fps on {} threads", secs, pictures as f64 / secs, dec.threads());
    Ok(())
}

/// Play A, splice B in at frame 60, then drop keyframes across two loops; save frames around each event.
fn mosh_test(a: &str, b: &str, out: &str) -> Result<()> {
    std::fs::create_dir_all(out)?;
    let clips = vec![Arc::new(Clip::open(a)?), Arc::new(Clip::open(b)?)];
    println!("A {} {}x{} ({} keyframes), B {} {}x{} ({} keyframes)", clips[0].name, clips[0].width, clips[0].height, clips[0].keyframes(), clips[1].name, clips[1].width, clips[1].height, clips[1].keyframes());
    let stats = Stats::default();
    let mut feed = Feed::new(clips.clone());
    let mut dec = feed.decoder();
    let n = clips[0].aus.len();
    // (decode step, command): splice at 60, drop keys at 120, splice back to A at 200, restart at 300.
    let script = [(60, Cmd::Splice(1)), (120, Cmd::DropKeys), (200, Cmd::Splice(0)), (300, Cmd::Restart)];
    let saves = [0usize, 59, 62, 70, 90, 119, 150, n + 5, 205, 240, 299, 305];
    let mut shown = 0usize;
    let mut errors: Vec<(usize, String)> = Vec::new();
    for step in 0..340 {
        for (at, cmd) in script {
            if at == step && feed.apply(cmd) {
                dec = feed.decoder();
            }
        }
        let (au, pts) = feed.next(&stats);
        match dec.decode(&au, pts) {
            Ok(pics) => {
                for pic in pics {
                    if saves.contains(&shown) {
                        save_png(&format!("{out}/frame-{shown:03}.png"), &pic)?;
                    }
                    shown += 1;
                }
            }
            Err(e) => errors.push((step, e.to_string())),
        }
    }
    println!("decoded {shown} pictures over 340 access units; skipped {} keyframes; {} errors", stats.skipped_keys.load(Ordering::Relaxed), errors.len());
    for (step, e) in errors.iter().take(8) {
        println!("  error at step {step}: {e}");
    }
    Ok(())
}

pub fn save_png(path: &str, pic: &filmcraft_h264::Picture) -> Result<()> {
    let rgb = yuv::to_rgb(pic);
    let file = std::io::BufWriter::new(std::fs::File::create(path)?);
    let mut enc = png::Encoder::new(file, pic.width, pic.height);
    enc.set_color(png::ColorType::Rgb);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header()?.write_image_data(&rgb)?;
    Ok(())
}

//! Where a video source's time goes during playback: decode, the conversion to RGBA, and the resize, per frame,
//! for each file given, played in order. `cargo run --release -p media --example sourcecost -- <a.mp4> [b.mp4…]`
//! (SOURCE_W / SOURCE_H: the size asked for; default 540×960).

use filmcraft_media::FrameRequest;
use filmcraft_time::Tick;
use std::time::Instant;

fn main() {
    let files: Vec<String> = std::env::args().skip(1).collect();
    let w: usize = std::env::var("SOURCE_W").ok().and_then(|v| v.parse().ok()).unwrap_or(540);
    let h: usize = std::env::var("SOURCE_H").ok().and_then(|v| v.parse().ok()).unwrap_or(960);
    let lib = media::Library::new();
    for f in &files {
        let src = lib.open(f).unwrap();
        let (mut dec, mut rgba, mut scale, mut whole) = (0.0, 0.0, 0.0, 0.0);
        let n = 96;
        for i in 0..n {
            let t = Tick::from_seconds_f64((i as f64 + 0.5) / 24.0);
            let a = Instant::now();
            let vf = src.video_frame(FrameRequest::full(t)).unwrap();
            let b = Instant::now();
            let fr = engine::Frame::from_data(vf.width as usize, vf.height as usize, vf.to_rgba8());
            let c = Instant::now();
            let _ = media::scale(&fr, w, h);
            let d = Instant::now();
            dec += (b - a).as_secs_f64();
            rgba += (c - b).as_secs_f64();
            scale += (d - c).as_secs_f64();
            let e = Instant::now();
            let _ = lib.video_frame(f, (i as f64 + 0.25) / 24.0, w, h);
            whole += e.elapsed().as_secs_f64();
        }
        let ms = |s: f64| s * 1000.0 / n as f64;
        println!("{f}: decode {:.1} ms, to RGBA {:.1} ms, resize to {w}x{h} {:.1} ms; video_frame (same frame again) {:.1} ms", ms(dec), ms(rgba), ms(scale), ms(whole));
    }
}

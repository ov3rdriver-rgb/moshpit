//! What a clip of several videos costs through the read-ahead when frames are asked for as playback asks: several
//! render threads at once, each taking the next frame, forwards and then backwards (a ping-pong clip end).
//! `cargo run --release -p media --example pingpong -- <a.mp4> [b.mp4…]` (PINGPONG_THREADS, default 12).

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Instant;

fn main() {
    let files: Vec<String> = std::env::args().skip(1).collect();
    let threads: usize = std::env::var("PINGPONG_THREADS").ok().and_then(|v| v.parse().ok()).unwrap_or(12);
    let lib = Arc::new(media::Library::new());
    // PINGPONG_SPEED: the clip's speed (2 asks for every other frame).
    let speed: i64 = std::env::var("PINGPONG_SPEED").ok().and_then(|v| v.parse().ok()).unwrap_or(1);
    let frames = 96i64 / speed;
    let phases = [
        ("forwards from cold", (0..frames / 2).map(|f| f * speed).collect::<Vec<_>>()),
        ("forwards", (frames / 2..frames + frames / 2).map(|f| f * speed).collect()),
        ("backwards", (frames..2 * frames).rev().map(|f| f * speed).collect()),
    ];
    for (name, order) in phases {
        let frames = order.len() as i64;
        let g0 = filmcraft_codecs::gop_stats();
        let next = AtomicUsize::new(0);
        let waits = std::sync::Mutex::new(vec![]);
        let t = Instant::now();
        std::thread::scope(|s| {
            for _ in 0..threads {
                s.spawn(|| loop {
                    let i = next.fetch_add(1, Ordering::SeqCst);
                    let Some(n) = order.get(i) else { break };
                    let a = Instant::now();
                    for f in &files {
                        lib.video_raw_ahead(f, *n as f64 / 24.0).unwrap();
                    }
                    waits.lock().unwrap().push(a.elapsed().as_secs_f64() * 1000.0);
                });
            }
        });
        let all = t.elapsed().as_secs_f64();
        let w = waits.into_inner().unwrap();
        let mean = w.iter().sum::<f64>() / w.len() as f64;
        let worst = w.iter().cloned().fold(0.0, f64::max);
        let g = filmcraft_codecs::gop_stats();
        println!(
            "{name}: {:.1} fps on {threads} threads, a frame's {} videos waited {mean:.0} ms (worst {worst:.0} ms); decoder: {} seeks, {} samples decoded ({:.1} ms each), {} cache hits, {} misses",
            frames as f64 / all,
            files.len(),
            g.seeks - g0.seeks,
            g.decoded - g0.decoded,
            (g.decode_ns - g0.decode_ns) as f64 / 1e6 / (g.decoded - g0.decoded).max(1) as f64,
            g.hits - g0.hits,
            g.misses - g0.misses
        );
    }
}

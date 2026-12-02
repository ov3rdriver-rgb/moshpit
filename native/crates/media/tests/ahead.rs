//! The read-ahead as playback uses it: many render threads asking for a clip's frames at once, forwards and then
//! backwards (a ping-pong clip end). Every frame is the right one, and the decoder restarts from a key frame
//! about once a stretch rather than once a frame or once a thread: twelve threads starting playback used to open
//! and decode the file twelve times over, and played backwards every frame restarted at its key frame.

use engine::Frame;
use media::export::{Effort, Encoder, Exporter, Format};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

const FRAMES: usize = 60;
const FPS: f64 = 30.0;

/// A clip whose frame i is flat grey 4·i, so a frame says which one it is.
fn clip(path: &str) {
    let (w, h) = (64, 48);
    let mut e = Exporter::create_full(Format::H264, path, w, h, FPS, None, Effort::Fast, Encoder::Software).unwrap();
    for i in 0..FRAMES {
        let v = (i * 4) as u8;
        e.write(&Frame::from_data(w, h, [v, v, v, 255].repeat(w * h))).unwrap();
    }
    e.finish().unwrap();
}

/// Which frame a decoded picture is.
fn index_of(f: &media::VideoFrame) -> usize {
    let px = f.to_rgba8();
    let mean = px.chunks_exact(4).map(|p| p[1] as f64).sum::<f64>() / (px.len() / 4) as f64;
    (mean / 4.0).round() as usize
}

/// Asks for `order`'s frames on `threads` threads at once, as playback's render threads do; returns the decoder
/// restarts it took.
fn play(lib: &Arc<media::Library>, path: &str, order: &[usize], threads: usize) -> u64 {
    let before = filmcraft_codecs::gop_stats().seeks;
    let next = AtomicUsize::new(0);
    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| {
                while let Some(&n) = order.get(next.fetch_add(1, Ordering::SeqCst)) {
                    let f = lib.video_raw_ahead(path, n as f64 / FPS).unwrap();
                    assert_eq!(index_of(&f), n, "frame {n}");
                }
            });
        }
    });
    filmcraft_codecs::gop_stats().seeks - before
}

#[test]
fn many_threads_forwards_then_backwards() {
    let dir = std::env::temp_dir().join(format!("moshpit-ahead-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("count.mp4");
    let path = path.to_str().unwrap();
    clip(path);
    let lib = Arc::new(media::Library::new());
    let forwards: Vec<usize> = (0..FRAMES).collect();
    let cold = play(&lib, path, &forwards, 12);
    assert!(cold <= 3, "starting on twelve threads restarted the decoder {cold} times");
    // Twelve threads starting with their first frames arriving last first (as they can: they start in no order)
    // is still playing forwards: it used to be taken for playing backwards.
    let lib = Arc::new(media::Library::new());
    let jumbled: Vec<usize> = (0..12).rev().chain(12..FRAMES).collect();
    let cold = play(&lib, path, &jumbled, 12);
    assert!(cold <= 3, "starting with the first frames last first restarted the decoder {cold} times");
    // Backwards from a fresh library (nothing left in the caches from the run forwards).
    let lib = Arc::new(media::Library::new());
    let backwards: Vec<usize> = (0..FRAMES).rev().collect();
    let back = play(&lib, path, &backwards, 12);
    assert!(back <= (FRAMES / 12) as u64 + 3, "{} frames backwards restarted the decoder {back} times", FRAMES);
    // Twice the speed with a ping-pong end: every other frame, up and back down, round and round.
    let p = 2 * FRAMES - 2;
    let order: Vec<usize> = (0..4 * FRAMES).map(|i| (2 * i) % p).map(|f| if f >= FRAMES { p - f } else { f }).collect();
    let lib = Arc::new(media::Library::new());
    for threads in [12, 1] {
        play(&lib, path, &order, threads);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

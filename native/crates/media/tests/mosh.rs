//! Codec datamosh: a static blue clip spliced into a red one without its keyframe keeps showing red (its
//! predicted frames carry almost nothing, so they keep the red picture), where a plain cut shows blue; a single
//! clip with its keyframes dropped renders as long as asked.

use engine::Frame;
use media::export::{Effort, Encoder, Exporter, Format};
use media::mosh::{Piece, decode_all, render};

fn clip(path: &str, rgb: [u8; 3], frames: usize) {
    let (w, h) = (64, 48);
    let mut e = Exporter::create_full(Format::H264, path, w, h, 30.0, None, Effort::Fast, Encoder::Software).unwrap();
    for i in 0..frames {
        let mut f = Frame::new(w, h);
        for p in 0..w * h {
            // A little moving stripe, so the clip has motion.
            let stripe = (p % w + i) % 16 < 2;
            let c = if stripe { [255, 255, 255] } else { rgb };
            f.data[p * 4..p * 4 + 4].copy_from_slice(&[c[0], c[1], c[2], 255]);
        }
        e.write(&f).unwrap();
    }
    e.finish().unwrap();
}

fn mean(f: &Frame) -> [f64; 3] {
    let n = (f.width * f.height) as f64;
    let mut m = [0.0; 3];
    for p in f.data.chunks(4) {
        for c in 0..3 {
            m[c] += p[c] as f64 / n;
        }
    }
    m
}

#[test]
fn a_splice_without_the_keyframe_moves_the_old_pictures() {
    let dir = std::env::temp_dir().join(format!("moshpit-mosh-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (a, b, out) = (dir.join("a.mp4"), dir.join("b.mp4"), dir.join("out.mp4"));
    let s = |p: &std::path::Path| p.to_string_lossy().into_owned();
    clip(&s(&a), [220, 20, 20], 30);
    clip(&s(&b), [20, 20, 220], 30);
    let pieces = [Piece { path: s(&a), start: 0.0, seconds: 1.0 }, Piece { path: s(&b), start: 0.0, seconds: 1.0 }];
    let (w, h) = render(&pieces, 30.0, 1920, &s(&out), &|_| {}).unwrap();
    assert_eq!((w, h), (64, 48));
    let frames = decode_all(&s(&out)).unwrap();
    assert_eq!(frames.len(), 60, "as long as both pieces");
    let early = mean(&frames[10]);
    assert!(early[0] > early[2] + 80.0, "the first piece is red: {early:?}");
    let late = mean(&frames[50]);
    assert!(late[0] > late[2] + 40.0, "the second piece's motion carries the red picture, not its own blue: {late:?}");

    // One piece, keyframes dropped: renders and stays as long as asked.
    render(&[Piece { path: s(&a), start: 0.2, seconds: 0.5 }], 30.0, 32, &s(&out), &|_| {}).unwrap();
    let frames = decode_all(&s(&out)).unwrap();
    assert_eq!(frames.len(), 15);
    assert_eq!((frames[0].width, frames[0].height), (32, 24), "scaled to the long side asked");
    let _ = std::fs::remove_dir_all(&dir);
}

//! WebM (VP9 with alpha + Opus) and GIF export: the files read back with the right size, length, colours and
//! sound (WebM through FilmCraft's Matroska, VP9 and Opus decoders; GIF through the gif crate).

use engine::Frame;
use media::export::{Exporter, Format};

fn frame(w: usize, h: usize, i: usize) -> Frame {
    let mut f = Frame::new(w, h);
    for y in 0..h {
        for x in 0..w {
            let p = (y * w + x) * 4;
            // Left half red, right half green; a moving white bar; the bottom quarter transparent.
            let bar = (x + i * 2) % 32 < 3;
            let c = if bar { [255, 255, 255] } else if x < w / 2 { [220, 30, 30] } else { [30, 200, 40] };
            let a = if y >= h * 3 / 4 { 0 } else { 255 };
            f.data[p..p + 4].copy_from_slice(&[c[0], c[1], c[2], a]);
        }
    }
    f
}

fn dir(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("moshpit-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn webm_reads_back_with_picture_and_sound() {
    let d = dir("webm");
    let out = d.join("out.webm");
    let (w, h, n) = (96, 64, 75);
    let secs = n as f64 / 30.0;
    let len = (secs * 48_000.0) as usize;
    let tone: Vec<f32> = (0..len).map(|i| (i as f32 * 440.0 * std::f32::consts::TAU / 48_000.0).sin() * 0.5).collect();
    let mut e = Exporter::create(Format::Vp9, out.to_str().unwrap(), w, h, 30.0, Some([tone.clone(), tone])).unwrap();
    for i in 0..n {
        e.write(&frame(w, h, i)).unwrap();
    }
    e.finish().unwrap();
    let bytes = std::fs::read(&out).unwrap();
    assert_eq!(&bytes[..4], &[0x1A, 0x45, 0xDF, 0xA3], "an EBML header");

    let lib = media::Library::new();
    for t in [0.0, 1.0, 2.2] {
        let f = lib.video_frame(out.to_str().unwrap(), t, w, h).unwrap();
        // The mean of each half of a row (the bar covers a tenth of it).
        let mean = |x0: usize, x1: usize| {
            let mut m = [0.0f64; 3];
            for x in x0..x1 {
                for (c, v) in m.iter_mut().enumerate() {
                    *v += f.data[(10 * w + x) * 4 + c] as f64 / (x1 - x0) as f64;
                }
            }
            m
        };
        let (l, r) = (mean(4, w / 2 - 4), mean(w / 2 + 4, w - 4));
        assert!(l[0] > 170.0 && l[1] < 90.0, "red on the left at {t}s: {l:?}");
        assert!(r[1] > 160.0 && r[0] < 90.0, "green on the right at {t}s: {r:?}");
    }
    let a = lib.audio(out.to_str().unwrap(), 0.5, 1.0).unwrap();
    let rms = (a[0].iter().map(|s| s * s).sum::<f32>() / a[0].len() as f32).sqrt();
    assert!((rms - 0.35).abs() < 0.08, "the tone comes back (rms {rms})");
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn gif_reads_back_looping_with_timing_and_transparency() {
    let d = dir("gif");
    let out = d.join("out.gif");
    let (w, h, n) = (64, 48, 12);
    let mut e = Exporter::create(Format::Gif, out.to_str().unwrap(), w, h, 30.0, None).unwrap();
    for i in 0..n {
        e.write(&frame(w, h, i)).unwrap();
    }
    e.finish().unwrap();
    let mut opts = gif::DecodeOptions::new();
    opts.set_color_output(gif::ColorOutput::RGBA);
    let mut dec = opts.read_info(std::fs::File::open(&out).unwrap()).unwrap();
    assert_eq!((dec.width(), dec.height()), (w as u16, h as u16));
    let mut count = 0;
    let mut delay = 0u32;
    while let Some(f) = dec.read_next_frame().unwrap() {
        count += 1;
        delay += f.delay as u32;
        let px = |x: usize, y: usize| &f.buffer[(y * w + x) * 4..(y * w + x) * 4 + 4];
        assert_eq!(px(5, h - 2)[3], 0, "the bottom is transparent");
        let i = count - 1;
        let x = (2..28).find(|x| (x + i * 2) % 32 >= 3 && (x + 1 + i * 2) % 32 >= 3 && (x + 31 + i * 2) % 32 >= 3).unwrap();
        let l = px(x, 5);
        assert!(l[3] == 255 && l[0] > 150 && l[1] < 90, "red on the left: {l:?}");
    }
    assert_eq!(count, n);
    // 12 frames at 30 fps: 40 hundredths of a second, the rounding carried.
    assert_eq!(delay, 40);
    assert_eq!(dec.repeat(), gif::Repeat::Infinite);
    let _ = std::fs::remove_dir_all(&d);
}

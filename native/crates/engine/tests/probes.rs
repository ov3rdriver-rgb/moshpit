//! Probes, ignored (run by hand: cargo test -p engine --test probes -- --ignored --nocapture).
//! - probe_fit_filter: which bilinear arithmetic reproduces Chrome's canvas downscale exactly (it found Skia's
//!   legacy 4-bit, truncating filter with 32.32 fixed-point stepping, now canvas::legacy_sample).
//! - crop_compare: a parity case's Rust render and reference side by side, scaled up (CASE, X, Y, W, H, S).

use engine::Frame;
use engine::io::load_png;
use std::path::PathBuf;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// Sample a w×h output from src with the canvas mapping (sx, sy, sw, sh) → (0, 0, w, h), using `filter`.
fn render(src: &Frame, sx: f64, sy: f64, sw: f64, sh: f64, w: usize, h: usize, filter: &dyn Fn(&Frame, f64, f64) -> [u8; 4]) -> Frame {
    let mut out = Frame::new(w, h);
    for y in 0..h {
        for x in 0..w {
            let u = sx + (x as f64 + 0.5) * sw / w as f64;
            let v = sy + (y as f64 + 0.5) * sh / h as f64;
            let p = filter(src, u, v);
            out.data[(y * w + x) * 4..(y * w + x) * 4 + 4].copy_from_slice(&p);
        }
    }
    out
}

fn px(src: &Frame, x: i64, y: i64) -> [u32; 4] {
    let x = x.clamp(0, src.width as i64 - 1) as usize;
    let y = y.clamp(0, src.height as i64 - 1) as usize;
    let i = (y * src.width + x) * 4;
    [src.data[i] as u32, src.data[i + 1] as u32, src.data[i + 2] as u32, src.data[i + 3] as u32]
}

fn float_bilerp(src: &Frame, u: f64, v: f64) -> [u8; 4] {
    let (x, y) = (u - 0.5, v - 0.5);
    let (x0, y0) = (x.floor(), y.floor());
    let (fx, fy) = (x - x0, y - y0);
    let (a, b, c, d) = (px(src, x0 as i64, y0 as i64), px(src, x0 as i64 + 1, y0 as i64), px(src, x0 as i64, y0 as i64 + 1), px(src, x0 as i64 + 1, y0 as i64 + 1));
    let mut o = [0u8; 4];
    for k in 0..4 {
        let t = (a[k] as f64 * (1.0 - fx) + b[k] as f64 * fx) * (1.0 - fy) + (c[k] as f64 * (1.0 - fx) + d[k] as f64 * fx) * fy;
        o[k] = (t + 0.5).floor() as u8;
    }
    o
}

/// Skia's legacy SkBitmapProcState filter: 16.16 fixed coordinates, `bits` of subpixel weight, truncating.
fn fixed_bilerp(bits: u32) -> impl Fn(&Frame, f64, f64) -> [u8; 4] {
    move |src, u, v| {
        let fx = ((u - 0.5) * 65536.0).floor() as i64;
        let fy = ((v - 0.5) * 65536.0).floor() as i64;
        let (x0, y0) = (fx >> 16, fy >> 16);
        let sub = 16 - bits;
        let (wx, wy) = (((fx >> sub) & ((1 << bits) - 1)) as u32, ((fy >> sub) & ((1 << bits) - 1)) as u32);
        let one = 1u32 << bits;
        let (a, b, c, d) = (px(src, x0, y0), px(src, x0 + 1, y0), px(src, x0, y0 + 1), px(src, x0 + 1, y0 + 1));
        let mut o = [0u8; 4];
        for k in 0..4 {
            let t = a[k] * (one - wx) * (one - wy) + b[k] * wx * (one - wy) + c[k] * (one - wx) * wy + d[k] * wx * wy;
            o[k] = (t >> (2 * bits)) as u8;
        }
        o
    }
}

/// Like fixed_bilerp but rounding.
fn fixed_bilerp_round(bits: u32) -> impl Fn(&Frame, f64, f64) -> [u8; 4] {
    move |src, u, v| {
        let fx = ((u - 0.5) * 65536.0).floor() as i64;
        let fy = ((v - 0.5) * 65536.0).floor() as i64;
        let (x0, y0) = (fx >> 16, fy >> 16);
        let sub = 16 - bits;
        let (wx, wy) = (((fx >> sub) & ((1 << bits) - 1)) as u32, ((fy >> sub) & ((1 << bits) - 1)) as u32);
        let one = 1u32 << bits;
        let (a, b, c, d) = (px(src, x0, y0), px(src, x0 + 1, y0), px(src, x0, y0 + 1), px(src, x0 + 1, y0 + 1));
        let mut o = [0u8; 4];
        for k in 0..4 {
            let t = a[k] * (one - wx) * (one - wy) + b[k] * wx * (one - wy) + c[k] * (one - wx) * wy + d[k] * wx * wy;
            o[k] = ((t + (1 << (2 * bits - 1))) >> (2 * bits)) as u8;
        }
        o
    }
}

/// Float weights quantized per axis to 8 bits, lerp in x then y each rounded to 8 bits (a lowp style).
fn lowp_bilerp(src: &Frame, u: f64, v: f64) -> [u8; 4] {
    let (x, y) = (u - 0.5, v - 0.5);
    let (x0, y0) = (x.floor(), y.floor());
    let (fx, fy) = (((x - x0) * 256.0).round() as u32, ((y - y0) * 256.0).round() as u32);
    let (a, b, c, d) = (px(src, x0 as i64, y0 as i64), px(src, x0 as i64 + 1, y0 as i64), px(src, x0 as i64, y0 as i64 + 1), px(src, x0 as i64 + 1, y0 as i64 + 1));
    let mut o = [0u8; 4];
    for k in 0..4 {
        let top = (a[k] * (256 - fx) + b[k] * fx + 128) >> 8;
        let bot = (c[k] * (256 - fx) + d[k] * fx + 128) >> 8;
        o[k] = ((top * (256 - fy) + bot * fy + 128) >> 8) as u8;
    }
    o
}

/// Skia SkBitmapProcState: f32 inverse matrix, 32.32 fractional x stepping, 16.16 y, 4-bit truncated weights.
fn skia_render(src: &Frame, sx: f64, sy: f64, sw: f64, sh: f64, w: usize, h: usize) -> Frame {
    let mut out = Frame::new(w, h);
    let (isx, isy) = ((sw / w as f64) as f32, (sh / h as f64) as f32);
    let (tx, ty) = (sx as f32, sy as f32);
    let maxx = src.width as i64 - 1;
    let maxy = src.height as i64 - 1;
    let dx = (isx as f64 * 4294967296.0) as i64;
    for y in 0..h {
        let ptx = 0.5f32 * isx + tx;
        let pty = (y as f32 + 0.5) * isy + ty;
        let mut fx = (ptx as f64 * 4294967296.0) as i64 - (0x8000i64 << 16);
        let fy = (pty as f64 * 65536.0) as i64 - 0x8000;
        let y0 = (fy >> 16).clamp(0, maxy);
        let y1 = ((fy + 0x10000) >> 16).clamp(0, maxy);
        let wy = ((fy >> 12) & 0xF) as u32;
        for x in 0..w {
            let f = fx >> 16;
            let x0 = (f >> 16).clamp(0, maxx);
            let x1 = ((f + 0x10000) >> 16).clamp(0, maxx);
            let wx = ((f >> 12) & 0xF) as u32;
            let (a, b, c, d) = (px(src, x0, y0), px(src, x1, y0), px(src, x0, y1), px(src, x1, y1));
            for k in 0..4 {
                let v = a[k] * (16 - wx) * (16 - wy) + b[k] * wx * (16 - wy) + c[k] * (16 - wx) * wy + d[k] * wx * wy;
                out.data[(y * w + x) * 4 + k] = (v >> 8) as u8;
            }
            fx += dx;
        }
    }
    out
}

fn score(name: &str, a: &Frame, b: &Frame) {
    let mut hist = [0usize; 4];
    for i in 0..a.len() {
        let d = (0..3).map(|c| (a.data[i * 4 + c] as i32 - b.data[i * 4 + c] as i32).abs()).max().unwrap();
        hist[(d as usize).min(3)] += 1;
    }
    println!("{name:<24} exact {:>6}  ±1 {:>6}  ±2 {:>5}  more {:>5}", hist[0], hist[1], hist[2], hist[3]);
}

#[test]
#[ignore]
fn probe_fit_filter() {
    let src = load_png(root().join("../../../packages/engine/test/goldens/sources/src0.png")).unwrap();
    for (name, reference) in [
        ("oracle 307x384", load_png(root().join("tests/oracle/fx-color.png")).unwrap()),
        ("golden 410x512", load_png(root().join("../../../packages/engine/test/goldens/base-single.png")).unwrap()),
    ] {
        let (w, h) = (reference.width, reference.height);
        let (fw, fh) = (src.width as f64, src.height as f64);
        let sc = (w as f64 / fw).max(h as f64 / fh);
        let (cw, ch) = (w as f64 / sc, h as f64 / sc);
        let (sx, sy) = ((fw - cw) / 2.0, (fh - ch) / 2.0);
        println!("{name}: sc {sc} src rect {sx} {sy} {cw} {ch}");
        score("float", &render(&src, sx, sy, cw, ch, w, h, &float_bilerp), &reference);
        for bits in [4, 6, 8] {
            score(&format!("fixed{bits} trunc"), &render(&src, sx, sy, cw, ch, w, h, &fixed_bilerp(bits)), &reference);
            score(&format!("fixed{bits} round"), &render(&src, sx, sy, cw, ch, w, h, &fixed_bilerp_round(bits)), &reference);
        }
        score("skia stepping", &skia_render(&src, sx, sy, cw, ch, w, h), &reference);
        score("lowp8", &render(&src, sx, sy, cw, ch, w, h, &lowp_bilerp), &reference);
        let ours = engine::pipeline::fit_sources(&[src.clone()], w, h, &engine::params::Params(engine::params::defaults(engine::basemix::base_params())));
        score("engine now", &ours[0].frame, &reference);
    }
}

/// Debug aid: a crop of a parity case's Rust render and reference side by side, scaled up (CASE, X, Y, W, H).
#[test]
#[ignore]
fn crop_compare() {
    let id = std::env::var("CASE").unwrap();
    let g = |k: &str, d: usize| std::env::var(k).ok().and_then(|v| v.parse().ok()).unwrap_or(d);
    let (x0, y0, cw, chh, s) = (g("X", 0), g("Y", 0), g("W", 40), g("H", 30), g("S", 8));
    let dir = root().join("../../target/parity");
    let a = load_png(dir.join(format!("{id}.rust.png"))).unwrap();
    let b = load_png(dir.join(format!("{id}.ref.png"))).unwrap();
    let mut out = Frame::new(cw * s * 2 + s, chh * s);
    for (k, f) in [&a, &b].iter().enumerate() {
        for y in 0..chh * s {
            for x in 0..cw * s {
                let (sx, sy) = (x0 + x / s, y0 + y / s);
                let i = (sy * f.width + sx) * 4;
                let o = (y * out.width + x + k * (cw * s + s)) * 4;
                out.data[o..o + 4].copy_from_slice(&f.data[i..i + 4]);
                out.data[o + 3] = 255;
            }
        }
    }
    engine::io::save_png(dir.join(format!("{id}.crop.png")), &out).unwrap();
}
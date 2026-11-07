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
/// Rotated and scaled draws, opaque and at a global alpha, against Chrome (packages/engine/oracle/probe.oracle.ts
/// writes target/probe). Reports interior and edge pixels apart.
#[test]
#[ignore]
fn probe_rotated_draws() {
    use engine::canvas::Canvas;
    let dir = root().join("../../target/probe");
    let (w, h) = (96usize, 72usize);
    let mut d = vec![0u8; w * h * 4];
    for y in 0..h {
        for x in 0..w {
            let j = (y * w + x) * 4;
            d[j] = ((x * 7 + y * 3) & 255) as u8;
            d[j + 1] = ((x * y) & 255) as u8;
            d[j + 2] = (((x ^ y) * 5) & 255) as u8;
            d[j + 3] = 255;
        }
    }
    let src = Canvas::from_frame(&Frame::from_data(w, h, d));
    for (name, rot, s, alpha) in [("rot5", 5.0, 1.0, 1.0), ("rot5-a95", 5.0, 1.0, 0.95), ("rot5-z106", 5.0, 1.06, 1.0), ("rot5-z106-a95", 5.0, 1.06, 0.95), ("z106-a95", 0.0, 1.06, 0.95), ("rot30", 30.0, 1.0, 1.0)] {
        let mut c = Canvas::new(w, h);
        {
            let mut x = c.ctx();
            x.set_fill("#204060");
            x.fill_rect(0.0, 0.0, w as f64, h as f64);
            x.translate(w as f64 / 2.0, h as f64 / 2.0);
            x.rotate(f64::to_radians(rot));
            x.scale(s, s);
            x.set_alpha(alpha);
            x.draw_image(&src.pix, -(w as f64) / 2.0, -(h as f64) / 2.0);
        }
        let ours = c.to_frame();
        let want = load_png(dir.join(format!("{name}.png"))).unwrap();
        let bg = [0x20u8, 0x40, 0x60];
        let (mut n_in, mut d_in, mut max_in, mut n_bad_in, mut n_edge, mut d_edge) = (0, 0u64, 0u8, 0, 0, 0u64);
        let mut signed = 0i64;
        let mut hist = [0usize; 8];
        for i in (0..ours.data.len()).step_by(4) {
            let (x, y) = ((i / 4) % w, (i / 4) / w);
            // An edge pixel: a neighbour shows the background in Chrome's output while this one doesn't, or the reverse.
            let is_bg = |xx: i64, yy: i64| {
                if xx < 0 || yy < 0 || xx >= w as i64 || yy >= h as i64 { return true; }
                let j = (yy as usize * w + xx as usize) * 4;
                want.data[j..j + 3] == bg
            };
            let edge = (-1..=1).flat_map(|a| (-1..=1).map(move |b| (a, b))).any(|(a, b)| is_bg(x as i64 + a, y as i64 + b) != is_bg(x as i64, y as i64));
            let dd: Vec<u8> = (0..3).map(|k| ours.data[i + k].abs_diff(want.data[i + k])).collect();
            let m = *dd.iter().max().unwrap();
            let s: u64 = dd.iter().map(|v| *v as u64).sum();
            if edge { n_edge += 1; d_edge += s; } else {
                n_in += 1; d_in += s; max_in = max_in.max(m);
                if m > 0 { n_bad_in += 1; }
                signed += (0..3).map(|k| ours.data[i + k] as i64 - want.data[i + k] as i64).sum::<i64>();
                hist[(m as usize).min(7)] += 1;
            }
        }
        println!("{name:14} signed {:+.3} interior: {n_bad_in}/{n_in} differ, mean {:.3}, max {max_in}, hist {hist:?} | edge: mean {:.2} over {n_edge}", signed as f64 / (3 * n_in) as f64, d_in as f64 / (3 * n_in) as f64, d_edge as f64 / (3 * n_edge.max(1)) as f64);
    }
}

/// Candidate samplers for rotated draws, scored on the interior of Chrome's rot5 / rot30 probes.
#[test]
#[ignore]
fn probe_rotated_samplers() {
    let dir = root().join("../../target/probe");
    let (w, h) = (96usize, 72usize);
    let mut d = vec![0u8; w * h * 4];
    for y in 0..h {
        for x in 0..w {
            let j = (y * w + x) * 4;
            d[j] = ((x * 7 + y * 3) & 255) as u8;
            d[j + 1] = ((x * y) & 255) as u8;
            d[j + 2] = (((x ^ y) * 5) & 255) as u8;
            d[j + 3] = 255;
        }
    }
    let src = Frame::from_data(w, h, d);
    let get = |x: i64, y: i64| -> [f32; 3] {
        let (x, y) = (x.clamp(0, w as i64 - 1) as usize, y.clamp(0, h as i64 - 1) as usize);
        let j = (y * w + x) * 4;
        [src.data[j] as f32, src.data[j + 1] as f32, src.data[j + 2] as f32]
    };
    for (name, rot) in [("rot5", 5.0f64), ("rot30", 30.0)] {
        let want = load_png(dir.join(format!("{name}.png"))).unwrap();
        let (s, c) = (rot.to_radians().sin() as f32, rot.to_radians().cos() as f32);
        // Device → source: rotate back about the centre.
        let inv = |x: f32, y: f32| {
            let (dx, dy) = (x - 48.0, y - 36.0);
            (c * dx + s * dy + 48.0, -s * dx + c * dy + 36.0)
        };
        let candidates: Vec<(&str, Box<dyn Fn(f32, f32) -> [u8; 3]>)> = vec![
            ("float, round", Box::new(|u: f32, v: f32| {
                let (u, v) = (u - 0.5, v - 0.5);
                let (x0, y0) = (u.floor(), v.floor());
                let (fx, fy) = (u - x0, v - y0);
                let (a, b, cc, dd) = (get(x0 as i64, y0 as i64), get(x0 as i64 + 1, y0 as i64), get(x0 as i64, y0 as i64 + 1), get(x0 as i64 + 1, y0 as i64 + 1));
                std::array::from_fn(|k| ((a[k] * (1.0 - fx) + b[k] * fx) * (1.0 - fy) + (cc[k] * (1.0 - fx) + dd[k] * fx) * fy).round() as u8)
            })),
            ("float, trunc", Box::new(|u: f32, v: f32| {
                let (u, v) = (u - 0.5, v - 0.5);
                let (x0, y0) = (u.floor(), v.floor());
                let (fx, fy) = (u - x0, v - y0);
                let (a, b, cc, dd) = (get(x0 as i64, y0 as i64), get(x0 as i64 + 1, y0 as i64), get(x0 as i64, y0 as i64 + 1), get(x0 as i64 + 1, y0 as i64 + 1));
                std::array::from_fn(|k| ((a[k] * (1.0 - fx) + b[k] * fx) * (1.0 - fy) + (cc[k] * (1.0 - fx) + dd[k] * fx) * fy) as u8)
            })),
            ("4-bit per pixel", Box::new(|u: f32, v: f32| {
                let (u, v) = (u - 0.5, v - 0.5);
                let (x0, y0) = (u.floor(), v.floor());
                let (wx, wy) = (((u - x0) * 16.0) as u32, ((v - y0) * 16.0) as u32);
                let (a, b, cc, dd) = (get(x0 as i64, y0 as i64), get(x0 as i64 + 1, y0 as i64), get(x0 as i64, y0 as i64 + 1), get(x0 as i64 + 1, y0 as i64 + 1));
                std::array::from_fn(|k| ((a[k] as u32 * (16 - wx) * (16 - wy) + b[k] as u32 * wx * (16 - wy) + cc[k] as u32 * (16 - wx) * wy + dd[k] as u32 * wx * wy) >> 8) as u8)
            })),
            ("8-bit weights lowp", Box::new(|u: f32, v: f32| {
                let (u, v) = (u - 0.5, v - 0.5);
                let (x0, y0) = (u.floor(), v.floor());
                let (wx, wy) = (((u - x0) * 256.0).round() as u32, ((v - y0) * 256.0).round() as u32);
                let (a, b, cc, dd) = (get(x0 as i64, y0 as i64), get(x0 as i64 + 1, y0 as i64), get(x0 as i64, y0 as i64 + 1), get(x0 as i64 + 1, y0 as i64 + 1));
                std::array::from_fn(|k| {
                    let top = a[k] as u32 * (256 - wx) + b[k] as u32 * wx;
                    let bot = cc[k] as u32 * (256 - wx) + dd[k] as u32 * wx;
                    ((top * (256 - wy) + bot * wy + 32768) >> 16) as u8
                })
            })),
            ("nearest", Box::new(|u: f32, v: f32| {
                let p = get(u.floor() as i64, v.floor() as i64);
                [p[0] as u8, p[1] as u8, p[2] as u8]
            })),
        ];
        for (cname, f) in &candidates {
            let (mut n, mut exact, mut sum, mut mx) = (0, 0, 0u64, 0u8);
            for y in 3..h - 3 {
                for x in 3..w - 3 {
                    let (u, v) = inv(x as f32 + 0.5, y as f32 + 0.5);
                    if u < 2.0 || v < 2.0 || u > w as f32 - 2.0 || v > h as f32 - 2.0 {
                        continue;
                    }
                    let p = f(u, v);
                    let j = (y * w + x) * 4;
                    let dd: Vec<u8> = (0..3).map(|k| p[k].abs_diff(want.data[j + k])).collect();
                    n += 1;
                    if dd.iter().all(|v| *v == 0) {
                        exact += 1;
                    }
                    sum += dd.iter().map(|v| *v as u64).sum::<u64>();
                    mx = mx.max(*dd.iter().max().unwrap());
                }
            }
            println!("{name:6} {cname:20} exact {exact}/{n}  mean {:.3}  max {mx}", sum as f64 / (3 * n) as f64);
        }
    }
}

/// Which blend turns the (exact) opaque rotated sample into Chrome's output at globalAlpha 0.95 over #204060.
#[test]
#[ignore]
fn probe_alpha_blend() {
    let dir = root().join("../../target/probe");
    let (w, h) = (96usize, 72usize);
    let opaque = load_png(dir.join("rot5.png")).unwrap();
    let want = load_png(dir.join("rot5-a95.png")).unwrap();
    let bg = [0x20u32, 0x40, 0x60];
    let div255 = |v: u32| (v + 255) >> 8;
    let cands: Vec<(&str, Box<dyn Fn(u32, u32) -> u32>)> = vec![
        ("float round", Box::new(|s, d| ((s as f32 / 255.0 * 0.95 + d as f32 / 255.0 * (1.0 - 0.95)) * 255.0).round_ties_even() as u32)),
        ("float mad", Box::new(|s, d| { let (s, d) = (s as f32 / 255.0 * 0.95f32, d as f32 / 255.0); (d.mul_add(1.0 - 0.95f32, s) * 255.0).round_ties_even() as u32 })),
        ("lowp a242", Box::new(move |s, d| { let s2 = div255(s * 242); s2 + div255(d * (255 - 242)) })),
        ("legacy a243", Box::new(|s, d| { let s2 = (s * 243) >> 8; s2 + ((d * (256 - 243)) >> 8) })),
        ("exact 242", Box::new(|s, d| (s * 242 + d * 13 + 127) / 255)),
        ("s242 + d12 up", Box::new(|s, d| ((s * 242 + 255) >> 8) + ((d * 12 + 255) >> 8))),
        ("s242 + d13 up", Box::new(|s, d| ((s * 242 + 255) >> 8) + ((d * 13 + 255) >> 8))),
        ("s242 + d(256-243)", Box::new(|s, d| ((s * 242 + 255) >> 8) + ((d * 13) >> 8))),
        ("legacy scale 242", Box::new(|s, d| { let s2 = (s * 242) >> 8; s2 + ((d * (256 - 242 + 1)) >> 8) })),
        ("srcover premul a then", Box::new(|s, d| { let sa = (255 * 243) >> 8; let s2 = (s * 243) >> 8; s2 + ((d * (256 - sa)) >> 8) })),
    ];
    for (name, f) in &cands {
        let (mut n, mut exact) = (0, 0);
        for y in 6..h - 6 {
            for x in 6..w - 6 {
                let j = (y * w + x) * 4;
                if opaque.data[j..j + 3] == [0x20, 0x40, 0x60] {
                    continue;
                }
                n += 1;
                if (0..3).all(|k| f(opaque.data[j + k] as u32, bg[k]) == want.data[j + k] as u32) {
                    exact += 1;
                }
            }
        }
        println!("{name:22} exact {exact}/{n}");
    }
}

/// Is Chrome's alpha output a function of the 8-bit opaque sample (per channel)? Counts conflicting groups.
#[test]
#[ignore]
fn probe_alpha_determinism() {
    let dir = root().join("../../target/probe");
    let (w, h) = (96usize, 72usize);
    let opaque = load_png(dir.join("rot5.png")).unwrap();
    let want = load_png(dir.join("rot5-a95.png")).unwrap();
    for k in 0..3 {
        let mut seen: std::collections::BTreeMap<u8, std::collections::BTreeMap<u8, usize>> = Default::default();
        for y in 6..h - 6 {
            for x in 6..w - 6 {
                let j = (y * w + x) * 4;
                if opaque.data[j..j + 3] == [0x20, 0x40, 0x60] {
                    continue;
                }
                *seen.entry(opaque.data[j + k]).or_default().entry(want.data[j + k]).or_default() += 1;
            }
        }
        let conflicts: Vec<String> = seen.iter().filter(|(_, m)| m.len() > 1).take(6).map(|(s, m)| format!("{s}->{m:?}")).collect();
        println!("channel {k}: {} values, {} ambiguous; e.g. {}", seen.len(), seen.values().filter(|m| m.len() > 1).count(), conflicts.join("  "));
        let pairs: Vec<String> = seen.iter().filter(|(s, _)| **s % 16 == 0 || **s > 250 || **s < 4).map(|(s, m)| format!("{s}:{}", m.keys().next().unwrap())).collect();
        println!("  {}", pairs.join(" "));
    }
}

/// Fit, per global alpha, the integer blend of Chrome's turned draws: out = ((S·A + r1) >> 8) + ((D·K + r2) >> 8).
#[test]
#[ignore]
fn probe_alpha_fit() {
    let dir = root().join("../../target/probe");
    let (w, h) = (96usize, 72usize);
    let opaque = load_png(dir.join("rot5.png")).unwrap();
    let bg = [0x20u32, 0x40, 0x60];
    for (name, alpha) in [("rot5-a10", 0.1), ("rot5-a30", 0.3), ("rot5-a50", 0.5), ("rot5-a80", 0.8), ("rot5-a95", 0.95), ("rot5-a99", 0.99)] {
        let want = load_png(dir.join(format!("{name}.png"))).unwrap();
        let mut px = Vec::new();
        for y in 6..h - 6 {
            for x in 6..w - 6 {
                let j = (y * w + x) * 4;
                if opaque.data[j..j + 3] == [0x20, 0x40, 0x60] {
                    continue;
                }
                for k in 0..3 {
                    px.push((opaque.data[j + k] as u32, bg[k], want.data[j + k] as u32));
                }
            }
        }
        let mut best = (0, 0, 0, 0, 0);
        for a in 0..=256u32 {
            for r1 in [0u32, 128, 255] {
                // The colour part alone must leave a remainder that only depends on D.
                let mut rem: std::collections::BTreeMap<u32, std::collections::BTreeSet<i64>> = Default::default();
                for (s, d, c) in &px {
                    rem.entry(*d).or_default().insert(*c as i64 - ((s * a + r1) >> 8) as i64);
                }
                if rem.values().all(|v| v.len() == 1) {
                    let r: Vec<(u32, i64)> = rem.iter().map(|(d, v)| (*d, *v.iter().next().unwrap())).collect();
                    best = (a, r1, r[0].1 as u32, r[1].1 as u32, r[2].1 as u32);
                    println!("{name}: alpha {alpha} (×255 = {:.2}): colour (S·{a} + {r1}) >> 8, background parts {:?}", alpha * 255.0, r);
                }
            }
        }
        let _ = best;
    }
}

/// Whole blend models for turned draws at a global alpha, scored over every alpha probe.
#[test]
#[ignore]
fn probe_alpha_models() {
    let dir = root().join("../../target/probe");
    let (w, h) = (96usize, 72usize);
    let opaque = load_png(dir.join("rot5.png")).unwrap();
    let bg = [0x20u32, 0x40, 0x60];
    let d255 = |v: u32| (v + 255) >> 8;
    let models: Vec<(&str, Box<dyn Fn(u32, u32, f64) -> u32>)> = vec![
        ("lowp srcover", Box::new(move |s, d, a| { let a8 = (a * 255.0 + 0.5) as u32; let sa = d255(255 * a8); d255(s * a8) + d255(d * (255 - sa)) })),
        ("float a8", Box::new(|s, d, a| { let a8 = (a * 255.0 + 0.5).floor(); ((s as f64 * a8 + d as f64 * (255.0 - a8)) / 255.0).round() as u32 })),
        ("float a", Box::new(|s, d, a| (s as f64 * a + d as f64 * (1.0 - a)).round() as u32)),
        ("f32 lerp a8", Box::new(|s, d, a| { let a8 = ((a * 255.0 + 0.5).floor() / 255.0) as f32; let (s, d) = (s as f32 / 255.0, d as f32 / 255.0); (((s - d) * a8 + d) * 255.0).round_ties_even() as u32 })),
        ("lowp lerp", Box::new(move |s, d, a| { let a8 = (a * 255.0 + 0.5) as u32; d255(d * (255 - a8) + s * a8) })),
        ("lowp scale then lerp-ish", Box::new(move |s, d, a| { let a8 = (a * 255.0 + 0.5) as u32; d255(s * a8) + d255(d * (256 - a8)) - (d * (256 - a8) > 0) as u32 * 0 })),
        ("u16 premul srcover 256", Box::new(move |s, d, a| { let a8 = (a * 255.0 + 0.5) as u32; let s2 = d255(s * a8); let sa = d255(255 * a8); s2 + ((d * (256 - sa) + 128) >> 8) - 0 })),
    ];
    for (mname, f) in &models {
        let mut row = String::new();
        for (name, alpha) in [("rot5-a10", 0.1), ("rot5-a30", 0.3), ("rot5-a50", 0.5), ("rot5-a80", 0.8), ("rot5-a95", 0.95), ("rot5-a99", 0.99)] {
            let want = load_png(dir.join(format!("{name}.png"))).unwrap();
            let (mut n, mut ok) = (0, 0);
            for y in 6..h - 6 {
                for x in 6..w - 6 {
                    let j = (y * w + x) * 4;
                    if opaque.data[j..j + 3] == [0x20, 0x40, 0x60] {
                        continue;
                    }
                    for k in 0..3 {
                        n += 1;
                        if f(opaque.data[j + k] as u32, bg[k], alpha) == want.data[j + k] as u32 {
                            ok += 1;
                        }
                    }
                }
            }
            row += &format!(" {:5.1}%", 100.0 * ok as f64 / n as f64);
        }
        println!("{mname:26}{row}");
    }
}

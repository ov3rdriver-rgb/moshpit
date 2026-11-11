//! Image modes (native only, not in the TypeScript engine): whole-picture transformations to start a look from.
//! Droste (an endless zoom into itself), Shatter (broken glass), Halftone (print dots), Threshold (two colours),
//! VHS (tape), Coral (reaction-diffusion grown from the picture), Tiles, Twist, Fly eye (a hex lens array) and
//! 3D wrap (the picture on a sphere, a cylinder or a tunnel).
//!
//! Size settings are authored at 1024 px on the long side (× ctx.k), randomness comes from ctx.rng only, and every
//! one keeps the picture's alpha except where its "behind" setting is "clear".

use crate::effect::{Ctx, EffectDef};
use crate::effects::look::box_blur;
use crate::frame::{Frame, u8c};
use crate::params::{Params, boolean, color, enum_p, num};
use crate::util::{clamp, hex2rgb};
use rayon::prelude::*;
use std::f64::consts::PI;

/// How a sample outside the picture is read.
#[derive(Clone, Copy, PartialEq)]
enum Edge {
    Clamp,
    Wrap,
    Clear,
}

/// Bilinear sample at pixel coordinates (pixel centres at +0.5), 0–255 per channel.
fn sample(f: &Frame, x: f64, y: f64, e: Edge) -> [f64; 4] {
    let (w, h) = (f.width as i64, f.height as i64);
    let (fx, fy) = (x - 0.5, y - 0.5);
    if e == Edge::Clear && (fx < -1.0 || fy < -1.0 || fx > w as f64 || fy > h as f64) {
        return [0.0; 4];
    }
    let (x0, y0) = (fx.floor(), fy.floor());
    let (tx, ty) = (fx - x0, fy - y0);
    let at = |xi: i64, yi: i64| -> [f64; 4] {
        let (xi, yi) = match e {
            Edge::Wrap => (xi.rem_euclid(w), yi.rem_euclid(h)),
            Edge::Clamp => (xi.clamp(0, w - 1), yi.clamp(0, h - 1)),
            Edge::Clear => {
                if xi < 0 || yi < 0 || xi >= w || yi >= h {
                    return [0.0; 4];
                }
                (xi, yi)
            }
        };
        let i = (yi * w + xi) as usize * 4;
        [f.data[i] as f64, f.data[i + 1] as f64, f.data[i + 2] as f64, f.data[i + 3] as f64]
    };
    let (x0, y0) = (x0 as i64, y0 as i64);
    let (a, b, c, d) = (at(x0, y0), at(x0 + 1, y0), at(x0, y0 + 1), at(x0 + 1, y0 + 1));
    let mut o = [0.0; 4];
    for k in 0..4 {
        let top = a[k] + (b[k] - a[k]) * tx;
        let bot = c[k] + (d[k] - c[k]) * tx;
        o[k] = top + (bot - top) * ty;
    }
    o
}

fn px(f: &Frame, x: usize, y: usize) -> [f64; 4] {
    let i = (y * f.width + x) * 4;
    [f.data[i] as f64, f.data[i + 1] as f64, f.data[i + 2] as f64, f.data[i + 3] as f64]
}

/// A new frame, every pixel from `f(x, y)`, rows in parallel.
fn map(w: usize, h: usize, f: impl Fn(usize, usize) -> [f64; 4] + Sync) -> Frame {
    let mut out = vec![0u8; w * h * 4];
    out.par_chunks_mut(w * 4).enumerate().for_each(|(y, row)| {
        for x in 0..w {
            let c = f(x, y);
            for k in 0..4 {
                row[x * 4 + k] = u8c(c[k]);
            }
        }
    });
    Frame::from_data(w, h, out)
}

fn mix(a: [f64; 4], b: [f64; 4], t: f64) -> [f64; 4] {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t, a[3] + (b[3] - a[3]) * t]
}

fn smooth(e0: f64, e1: f64, x: f64) -> f64 {
    if e0 == e1 {
        return if x < e0 { 0.0 } else { 1.0 };
    }
    let t = clamp((x - e0) / (e1 - e0), 0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn luma(c: &[f64; 4]) -> f64 {
    (0.299 * c[0] + 0.587 * c[1] + 0.114 * c[2]) / 255.0
}

/// A repeatable 0–1 value for integer coordinates and a seed.
fn hash(a: i64, b: i64, seed: u32) -> f64 {
    let mut h = (a as u32).wrapping_mul(0x9e3779b1) ^ (b as u32).wrapping_mul(0x85ebca77) ^ seed.wrapping_mul(0xc2b2ae3d);
    h ^= h >> 16;
    h = h.wrapping_mul(0x7feb352d);
    h ^= h >> 15;
    h = h.wrapping_mul(0x846ca68b);
    h ^= h >> 16;
    h as f64 / 4294967296.0
}

fn seed(c: &mut Ctx) -> u32 {
    (c.rng() * 4294967296.0) as u32
}

fn rgb(hex: &str, a: f64) -> [f64; 4] {
    let [r, g, b] = hex2rgb(hex);
    [r, g, b, a]
}

fn rot(x: f64, y: f64, a: f64) -> (f64, f64) {
    let (s, c) = a.sin_cos();
    (x * c - y * s, x * s + y * c)
}

/// The picture inside itself, for ever: each level is the whole frame scaled by Scale. Zoom 0 → 1 travels one
/// level in (it loops, so a saw LFO zooms without end); Spin turns each level against the last.
fn droste(img: Frame, p: &Params, _: &mut Ctx) -> Frame {
    let (w, h) = (img.width, img.height);
    let (s, zoom, spin) = (p.num("scale"), p.num("zoom"), p.num("spin").to_radians());
    let (cx, cy) = (w as f64 * (0.5 + p.num("cx")), h as f64 * (0.5 + p.num("cy")));
    let (hw, hh) = (w as f64 / 2.0, h as f64 / 2.0);
    let ls = s.ln();
    map(w, h, |x, y| {
        let (dx, dy) = (x as f64 + 0.5 - cx, y as f64 + 0.5 - cy);
        let r = (dx.abs() / hw).max(dy.abs() / hh);
        if r < 1e-9 {
            return sample(&img, cx, cy, Edge::Clamp);
        }
        let t = r.ln() / ls + zoom;
        let level = t.floor();
        let f = s.powf(t - level) / r;
        let (ox, oy) = rot(dx * f, dy * f, spin * (level - zoom));
        sample(&img, cx + ox, cy + oy, Edge::Clamp)
    })
}

/// Broken glass: the picture cut into Pieces (jittered cells), each pushed (Spread) and turned (Spin) a random
/// way, with cracks between them.
fn shatter(img: Frame, p: &Params, c: &mut Ctx) -> Frame {
    let (w, h) = (img.width, img.height);
    let n = p.num("pieces").max(1.0);
    let gx = ((n * w as f64 / h as f64).sqrt().round() as usize).max(1);
    let gy = ((n / gx as f64).round() as usize).max(1);
    let (cw, ch) = (w as f64 / gx as f64, h as f64 / gy as f64);
    let long = w.max(h) as f64;
    let (spread, spin) = (p.num("amount"), p.num("spin"));
    // Per cell: the seed point, the push and the turn.
    let cells: Vec<[f64; 5]> = (0..gx * gy)
        .map(|i| {
            let (ix, iy) = ((i % gx) as f64, (i / gx) as f64);
            let sx = (ix + 0.15 + 0.7 * c.rng()) * cw;
            let sy = (iy + 0.15 + 0.7 * c.rng()) * ch;
            let (a, m) = (c.rng() * 2.0 * PI, c.rng());
            let t = (c.rng() - 0.5) * 2.0;
            [sx, sy, a.cos() * m * spread * 0.12 * long, a.sin() * m * spread * 0.12 * long, t * spin * 0.6]
        })
        .collect();
    let crack = p.num("crack") * c.k;
    let line = rgb(p.str("line"), 255.0);
    map(w, h, |x, y| {
        let (fx, fy) = (x as f64 + 0.5, y as f64 + 0.5);
        let (ix, iy) = ((fx / cw) as i64, (fy / ch) as i64);
        let (mut b1, mut d1, mut b2, mut d2) = (0usize, f64::MAX, 0usize, f64::MAX);
        for jy in iy - 1..=iy + 1 {
            for jx in ix - 1..=ix + 1 {
                if jx < 0 || jy < 0 || jx >= gx as i64 || jy >= gy as i64 {
                    continue;
                }
                let k = jy as usize * gx + jx as usize;
                let d = (cells[k][0] - fx).powi(2) + (cells[k][1] - fy).powi(2);
                if d < d1 {
                    (b2, d2, b1, d1) = (b1, d1, k, d);
                } else if d < d2 {
                    (b2, d2) = (k, d);
                }
            }
        }
        let k = &cells[b1];
        let (ox, oy) = rot(fx - k[0] - k[2], fy - k[1] - k[3], -k[4]);
        let mut out = sample(&img, k[0] + ox, k[1] + oy, Edge::Clamp);
        out[3] = px(&img, x, y)[3];
        if crack > 0.0 && d2 < f64::MAX {
            let o = &cells[b2];
            let gap = (d2 - d1) / (2.0 * ((o[0] - k[0]).powi(2) + (o[1] - k[1]).powi(2)).sqrt().max(1e-9));
            let t = 1.0 - smooth(crack * 0.5, crack * 0.5 + 1.0, gap);
            out = mix(out, [line[0], line[1], line[2], out[3]], t);
        }
        out
    })
}

/// Print dots: ink on paper (Ink), or cyan, magenta and yellow screens at their own angles (Colour).
fn halftone(img: Frame, p: &Params, c: &mut Ctx) -> Frame {
    let (w, h) = (img.width, img.height);
    let cell = (p.num("cell") * c.k).max(2.0);
    let mut soft = img.clone();
    box_blur(&mut soft, cell / 2.0, 2);
    let angle = p.num("angle").to_radians();
    let shape = p.str("shape").to_string();
    let (ink, paper) = (rgb(p.str("ink"), 255.0), rgb(p.str("paper"), 255.0));
    let colour = p.is("mode", "colour");
    let amount = p.num("amount");
    let aa = 0.75 / cell;
    // How much of the cell at (x, y) is inked for a darkness `dark` (0–1) read from that cell's centre.
    let cover = |x: f64, y: f64, a: f64, ch: Option<usize>| -> f64 {
        let (u, v) = rot(x, y, -a);
        let (cu, cv) = (((u / cell).floor() + 0.5) * cell, ((v / cell).floor() + 0.5) * cell);
        let (sx, sy) = rot(cu, cv, a);
        let s = sample(&soft, sx, sy, Edge::Clamp);
        let dark = match ch {
            Some(k) => 1.0 - s[k] / 255.0,
            None => 1.0 - luma(&s),
        };
        let (du, dv) = ((u - cu) / cell, (v - cv) / cell);
        let (d, r) = match shape.as_str() {
            "line" => (dv.abs(), dark * 0.5),
            "square" => (du.abs().max(dv.abs()), dark.sqrt() * 0.5),
            _ => ((du * du + dv * dv).sqrt(), dark.sqrt() * 0.7071),
        };
        1.0 - smooth(r - aa, r + aa, d)
    };
    map(w, h, |x, y| {
        let src = px(&img, x, y);
        let (fx, fy) = (x as f64 + 0.5, y as f64 + 0.5);
        let out = if colour {
            let mut o = [0.0; 4];
            for (k, extra) in [(0usize, 15.0f64), (1, 75.0), (2, 0.0)] {
                o[k] = (1.0 - cover(fx, fy, angle + extra.to_radians(), Some(k))) * paper[k];
            }
            o[3] = src[3];
            o
        } else {
            let t = cover(fx, fy, angle, None);
            let m = mix(paper, ink, t);
            [m[0], m[1], m[2], src[3]]
        };
        mix(src, out, amount)
    })
}

/// Two colours split at a brightness (Softness blends the edge); Channels splits red, green and blue on their own.
fn threshold(img: Frame, p: &Params, _: &mut Ctx) -> Frame {
    let (w, h) = (img.width, img.height);
    let (level, soft, amount) = (p.num("level"), p.num("soft"), p.num("amount"));
    let (dark, light) = (rgb(p.str("dark"), 255.0), rgb(p.str("light"), 255.0));
    let channels = p.is("mode", "channels");
    map(w, h, |x, y| {
        let s = px(&img, x, y);
        let out = if channels {
            let t = |v: f64| smooth(level - soft, level + soft, v / 255.0) * 255.0;
            [t(s[0]), t(s[1]), t(s[2]), s[3]]
        } else {
            let m = mix(dark, light, smooth(level - soft, level + soft, luma(&s)));
            [m[0], m[1], m[2], s[3]]
        };
        mix(s, out, amount)
    })
}

/// Tape: rows that wobble (Jitter), colour that smears right of the picture (Bleed), a rolling tracking band
/// (Band, moving at Speed), snow (Noise), scanlines (Lines) and a washed-out picture (Fade).
fn vhs(img: Frame, p: &Params, c: &mut Ctx) -> Frame {
    let (w, h) = (img.width, img.height);
    let k = c.k;
    let (jitter, bleed, band, noise, lines, fade, amount) = (p.num("jitter"), p.num("bleed"), p.num("band"), p.num("noise"), p.num("lines"), p.num("fade"), p.num("amount"));
    let sd = seed(c);
    let phase = c.rng();
    let row_off: Vec<f64> = (0..h).map(|_| (c.rng() - 0.5) * 2.0 * jitter * 6.0 * k).collect();
    let band_y = ((c.frame * p.num("speed") / 90.0 + phase).fract() * 1.3 - 0.15) * h as f64;
    let band_h = 0.07 * h as f64;
    // YIQ: brightness and two colour axes.
    let yiq: Vec<[f64; 3]> = img
        .data
        .chunks_exact(4)
        .map(|q| {
            let (r, g, b) = (q[0] as f64, q[1] as f64, q[2] as f64);
            [0.299 * r + 0.587 * g + 0.114 * b, 0.596 * r - 0.274 * g - 0.322 * b, 0.211 * r - 0.523 * g + 0.312 * b]
        })
        .collect();
    let rad = (bleed * 4.0 * k).round() as i64;
    let shift = bleed * 6.0 * k;
    let gap = (2.0 * k).round().max(1.0) as usize;
    map(w, h, |x, y| {
        let dist = ((y as f64 - band_y) / band_h).abs();
        let inband = (1.0 - dist).max(0.0) * band;
        let off = row_off[y] + inband * 30.0 * k * (hash(y as i64, 7, sd) - 0.3);
        let row = &yiq[y * w..(y + 1) * w];
        let at = |fx: f64| -> usize { (fx.round() as i64).clamp(0, w as i64 - 1) as usize };
        let lum = row[at(x as f64 - off)][0];
        let cx = x as f64 - off - shift;
        let (mut i, mut q, mut n) = (0.0, 0.0, 0.0);
        for d in -rad..=rad {
            let s = row[at(cx + d as f64)];
            i += s[1];
            q += s[2];
            n += 1.0;
        }
        let keep = 1.0 - fade * 0.6;
        let (i, q) = (i / n * keep, q / n * keep);
        let mut l = lum * (1.0 - 0.15 * fade) + 15.0 * fade;
        if lines > 0.0 && (y / gap) % 2 == 1 {
            l *= 1.0 - lines * 0.35;
        }
        let snow = noise * (1.0 + 3.0 * inband);
        l += (hash(x as i64, y as i64, sd) - 0.5) * snow * 70.0 + inband * 25.0;
        let src = px(&img, x, y);
        let out = [l + 0.956 * i + 0.621 * q, l - 0.272 * i - 0.647 * q, l - 1.106 * i + 1.703 * q, src[3]];
        mix(src, out, amount)
    })
}

/// Reaction-diffusion grown out of the picture: seeds in its bright parts grow for Growth steps into the chosen
/// Pattern, drawn in Ink over the picture, cut out of it (Mask) or bending it (Warp).
fn coral(img: Frame, p: &Params, c: &mut Ctx) -> Frame {
    let (w, h) = (img.width, img.height);
    let grain = (p.num("grain") * c.k).max(0.5);
    let (gw, gh) = (((w as f64 / grain).round() as usize).max(8), ((h as f64 / grain).round() as usize).max(8));
    let (feed, kill) = match p.str("pattern") {
        "spots" => (0.035, 0.065),
        "maze" => (0.029, 0.057),
        "worms" => (0.078, 0.061),
        _ => (0.0545, 0.062),
    };
    let mut u = vec![1.0f32; gw * gh];
    let mut v = vec![0.0f32; gw * gh];
    for j in 0..gw * gh {
        let (gx, gy) = (j % gw, j / gw);
        let s = sample(&img, (gx as f64 + 0.5) * w as f64 / gw as f64, (gy as f64 + 0.5) * h as f64 / gh as f64, Edge::Clamp);
        let r = c.rng();
        if (luma(&s) > 0.62 && r < 0.05) || r < 0.006 {
            v[j] = 1.0;
        }
    }
    let steps = p.num("growth").round() as usize;
    let (mut nu, mut nv) = (u.clone(), v.clone());
    for _ in 0..steps {
        nu.par_chunks_mut(gw).zip(nv.par_chunks_mut(gw)).enumerate().for_each(|(y, (ru, rv))| {
            let up = (y + gh - 1) % gh;
            let dn = (y + 1) % gh;
            for x in 0..gw {
                let (l, r) = ((x + gw - 1) % gw, (x + 1) % gw);
                let lap = |a: &[f32]| {
                    0.2 * (a[y * gw + l] + a[y * gw + r] + a[up * gw + x] + a[dn * gw + x])
                        + 0.05 * (a[up * gw + l] + a[up * gw + r] + a[dn * gw + l] + a[dn * gw + r])
                        - a[y * gw + x]
                };
                let (a, b) = (u[y * gw + x], v[y * gw + x]);
                let abb = a * b * b;
                ru[x] = (a + lap(&u) - abb + feed as f32 * (1.0 - a)).clamp(0.0, 1.0);
                rv[x] = (b + 0.5 * lap(&v) + abb - (kill + feed) as f32 * b).clamp(0.0, 1.0);
            }
        });
        std::mem::swap(&mut u, &mut nu);
        std::mem::swap(&mut v, &mut nv);
    }
    let at = |x: f64, y: f64| -> f64 {
        let (fx, fy) = ((x / w as f64 * gw as f64 - 0.5).clamp(0.0, gw as f64 - 1.0), (y / h as f64 * gh as f64 - 0.5).clamp(0.0, gh as f64 - 1.0));
        let (x0, y0) = (fx.floor() as usize, fy.floor() as usize);
        let (x1, y1) = ((x0 + 1).min(gw - 1), (y0 + 1).min(gh - 1));
        let (tx, ty) = ((fx - x0 as f64) as f32, (fy - y0 as f64) as f32);
        let top = v[y0 * gw + x0] + (v[y0 * gw + x1] - v[y0 * gw + x0]) * tx;
        let bot = v[y1 * gw + x0] + (v[y1 * gw + x1] - v[y1 * gw + x0]) * tx;
        smooth(0.12, 0.3, (top + (bot - top) * ty) as f64)
    };
    let ink = rgb(p.str("ink"), 255.0);
    let amount = p.num("amount");
    let mode = p.str("mode").to_string();
    let push = 24.0 * c.k;
    map(w, h, |x, y| {
        let (fx, fy) = (x as f64 + 0.5, y as f64 + 0.5);
        let src = px(&img, x, y);
        let m = at(fx, fy);
        let out = match mode.as_str() {
            "mask" => [src[0] * m, src[1] * m, src[2] * m, src[3]],
            "warp" => {
                let (dx, dy) = (at(fx + grain, fy) - at(fx - grain, fy), at(fx, fy + grain) - at(fx, fy - grain));
                let mut o = sample(&img, fx + dx * push, fy + dy * push, Edge::Clamp);
                o[3] = src[3];
                o
            }
            _ => mix(src, [ink[0], ink[1], ink[2], src[3]], m),
        };
        mix(src, out, amount)
    })
}

/// The picture repeated Count × Count, every other tile mirrored, rows offset like bricks (Shift), each tile
/// showing a random part of the picture (Scramble), with a gap between them.
fn tiles(img: Frame, p: &Params, c: &mut Ctx) -> Frame {
    let (w, h) = (img.width, img.height);
    let n = p.num("count").max(1.0);
    let (tw, th) = (w as f64 / n, h as f64 / n);
    let (mirror, shift, scramble) = (p.bool("mirror"), p.num("shift"), p.num("scramble"));
    let gap = p.num("gap") * c.k / 2.0;
    let gc = rgb(p.str("gapColor"), 255.0);
    let sd = seed(c);
    let scale = 1.0 - 0.6 * scramble;
    map(w, h, |x, y| {
        let (fx, fy) = (x as f64 + 0.5, y as f64 + 0.5);
        let ty = (fy / th).floor();
        let sx = fx - shift * tw * ty;
        let tx = (sx / tw).floor();
        let (mut u, mut v) = (sx / tw - tx, fy / th - ty);
        let edge = (u.min(1.0 - u) * tw).min(v.min(1.0 - v) * th);
        if mirror {
            if (tx as i64).rem_euclid(2) == 1 {
                u = 1.0 - u;
            }
            if (ty as i64).rem_euclid(2) == 1 {
                v = 1.0 - v;
            }
        }
        let (ox, oy) = (hash(tx as i64, ty as i64, sd) * (1.0 - scale), hash(ty as i64, tx as i64, sd ^ 0x5bd1e995) * (1.0 - scale));
        let mut o = sample(&img, (ox + u * scale) * w as f64, (oy + v * scale) * h as f64, Edge::Clamp);
        o[3] = px(&img, x, y)[3];
        if gap > 0.0 {
            o = mix([gc[0], gc[1], gc[2], o[3]], o, smooth(gap - 0.5, gap + 0.5, edge));
        }
        o
    })
}

/// A whirlpool: the picture turned by Angle at the centre, less towards Radius; Pinch pulls it in (or pushes
/// it out, below zero).
fn twist(img: Frame, p: &Params, _: &mut Ctx) -> Frame {
    let (w, h) = (img.width, img.height);
    let (cx, cy) = (w as f64 * (0.5 + p.num("cx")), h as f64 * (0.5 + p.num("cy")));
    let rad = p.num("radius") * w.max(h) as f64 / 2.0;
    let (angle, pinch) = (p.num("angle").to_radians(), p.num("pinch"));
    map(w, h, |x, y| {
        let (dx, dy) = (x as f64 + 0.5 - cx, y as f64 + 0.5 - cy);
        let r = (dx * dx + dy * dy).sqrt() / rad;
        if r >= 1.0 {
            return px(&img, x, y);
        }
        let t = (1.0 - r) * (1.0 - r);
        let (ox, oy) = rot(dx, dy, angle * t);
        let f = 1.0 - pinch * 0.6 * t;
        let mut o = sample(&img, cx + ox * f, cy + oy * f, Edge::Clamp);
        o[3] = px(&img, x, y)[3];
        o
    })
}

/// An insect's eye: hexagonal facets of Size, each a lens over the picture under it (Local, magnified by Zoom)
/// or a tiny whole picture (Whole), with dark rims (Border) and facets shaded towards their edges (Shade).
fn flyeye(img: Frame, p: &Params, c: &mut Ctx) -> Frame {
    let (w, h) = (img.width, img.height);
    let s = (p.num("size") * c.k / 2.0).max(2.0);
    let a = s * 0.866_025_403_784_438_6;
    let (zoom, border, shade) = (p.num("zoom"), p.num("border"), p.num("shade"));
    let whole = p.is("mode", "whole");
    let fit = w.max(h) as f64 / 2.0 / a;
    let sq3 = 3f64.sqrt();
    map(w, h, |x, y| {
        let (fx, fy) = (x as f64 + 0.5, y as f64 + 0.5);
        // Pointy-top hexes: axial coordinates, rounded through cube coordinates.
        let (q, r) = ((sq3 / 3.0 * fx - fy / 3.0) / s, (2.0 / 3.0 * fy) / s);
        let (mut rx, mut rz) = (q.round(), r.round());
        let ry = (-q - r).round();
        let (dx, dy, dz) = ((rx - q).abs(), (ry + q + r).abs(), (rz - r).abs());
        if dx > dy && dx > dz {
            rx = -ry - rz;
        } else if dz >= dy {
            rz = -rx - ry;
        }
        let (ccx, ccy) = (s * sq3 * (rx + rz / 2.0), s * 1.5 * rz);
        let (ox, oy) = (fx - ccx, fy - ccy);
        let hd = ox.abs().max((ox * 0.5 + oy * 0.866).abs()).max((ox * 0.5 - oy * 0.866).abs()) / a;
        let mut o = if whole {
            sample(&img, w as f64 / 2.0 + ox * fit, h as f64 / 2.0 + oy * fit, Edge::Clamp)
        } else {
            let bulge = 0.6 + 0.4 * hd.min(1.0);
            sample(&img, ccx + ox * bulge / zoom, ccy + oy * bulge / zoom, Edge::Clamp)
        };
        let dim = (1.0 - shade * 0.5 * hd * hd) * (1.0 - border * smooth(1.0 - 0.3 * border, 1.0, hd));
        for v in &mut o[..3] {
            *v *= dim;
        }
        o[3] = px(&img, x, y)[3];
        o
    })
}

/// The picture wrapped onto a shape: a Sphere (turned by Spin, tipped by Tilt), a Cylinder (turned by Spin,
/// scrolled by Travel) or a Tunnel flown down (Travel; Spin turns it). Light shades it; Behind is what shows
/// around the shape.
fn wrap3d(img: Frame, p: &Params, _: &mut Ctx) -> Frame {
    let (w, h) = (img.width, img.height);
    let (wf, hf) = (w as f64, h as f64);
    let (spin, tilt, size, light, travel) = (p.num("spin") / 360.0, p.num("tilt").to_radians(), p.num("size"), p.num("light"), p.num("travel"));
    let reps = p.num("repeat").max(1.0);
    let shape = p.str("shape").to_string();
    let behind = p.str("behind").to_string();
    let lit = |shade: f64, mut o: [f64; 4], a: f64| -> [f64; 4] {
        let m = 1.0 + (shade - 1.0) * light;
        for v in &mut o[..3] {
            *v *= m;
        }
        o[3] = a;
        o
    };
    let (lx, ly, lz) = (-0.4f64, -0.5f64, 0.768f64);
    map(w, h, |x, y| {
        let src = px(&img, x, y);
        let back = match behind.as_str() {
            "picture" => src,
            "clear" => [0.0; 4],
            _ => [0.0, 0.0, 0.0, src[3]],
        };
        let (dx, dy) = (x as f64 + 0.5 - wf / 2.0, y as f64 + 0.5 - hf / 2.0);
        match shape.as_str() {
            "cylinder" => {
                let nx = dx / (size * wf / 2.0);
                if nx.abs() >= 1.0 {
                    return back;
                }
                let ang = nx.asin();
                let u = ((ang / PI * 0.5 + spin) * reps).rem_euclid(1.0);
                let v = (y as f64 / hf + travel).rem_euclid(1.0);
                let o = sample(&img, u * wf, v * hf, Edge::Wrap);
                let nz = ang.cos();
                lit((lx * nx + lz * nz).max(0.15), o, src[3])
            }
            "tunnel" => {
                let r = (dx * dx + dy * dy).sqrt() / (wf.min(hf) / 2.0);
                let u = ((dy.atan2(dx) / (2.0 * PI) + 0.5) * reps + spin).rem_euclid(1.0);
                let v = (size * 0.5 / r.max(1e-6) + travel).rem_euclid(1.0);
                let o = sample(&img, u * wf, v * hf, Edge::Wrap);
                lit((r * 1.5).min(1.0), o, src[3])
            }
            _ => {
                let rad = size * wf.min(hf) / 2.0;
                let (nx, ny) = (dx / rad, dy / rad);
                let d2 = nx * nx + ny * ny;
                if d2 >= 1.0 {
                    return back;
                }
                let nz = (1.0 - d2).sqrt();
                let (ty, tz) = (ny * tilt.cos() - nz * tilt.sin(), ny * tilt.sin() + nz * tilt.cos());
                let u = ((nx.atan2(tz) / (2.0 * PI) + 0.5 + spin) * reps).rem_euclid(1.0);
                let v = clamp(ty, -1.0, 1.0).asin() / PI + 0.5;
                let o = sample(&img, u * wf, v * hf, Edge::Wrap);
                // A soft edge against what's behind.
                let edge = smooth(1.0, 0.97, d2.sqrt());
                mix(back, lit((lx * nx + ly * ny + lz * nz).max(0.15), o, src[3]), edge)
            }
        }
    })
}

pub fn defs() -> Vec<EffectDef> {
    vec![
        EffectDef::new(
            "droste",
            "Droste",
            vec![
                num("scale", "Scale", 0.2, 0.9, 0.5, 0.01),
                num("zoom", "Zoom (loops)", 0.0, 1.0, 0.0, 0.01),
                num("spin", "Spin° per level", -180.0, 180.0, 0.0, 1.0),
                num("cx", "Centre X", -0.5, 0.5, 0.0, 0.01),
                num("cy", "Centre Y", -0.5, 0.5, 0.0, 0.01),
            ],
            droste,
        ),
        EffectDef::new(
            "shatter",
            "Shatter",
            vec![
                num("pieces", "Pieces", 4.0, 400.0, 60.0, 1.0),
                num("amount", "Spread", 0.0, 1.0, 0.3, 0.01),
                num("spin", "Spin", 0.0, 1.0, 0.3, 0.01),
                num("crack", "Cracks", 0.0, 12.0, 1.5, 0.1),
                color("line", "Crack colour", "#000000"),
            ],
            shatter,
        ),
        EffectDef::new(
            "halftone",
            "Halftone",
            vec![
                enum_p("mode", "Screen", &["ink", "colour"], "ink"),
                num("cell", "Dot size", 2.0, 64.0, 8.0, 0.5),
                num("angle", "Angle°", 0.0, 90.0, 45.0, 1.0),
                enum_p("shape", "Shape", &["dot", "line", "square"], "dot"),
                color("ink", "Ink", "#111111"),
                color("paper", "Paper", "#f4efe4"),
                num("amount", "Amount", 0.0, 1.0, 1.0, 0.01),
            ],
            halftone,
        ),
        EffectDef::new(
            "threshold",
            "Threshold",
            vec![
                enum_p("mode", "Split", &["brightness", "channels"], "brightness"),
                num("level", "Level", 0.0, 1.0, 0.5, 0.01),
                num("soft", "Softness", 0.0, 0.5, 0.02, 0.005),
                color("dark", "Dark", "#000000"),
                color("light", "Light", "#ffffff"),
                num("amount", "Amount", 0.0, 1.0, 1.0, 0.01),
            ],
            threshold,
        ),
        EffectDef::new(
            "vhs",
            "VHS",
            vec![
                num("jitter", "Jitter", 0.0, 1.0, 0.3, 0.01),
                num("bleed", "Colour bleed", 0.0, 1.0, 0.5, 0.01),
                num("band", "Tracking band", 0.0, 1.0, 0.4, 0.01),
                num("speed", "Band speed", 0.0, 4.0, 1.0, 0.05),
                num("noise", "Noise", 0.0, 1.0, 0.25, 0.01),
                num("lines", "Scanlines", 0.0, 1.0, 0.3, 0.01),
                num("fade", "Fade", 0.0, 1.0, 0.3, 0.01),
                num("amount", "Amount", 0.0, 1.0, 1.0, 0.01),
            ],
            vhs,
        ),
        EffectDef::new(
            "coral",
            "Coral",
            vec![
                enum_p("pattern", "Pattern", &["coral", "spots", "maze", "worms"], "coral"),
                num("growth", "Growth", 0.0, 3000.0, 800.0, 10.0),
                num("grain", "Grain", 1.0, 12.0, 3.0, 0.5),
                enum_p("mode", "Draw", &["ink", "mask", "warp"], "ink"),
                color("ink", "Ink", "#ff45d6"),
                num("amount", "Amount", 0.0, 1.0, 1.0, 0.01),
            ],
            coral,
        ),
        EffectDef::new(
            "tiles",
            "Tiles",
            vec![
                num("count", "Count", 1.0, 16.0, 3.0, 1.0),
                boolean("mirror", "Mirror every other", true),
                num("shift", "Brick shift", 0.0, 1.0, 0.0, 0.01),
                num("scramble", "Scramble", 0.0, 1.0, 0.0, 0.01),
                num("gap", "Gap", 0.0, 40.0, 0.0, 0.5),
                color("gapColor", "Gap colour", "#000000"),
            ],
            tiles,
        ),
        EffectDef::new(
            "twist",
            "Twist",
            vec![
                num("angle", "Angle°", -1080.0, 1080.0, 180.0, 1.0),
                num("radius", "Radius", 0.05, 1.5, 0.6, 0.01),
                num("pinch", "Pinch", -1.0, 1.0, 0.0, 0.01),
                num("cx", "Centre X", -0.5, 0.5, 0.0, 0.01),
                num("cy", "Centre Y", -0.5, 0.5, 0.0, 0.01),
            ],
            twist,
        ),
        EffectDef::new(
            "flyeye",
            "Fly eye",
            vec![
                enum_p("mode", "Facets show", &["local", "whole"], "local"),
                num("size", "Size", 6.0, 300.0, 48.0, 1.0),
                num("zoom", "Zoom", 0.25, 4.0, 1.5, 0.01),
                num("border", "Border", 0.0, 1.0, 0.5, 0.01),
                num("shade", "Shade", 0.0, 1.0, 0.4, 0.01),
            ],
            flyeye,
        ),
        EffectDef::new(
            "wrap3d",
            "3D wrap",
            vec![
                enum_p("shape", "Shape", &["sphere", "cylinder", "tunnel"], "sphere"),
                num("spin", "Spin°", 0.0, 360.0, 0.0, 1.0),
                num("tilt", "Tilt°", -90.0, 90.0, 15.0, 1.0),
                num("travel", "Travel (loops)", 0.0, 1.0, 0.0, 0.01),
                num("size", "Size", 0.2, 1.5, 0.8, 0.01),
                num("repeat", "Repeat", 1.0, 8.0, 1.0, 1.0),
                num("light", "Light", 0.0, 1.0, 0.6, 0.01),
                enum_p("behind", "Behind", &["black", "picture", "clear"], "black"),
            ],
            wrap3d,
        ),
    ]
}

/// The native-only effects, in the order they follow TypeScript's.
pub const KINDS: [&str; 10] = ["droste", "shatter", "halftone", "threshold", "vhs", "coral", "tiles", "twist", "flyeye", "wrap3d"];

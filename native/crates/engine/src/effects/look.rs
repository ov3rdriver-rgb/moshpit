//! Look effects (effects/look.ts): colour, glow, blur, solarize, duotone, dither, edges. CPU references.

use crate::effect::{Ctx, EffectDef};
use crate::frame::{Frame, u8c};
use crate::params::*;
use crate::util::*;

const BAYER8: [u8; 64] = [
    0, 32, 8, 40, 2, 34, 10, 42, 48, 16, 56, 24, 50, 18, 58, 26, 12, 44, 4, 36, 14, 46, 6, 38, 60, 28, 52, 20, 62, 30, 54, 22, 3, 35, 11, 43, 1, 33, 9, 41, 51,
    19, 59, 27, 49, 17, 57, 25, 15, 47, 7, 39, 13, 45, 5, 37, 63, 31, 55, 23, 61, 29, 53, 21,
];

/// Separable box blur of RGBA, radius r, `passes` times (3 passes approach a gaussian). In place. The
/// TypeScript one works in Float32Arrays; so does this.
pub fn box_blur(f: &mut Frame, r: f64, passes: usize) {
    let (w, h) = (f.width, f.height);
    let r = js_round(r).max(0.0) as i64;
    if r == 0 {
        return;
    }
    let mut src: Vec<f32> = f.data.iter().map(|&v| v as f32).collect();
    let mut tmp = vec![0f32; w * h * 4];
    let line = |inp: &[f32], out: &mut [f32], n: usize, stride: usize, base: usize| {
        let n1 = n as i64 - 1;
        for c in 0..4 {
            let at = |i: i64| inp[base + clampi(i, 0, n1) as usize * stride + c] as f64;
            let mut sum = 0.0f64;
            for i in -r..=r {
                sum += at(i);
            }
            for i in 0..n as i64 {
                out[base + i as usize * stride + c] = (sum / (2 * r + 1) as f64) as f32;
                sum += at(i + r + 1) - at(i - r);
            }
        }
    };
    for _ in 0..passes {
        for y in 0..h {
            line(&src, &mut tmp, w, 4, y * w * 4);
        }
        for x in 0..w {
            line(&tmp, &mut src, h, w * 4, x * 4);
        }
    }
    for (d, s) in f.data.iter_mut().zip(&src) {
        *d = u8c(*s as f64);
    }
}

/// Hue rotation as a 3×3 RGB matrix (row-major): the CSS `hue-rotate` matrix.
pub fn hue_matrix(deg: f64) -> [f64; 9] {
    let a = (deg * std::f64::consts::PI) / 180.0;
    let (c, s) = (a.cos(), a.sin());
    [
        0.213 + c * 0.787 - s * 0.213,
        0.715 - c * 0.715 - s * 0.715,
        0.072 - c * 0.072 + s * 0.928,
        0.213 - c * 0.213 + s * 0.143,
        0.715 + c * 0.285 + s * 0.14,
        0.072 - c * 0.072 - s * 0.283,
        0.213 - c * 0.213 - s * 0.787,
        0.715 - c * 0.715 + s * 0.715,
        0.072 + c * 0.928 + s * 0.072,
    ]
}

fn colour(mut img: Frame, p: &Params, _: &mut Ctx) -> Frame {
    let m = hue_matrix(p.num("hue"));
    let con = if p.num("contrast") >= 0.0 { 1.0 + 3.0 * p.num("contrast") } else { 1.0 + p.num("contrast") };
    let (sat, bright, inv) = (p.num("sat"), p.num("bright"), p.bool("invert"));
    for px in img.data.chunks_exact_mut(4) {
        let (r, g, b) = (px[0] as f64 / 255.0, px[1] as f64 / 255.0, px[2] as f64 / 255.0);
        let (mut r, mut g, mut b) = (m[0] * r + m[1] * g + m[2] * b, m[3] * r + m[4] * g + m[5] * b, m[6] * r + m[7] * g + m[8] * b);
        let l = 0.299 * r + 0.587 * g + 0.114 * b;
        r = l + (r - l) * sat;
        g = l + (g - l) * sat;
        b = l + (b - l) * sat;
        r = (r - 0.5) * con + 0.5 + bright;
        g = (g - 0.5) * con + 0.5 + bright;
        b = (b - 0.5) * con + 0.5 + bright;
        if inv {
            r = 1.0 - r;
            g = 1.0 - g;
            b = 1.0 - b;
        }
        px[0] = u8c(clamp(r, 0.0, 1.0) * 255.0);
        px[1] = u8c(clamp(g, 0.0, 1.0) * 255.0);
        px[2] = u8c(clamp(b, 0.0, 1.0) * 255.0);
    }
    img
}

fn glow(mut img: Frame, p: &Params, c: &mut Ctx) -> Frame {
    let (w, h) = (img.width, img.height);
    let mut bright = Frame::new(w, h);
    let [tr, tg, tb] = hex2rgb(p.str("tint"));
    let thr = p.num("thr");
    for (d, b) in img.data.chunks_exact(4).zip(bright.data.chunks_exact_mut(4)) {
        let l = (0.299 * d[0] as f64 + 0.587 * d[1] as f64 + 0.114 * d[2] as f64) / 255.0;
        let t = if thr >= 1.0 { 0.0 } else { clamp((l - thr) / (1.0 - thr), 0.0, 1.0) };
        b[0] = u8c(d[0] as f64 * t);
        b[1] = u8c(d[1] as f64 * t);
        b[2] = u8c(d[2] as f64 * t);
        b[3] = 255;
    }
    box_blur(&mut bright, (p.num("size") * c.k) / 3.0, 3);
    let amount = p.num("amount");
    for (d, b) in img.data.chunks_exact_mut(4).zip(bright.data.chunks_exact(4)) {
        d[0] = u8c(clamp(d[0] as f64 + (b[0] as f64 * amount * tr) / 255.0, 0.0, 255.0));
        d[1] = u8c(clamp(d[1] as f64 + (b[1] as f64 * amount * tg) / 255.0, 0.0, 255.0));
        d[2] = u8c(clamp(d[2] as f64 + (b[2] as f64 * amount * tb) / 255.0, 0.0, 255.0));
    }
    img
}

fn blur(mut img: Frame, p: &Params, c: &mut Ctx) -> Frame {
    let soft = p.bool("soft");
    box_blur(&mut img, (p.num("size") * c.k) / if soft { 3.0 } else { 1.0 }, if soft { 3 } else { 1 });
    img
}

fn solarize(mut img: Frame, p: &Params, _: &mut Ctx) -> Frame {
    let (centre, curve, amount, mono) = (p.num("centre"), p.num("curve"), p.num("amount"), p.bool("mono"));
    let sol = |v: f64| if v <= centre { v } else { centre * (1.0 - ((v - centre) / (1.0 - centre)).powf(curve)) };
    for px in img.data.chunks_exact_mut(4) {
        let (r, g, b) = (px[0] as f64 / 255.0, px[1] as f64 / 255.0, px[2] as f64 / 255.0);
        let (nr, ng, nb) = if mono {
            let l = sol(0.299 * r + 0.587 * g + 0.114 * b);
            (l, l, l)
        } else {
            (sol(r), sol(g), sol(b))
        };
        px[0] = u8c((r + (nr - r) * amount) * 255.0);
        px[1] = u8c((g + (ng - g) * amount) * 255.0);
        px[2] = u8c((b + (nb - b) * amount) * 255.0);
    }
    img
}

fn duotone(mut img: Frame, p: &Params, _: &mut Ctx) -> Frame {
    let (a, b) = (hex2rgb(p.str("dark")), hex2rgb(p.str("light")));
    let (gamma, amount) = (p.num("gamma"), p.num("amount"));
    for px in img.data.chunks_exact_mut(4) {
        let l = ((0.299 * px[0] as f64 + 0.587 * px[1] as f64 + 0.114 * px[2] as f64) / 255.0).powf(gamma);
        for c in 0..3 {
            let d = px[c] as f64;
            px[c] = u8c(d + (a[c] + (b[c] - a[c]) * l - d) * amount);
        }
    }
    img
}

fn dither(mut img: Frame, p: &Params, c: &mut Ctx) -> Frame {
    let w = img.width;
    let s = js_round(p.num("cell") * c.k).max(1.0) as usize;
    let l = p.num("levels");
    let mono = p.bool("mono");
    for (j, px) in img.data.chunks_exact_mut(4).enumerate() {
        let (x, y) = (j % w, j / w);
        let t = (BAYER8[(((y / s) & 7) << 3) | ((x / s) & 7)] as f64 + 0.5) / 64.0;
        if mono {
            let lum = (0.299 * px[0] as f64 + 0.587 * px[1] as f64 + 0.114 * px[2] as f64) / 255.0;
            let q = (lum * (l - 1.0) + t).floor() / (l - 1.0);
            let v = u8c(clamp(q, 0.0, 1.0) * 255.0);
            px[0] = v;
            px[1] = v;
            px[2] = v;
        } else {
            for v in &mut px[..3] {
                *v = u8c(clamp(((*v as f64 / 255.0) * (l - 1.0) + t).floor() / (l - 1.0), 0.0, 1.0) * 255.0);
            }
        }
    }
    img
}

fn edges(img: Frame, p: &Params, _: &mut Ctx) -> Frame {
    let (w, h) = (img.width, img.height);
    let d = &img.data;
    let [lr, lg, lb] = hex2rgb(p.str("line"));
    let lum: Vec<f32> = (0..w * h).map(|i| ((0.299 * d[i * 4] as f64 + 0.587 * d[i * 4 + 1] as f64 + 0.114 * d[i * 4 + 2] as f64) / 255.0) as f32).collect();
    let at = |x: i64, y: i64| lum[clampi(y, 0, h as i64 - 1) as usize * w + clampi(x, 0, w as i64 - 1) as usize] as f64;
    let mut out = vec![0u8; d.len()];
    let (gain, pass) = (p.num("gain"), p.num("passthru"));
    for y in 0..h as i64 {
        for x in 0..w as i64 {
            let gx = at(x + 1, y - 1) + 2.0 * at(x + 1, y) + at(x + 1, y + 1) - at(x - 1, y - 1) - 2.0 * at(x - 1, y) - at(x - 1, y + 1);
            let gy = at(x - 1, y + 1) + 2.0 * at(x, y + 1) + at(x + 1, y + 1) - at(x - 1, y - 1) - 2.0 * at(x, y - 1) - at(x + 1, y - 1);
            let e = clamp(hypot(gx, gy) * gain, 0.0, 1.0);
            let i = ((y as usize) * w + x as usize) * 4;
            out[i] = u8c(clamp(d[i] as f64 * pass + lr * e, 0.0, 255.0));
            out[i + 1] = u8c(clamp(d[i + 1] as f64 * pass + lg * e, 0.0, 255.0));
            out[i + 2] = u8c(clamp(d[i + 2] as f64 * pass + lb * e, 0.0, 255.0));
            out[i + 3] = d[i + 3];
        }
    }
    Frame::from_data(w, h, out)
}

pub fn defs() -> Vec<EffectDef> {
    vec![
        EffectDef::new(
            "color",
            "Colour",
            vec![
                num("bright", "Brightness", -1.0, 1.0, 0.0, 0.01),
                num("contrast", "Contrast", -1.0, 1.0, 0.0, 0.01),
                num("sat", "Saturation", 0.0, 3.0, 1.0, 0.01),
                num("hue", "Hue°", -180.0, 180.0, 0.0, 1.0),
                boolean("invert", "Invert", false),
            ],
            colour,
        ),
        EffectDef::new(
            "glow",
            "Glow",
            vec![
                num("amount", "Amount", 0.0, 3.0, 1.0, 0.01),
                num("thr", "Threshold", 0.0, 1.0, 0.5, 0.01),
                num("size", "Size", 1.0, 200.0, 40.0, 1.0),
                color("tint", "Tint", "#ffffff"),
            ],
            glow,
        ),
        EffectDef::new("blur", "Blur", vec![num("size", "Size", 0.0, 200.0, 12.0, 0.5), boolean("soft", "Soft (gaussian)", true)], blur),
        EffectDef::new(
            "solarize",
            "Solarize",
            vec![
                num("amount", "Amount", 0.0, 1.0, 1.0, 0.01),
                num("centre", "Threshold", 0.05, 0.95, 0.5, 0.01),
                num("curve", "Curve", 0.3, 4.0, 1.0, 0.05),
                boolean("mono", "Black and white", false),
            ],
            solarize,
        ),
        EffectDef::new(
            "duotone",
            "Duotone",
            vec![
                color("dark", "Shadows", "#0b0c22"),
                color("light", "Highlights", "#ff45d6"),
                num("gamma", "Gamma", 0.3, 3.0, 1.0, 0.05),
                num("amount", "Amount", 0.0, 1.0, 1.0, 0.01),
            ],
            duotone,
        ),
        EffectDef::new(
            "dither",
            "Dither",
            vec![num("cell", "Cell size", 1.0, 24.0, 2.0, 1.0), num("levels", "Colour levels", 2.0, 16.0, 2.0, 1.0), boolean("mono", "Black and white", true)],
            dither,
        ),
        EffectDef::new(
            "edges",
            "Edges",
            vec![num("gain", "Strength", 0.1, 8.0, 2.0, 0.1), num("passthru", "Keep picture", 0.0, 1.0, 0.0, 0.01), color("line", "Line colour", "#ffffff")],
            edges,
        ),
    ]
}

//! CRT (native only): the picture on a tube television. A phosphor mask (aperture grille, shadow mask or slot
//! mask), scanlines, a curved screen with dark corners, bloom from the bright parts, a vignette, colour guns out of
//! convergence, a picture that rolls, interference bands and signal dropouts, and a flicker. Time-based parts
//! follow the frame, so they move on playback.

use crate::effect::{Ctx, EffectDef};
use crate::effects::look::box_blur;
use crate::frame::Frame;
use crate::params::*;
use crate::util::*;
use rayon::prelude::*;
use std::f64::consts::PI;

fn hash(a: u64, b: u64) -> f64 {
    let mut x = a.wrapping_mul(0x9e3779b97f4a7c15) ^ b.wrapping_add(0x632be59bd9b4e019).wrapping_mul(0xbf58476d1ce4e5b9);
    x ^= x >> 31;
    x = x.wrapping_mul(0x94d049bb133111eb);
    x ^= x >> 29;
    (x >> 11) as f64 / (1u64 << 53) as f64
}

/// One channel, bilinear, clamped at the edges.
fn sample(f: &Frame, x: f64, y: f64, ch: usize) -> f64 {
    let (w, h) = (f.width as i64, f.height as i64);
    let (fx, fy) = (x - 0.5, y - 0.5);
    let (x0, y0) = (fx.floor(), fy.floor());
    let (tx, ty) = (fx - x0, fy - y0);
    let at = |xi: i64, yi: i64| f.data[((yi.clamp(0, h - 1) * w + xi.clamp(0, w - 1)) * 4) as usize + ch] as f64;
    let (x0, y0) = (x0 as i64, y0 as i64);
    let top = at(x0, y0) + (at(x0 + 1, y0) - at(x0, y0)) * tx;
    let bot = at(x0, y0 + 1) + (at(x0 + 1, y0 + 1) - at(x0, y0 + 1)) * tx;
    top + (bot - top) * ty
}

fn run(img: Frame, p: &Params, c: &mut Ctx) -> Frame {
    let (w, h) = (img.width, img.height);
    let (wf, hf) = (w as f64, h as f64);
    let k = c.k;
    let seed = (c.rng() * 4294967296.0) as u64;
    let frame = c.frame.max(0.0);
    let fr = frame as u64;
    let mask = p.str("mask").to_string();
    let msize = (p.num("maskSize") * k).max(0.5);
    let (mamt, scan, lsize) = (p.num("maskAmt"), p.num("scan"), (p.num("lineSize") * k).max(1.0));
    // Patterns finer than a couple of pixels can't be drawn without moiré: they fade out instead, so a small
    // preview looks like the full render.
    let fine = |period: f64| clamp((period - 1.5) / 1.5, 0.0, 1.0);
    let (mamt, scan) = (mamt * fine(msize * 3.0), scan * fine(lsize));
    let (curve, bloom, vig, roll, interf, dropout, flicker, chroma, amount) =
        (p.num("curve"), p.num("bloom"), p.num("vignette"), p.num("roll"), p.num("interference"), p.num("dropout"), p.num("flicker"), p.num("chroma"), p.num("amount"));
    // Bloom: the bright parts, blurred.
    let glow = (bloom > 0.0).then(|| {
        let mut b = img.clone();
        for px in b.data.chunks_exact_mut(4) {
            let l = 0.299 * px[0] as f64 + 0.587 * px[1] as f64 + 0.114 * px[2] as f64;
            let keep = clamp((l - 150.0) / 105.0, 0.0, 1.0);
            for v in &mut px[..3] {
                *v = (*v as f64 * keep) as u8;
            }
        }
        box_blur(&mut b, 10.0 * k, 3);
        b
    });
    let dim = 1.0 - flicker * 0.18 * hash(seed ^ 0xf1, fr);
    let roll_off = (frame * roll * 0.02).fract();
    let conv = chroma * 3.0 * k;
    let mut out = img.clone();
    out.data.par_chunks_mut(w * 4).enumerate().for_each(|(y, row)| {
        // A dropout: this band of rows lost for a frame, white snow.
        let band = (y as f64 / (2.0 * k).max(1.0)) as u64;
        let lost = dropout > 0.0 && hash(seed ^ (fr * 131), band) < dropout * 0.04;
        for x in 0..w {
            // The curved screen.
            let (mut u, mut v) = ((x as f64 + 0.5) / wf * 2.0 - 1.0, (y as f64 + 0.5) / hf * 2.0 - 1.0);
            u *= 1.0 + curve * 0.25 * v * v;
            v *= 1.0 + curve * 0.25 * u * u;
            let o = &mut row[x * 4..x * 4 + 4];
            if u.abs() > 1.0 || v.abs() > 1.0 {
                for ch in 0..3 {
                    o[ch] = (o[ch] as f64 * (1.0 - amount)).round() as u8;
                }
                continue;
            }
            let (mut su, mut sv) = ((u + 1.0) / 2.0, (v + 1.0) / 2.0);
            // Rolling: the picture slides up with a dark bar where it wraps.
            sv = (sv + roll_off).fract();
            let seam = if roll > 0.0 { clamp((sv.min(1.0 - sv)) * 40.0, 0.0, 1.0) } else { 1.0 };
            // Interference: a slow wave across the rows, and a jitter.
            if interf > 0.0 {
                su += (sv * hf * 0.05 + frame * 0.7).sin() * interf * 0.004 + (hash(seed ^ 0x1f, (sv * hf) as u64 * 97 + fr) - 0.5) * interf * 0.006;
            }
            let (sx, sy) = (su * wf, sv * hf);
            let mut px = [sample(&img, sx + conv, sy, 0), sample(&img, sx, sy, 1), sample(&img, sx - conv, sy, 2)];
            if let Some(g) = &glow {
                for (ch, v) in px.iter_mut().enumerate() {
                    *v += sample(g, sx, sy, ch) * bloom * 1.5;
                }
            }
            // Scanlines on the tube's rows.
            let line = 1.0 - scan * 0.5 * (1.0 - (2.0 * PI * sy / lsize).cos());
            // The phosphor mask: each column (and for the shadow and slot masks, row) lights one colour.
            let col = (x as f64 / msize) as usize;
            let rowg = (y as f64 / msize) as usize;
            let lit = match mask.as_str() {
                "shadow mask" => (col + rowg) % 3,
                "slot mask" => col % 3,
                "none" => 3,
                _ => col % 3,
            };
            let gap = mask == "slot mask" && (rowg + col / 3) % 3 == 0 && (y as f64 % msize) < msize * 0.35;
            let (r, cy) = (u * u + v * v, v);
            let vg = 1.0 - vig * 0.6 * r - vig * 0.1 * cy * cy;
            for (ch, v) in px.iter_mut().enumerate() {
                let m = if lit == 3 { 1.0 } else if ch == lit { 1.0 + mamt * 0.6 } else { 1.0 - mamt * 0.55 };
                *v *= m * line * vg * dim * seam * if gap { 1.0 - mamt * 0.6 } else { 1.0 };
            }
            if lost {
                let n = hash(seed ^ 0xd0, (y as u64) << 20 | x as u64) * 255.0;
                px = [n, n, n];
            }
            for ch in 0..3 {
                o[ch] = (o[ch] as f64 + (px[ch].clamp(0.0, 255.0) - o[ch] as f64) * amount).round() as u8;
            }
        }
    });
    out
}

pub fn defs() -> Vec<EffectDef> {
    vec![EffectDef::new(
        "crt",
        "CRT",
        vec![
            enum_p("mask", "Mask", &["aperture grille", "shadow mask", "slot mask", "none"], "aperture grille"),
            num("maskSize", "Mask size", 1.0, 12.0, 2.0, 0.5),
            num("maskAmt", "Mask strength", 0.0, 1.0, 0.5, 0.01),
            num("scan", "Scanlines", 0.0, 1.0, 0.5, 0.01),
            num("lineSize", "Line size", 1.0, 16.0, 3.0, 0.5),
            num("curve", "Curvature", 0.0, 1.0, 0.3, 0.01),
            num("bloom", "Bloom", 0.0, 1.0, 0.3, 0.01),
            num("vignette", "Vignette", 0.0, 1.0, 0.4, 0.01),
            num("chroma", "Convergence", 0.0, 1.0, 0.2, 0.01),
            num("roll", "Roll", 0.0, 1.0, 0.0, 0.01),
            num("interference", "Interference", 0.0, 1.0, 0.0, 0.01),
            num("dropout", "Dropouts", 0.0, 1.0, 0.0, 0.01),
            num("flicker", "Flicker", 0.0, 1.0, 0.1, 0.01),
            num("amount", "Amount", 0.0, 1.0, 1.0, 0.01),
        ],
        run,
    )]
}

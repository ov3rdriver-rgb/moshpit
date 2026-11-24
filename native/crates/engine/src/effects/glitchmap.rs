//! Glitch map (native only): corruption steered by a map picture. Where the map (another source of the clip, or
//! the picture itself) is bright past the level, blocks are pushed sideways and up or down, rows tear, the colour
//! channels split, colours are crushed to a few levels and pixels smear out of a block's edge. Paint the map (a
//! gradient, a matte, type) and the damage lands where you put it.

use crate::effect::{Ctx, EffectDef};
use crate::frame::Frame;
use crate::params::*;
use crate::util::*;
use rayon::prelude::*;

fn hash(a: u64, b: u64) -> f64 {
    let mut x = a.wrapping_mul(0x9e3779b97f4a7c15) ^ b.wrapping_add(0x632be59bd9b4e019).wrapping_mul(0xbf58476d1ce4e5b9);
    x ^= x >> 31;
    x = x.wrapping_mul(0x94d049bb133111eb);
    x ^= x >> 29;
    (x >> 11) as f64 / (1u64 << 53) as f64
}

fn smooth(e0: f64, e1: f64, x: f64) -> f64 {
    let t = clamp((x - e0) / (e1 - e0).max(1e-6), 0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn run(img: Frame, p: &Params, c: &mut Ctx) -> Frame {
    let (w, h) = (img.width, img.height);
    let seed = (c.rng() * 4294967296.0) as u64;
    let k = c.k;
    let i = p.num("map");
    let map = if i >= 0.0 && !c.sources.is_empty() { c.sources[wrap(i as i64, c.sources.len() as i64) as usize].frame.clone() } else { img.clone() };
    let key = p.str("key").to_string();
    let invert = p.bool("invert");
    let level = p.num("level");
    let block = (p.num("block") * k).round().max(1.0) as usize;
    let blocky = p.is("mode", "blocks");
    let (shift, vshift, tear, split, quant, smear, amount) = (p.num("shift"), p.num("vshift"), p.num("tear"), p.num("split"), p.num("quantize"), p.num("smear"), p.num("amount"));
    let value = |x: usize, y: usize| -> f64 {
        let j = (y.min(h - 1) * w + x.min(w - 1)) * 4;
        let px = &map.data[j..j + 4];
        let (r, g, b) = (px[0] as f64 / 255.0, px[1] as f64 / 255.0, px[2] as f64 / 255.0);
        let v = match key.as_str() {
            "red" => r,
            "green" => g,
            "blue" => b,
            "saturation" => {
                let (mx, mn) = (r.max(g).max(b), r.min(g).min(b));
                if mx == 0.0 { 0.0 } else { (mx - mn) / mx }
            }
            _ => 0.299 * r + 0.587 * g + 0.114 * b,
        } * (px[3] as f64 / 255.0);
        if invert { 1.0 - v } else { v }
    };
    // How damaged a place is (0–1): the map past the level, per block or per pixel.
    let damage = |x: usize, y: usize| -> f64 {
        let (sx, sy) = if blocky { ((x / block) * block + block / 2, (y / block) * block + block / 2) } else { (x, y) };
        smooth(level, level + 0.15, value(sx, sy))
    };
    let src = &img.data;
    let at = |x: f64, y: f64, ch: usize| -> u8 {
        let xi = (x.round() as i64).rem_euclid(w as i64) as usize;
        let yi = (y.round() as i64).rem_euclid(h as i64) as usize;
        src[(yi * w + xi) * 4 + ch]
    };
    let band = (block / 2).max(1);
    let mut out = img.clone();
    out.data.par_chunks_mut(w * 4).enumerate().for_each(|(y, row)| {
        // Row tears: bands of rows pushed by how damaged the row is in the middle.
        let tear_px = if tear > 0.0 { (hash(seed ^ 0x7ea4, (y / band) as u64) - 0.5) * 2.0 * tear * w as f64 * 0.3 * damage(w / 2, y) } else { 0.0 };
        for x in 0..w {
            let d = damage(x, y);
            if d <= 0.0 {
                continue;
            }
            let (bx, by) = ((x / block) as u64, (y / block) as u64);
            let id = (by << 24) | bx;
            let (r1, r2) = (hash(seed, id) - 0.5, hash(seed ^ 0x51, id) - 0.5);
            let mut sx = x as f64 + r1 * 2.0 * shift * w as f64 * 0.25 * d + tear_px;
            let sy = y as f64 + r2 * 2.0 * vshift * h as f64 * 0.25 * d;
            // Smear: some blocks repeat their left edge across themselves.
            if smear > 0.0 && hash(seed ^ 0x5e, id) < smear * d {
                sx = (bx as f64 * block as f64) + r1 * 2.0 * shift * w as f64 * 0.25 * d + tear_px;
            }
            let sp = split * d * 24.0 * k;
            let mut px = [at(sx + sp, sy, 0) as f64, at(sx, sy, 1) as f64, at(sx - sp, sy, 2) as f64];
            if quant > 0.0 {
                let levels = (256.0 - quant * d * 252.0).max(2.0);
                for v in &mut px {
                    *v = ((*v / 255.0 * (levels - 1.0)).round() / (levels - 1.0)) * 255.0;
                }
            }
            let o = &mut row[x * 4..x * 4 + 3];
            for c in 0..3 {
                o[c] = (o[c] as f64 + (px[c] - o[c] as f64) * amount).round().clamp(0.0, 255.0) as u8;
            }
        }
    });
    out
}

pub fn defs() -> Vec<EffectDef> {
    vec![EffectDef::new(
        "glitchmap",
        "Glitch map",
        vec![
            source("map", "Map", -1.0, true),
            enum_p("key", "Map by", &["brightness", "red", "green", "blue", "saturation"], "brightness"),
            boolean("invert", "Invert map", false),
            num("level", "Level", 0.0, 1.0, 0.5, 0.01),
            enum_p("mode", "Damage", &["blocks", "smooth"], "blocks"),
            num("block", "Block size", 2.0, 200.0, 24.0, 1.0),
            num("shift", "Push sideways", 0.0, 1.0, 0.3, 0.01),
            num("vshift", "Push up / down", 0.0, 1.0, 0.05, 0.01),
            num("tear", "Tear rows", 0.0, 1.0, 0.2, 0.01),
            num("split", "Split colour", 0.0, 1.0, 0.3, 0.01),
            num("quantize", "Crush colour", 0.0, 1.0, 0.3, 0.01),
            num("smear", "Smear", 0.0, 1.0, 0.2, 0.01),
            num("amount", "Amount", 0.0, 1.0, 1.0, 0.01),
        ],
        run,
    )]
}

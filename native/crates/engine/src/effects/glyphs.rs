//! Glyphs (replaces ASCII; native only): the picture as a grid of glyphs. Character sets (classic, soft, heavy,
//! hex, letters, kana, braille, digits, binary, data, custom text) or drawn ones (blocks, pixel graphics,
//! quadrants, bars, waveform, pinstripe, dither, shapes, lines and circles, halftone, tech grid, strokes along the
//! picture's edges, ripple), each a ramp from empty to full chosen by a cell's brightness. A second style can be
//! mixed in, cells can grow where the picture is bright or flat, colour comes from the picture, one ink, steps or a
//! gradient. A glitch (driven at random, by brightness, edges or the cut-out) swaps glyphs, pushes rows and splits
//! colour; strip offsets, echo trails, stepped time, flicker and line switching move it.
//!
//! Each glyph is drawn once into a coverage stencil per style and size (kept), and cells are stamped from those, so
//! a frame costs its pixels, not its text. Sizes are authored at 1024 px on the long side.

use crate::canvas::{Align, Baseline, Canvas};
use crate::effect::{Ctx, EffectDef};
use crate::frame::Frame;
use crate::params::*;
use crate::util::*;
use std::collections::HashMap;
use std::f64::consts::PI;
use rayon::prelude::*;
use std::sync::{Arc, Mutex, OnceLock};

/// A style's stencils at one size: `levels[i]` is a size×size coverage (0–255); strokes keep one set per angle.
struct Stencils {
    levels: Vec<Vec<u8>>,
    /// Strokes only: [angle bin][level].
    angled: Vec<Vec<Vec<u8>>>,
}

const DRAWN: [&str; 14] = ["pixel", "quadrants", "vertical bars", "horizontal bars", "waveform", "pinstripe", "dither", "shapes", "lines & circles", "halftone", "tech grid", "strokes", "ripple", "blocks"];
const STYLES: [&str; 26] = [
    "classic", "soft", "heavy", "hex", "letters", "digits", "binary", "glyphs", "kana", "braille", "data", "blocks", "pixel", "quadrants", "vertical bars", "horizontal bars",
    "waveform", "pinstripe", "dither", "shapes", "lines & circles", "halftone", "tech grid", "strokes", "ripple", "custom",
];
/// Levels the drawn styles have (0 is empty).
const DRAWN_LEVELS: usize = 9;
const ANGLES: usize = 8;

/// A character style's ramp, emptiest first, and the fonts it's drawn in.
fn ramp(style: &str, custom: &str) -> (Vec<char>, &'static str) {
    let mono = "Consolas, \"Courier New\", monospace";
    let (s, font): (&str, &str) = match style {
        "soft" => (" .'`^\",:;Il!i><~+_-?][}{1)(|/tfjrxnuvczXYUJCLQ0OZmwqpdbkhao*#MW&8%B@$", mono),
        "heavy" => (" .-=+*#%@█", mono),
        "hex" => (" 0123456789ABCDEF", mono),
        "letters" => (" ilvcxzrsunoaeygkdbhpqmwMWB", mono),
        "digits" => (" 1248", mono),
        "binary" => (" 01", mono),
        "glyphs" => (" ·∘○◎●◉", "\"Segoe UI Symbol\", monospace"),
        "kana" => (" ･ｰｨｼﾂﾉﾐﾗﾘﾝﾈﾒﾓﾎﾑﾜ", "\"MS Gothic\", \"Yu Gothic\", monospace"),
        "braille" => (" ⠁⠃⠇⠏⠟⠿⡿⣿", "\"Segoe UI Symbol\", monospace"),
        "data" => (" .,:;0123456789ABCDEF#$%&", mono),
        "custom" => (custom, mono),
        _ => (" .:-=+*#%@", mono),
    };
    let mut v: Vec<char> = s.chars().collect();
    if v.is_empty() {
        v = vec![' ', '#'];
    }
    (v, font)
}

fn stencils(style: &str, custom: &str, size: usize) -> Arc<Stencils> {
    static CACHE: OnceLock<Mutex<HashMap<(String, String, usize), Arc<Stencils>>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let key = (style.to_string(), if style == "custom" { custom.to_string() } else { String::new() }, size);
    if let Some(s) = cache.lock().unwrap_or_else(|e| e.into_inner()).get(&key) {
        return s.clone();
    }
    let made = Arc::new(make_stencils(style, custom, size));
    let mut c = cache.lock().unwrap_or_else(|e| e.into_inner());
    if c.len() > 256 {
        c.clear();
    }
    c.insert(key, made.clone());
    made
}

fn make_stencils(style: &str, custom: &str, size: usize) -> Stencils {
    if DRAWN.contains(&style) {
        if style == "strokes" {
            let angled = (0..ANGLES).map(|a| (0..DRAWN_LEVELS).map(|l| drawn(style, l, a, size)).collect()).collect();
            return Stencils { levels: vec![], angled };
        }
        return Stencils { levels: (0..DRAWN_LEVELS).map(|l| drawn(style, l, 0, size)).collect(), angled: vec![] };
    }
    let (chars, font) = ramp(style, custom);
    let levels = chars
        .iter()
        .map(|ch| {
            if *ch == ' ' {
                return vec![0u8; size * size];
            }
            let mut c = Canvas::new(size, size);
            {
                let mut x = c.ctx();
                x.set_font(&format!("{size}px {font}"));
                x.set_fill("#ffffff");
                x.set_align(Align::Center);
                x.set_baseline(Baseline::Middle);
                x.fill_text(&ch.to_string(), size as f64 / 2.0, size as f64 / 2.0);
            }
            c.to_frame().data.chunks_exact(4).map(|p| p[3]).collect()
        })
        .collect();
    Stencils { levels, angled: vec![] }
}

/// A drawn style's stencil for `level` (0–8; 0 is empty), anti-aliased by 4×4 samples per pixel.
fn drawn(style: &str, level: usize, angle: usize, size: usize) -> Vec<u8> {
    let t = level as f64 / (DRAWN_LEVELS - 1) as f64;
    // A fixed scatter of 5×5 pixels for pixel graphics, filled in this order.
    const ORDER: [usize; 25] = [12, 6, 18, 8, 16, 2, 22, 10, 14, 0, 24, 4, 20, 7, 17, 11, 13, 1, 23, 5, 19, 3, 21, 9, 15];
    let bayer = [[0.0, 8.0, 2.0, 10.0], [12.0, 4.0, 14.0, 6.0], [3.0, 11.0, 1.0, 9.0], [15.0, 7.0, 13.0, 5.0]];
    let a = angle as f64 * PI / ANGLES as f64;
    let inside = |u: f64, v: f64| -> bool {
        if level == 0 {
            return false;
        }
        let (dx, dy) = (u - 0.5, v - 0.5);
        let r = (dx * dx + dy * dy).sqrt();
        match style {
            "blocks" => {
                // Shade blocks: a coarser and coarser checker of filled quarter-pixels.
                let cells = 8.0;
                let (cx, cy) = ((u * cells) as usize, (v * cells) as usize);
                bayer[cy % 4][cx % 4] < t * 16.0
            }
            "pixel" => {
                let n = (t * 25.0).round() as usize;
                let (cx, cy) = (((u * 5.0) as usize).min(4), ((v * 5.0) as usize).min(4));
                ORDER[..n].contains(&(cy * 5 + cx))
            }
            "quadrants" => {
                let q = (t * 4.0).round() as usize;
                let which = match (u < 0.5, v < 0.5) {
                    (true, true) => 0,
                    (false, false) => 1,
                    (false, true) => 2,
                    (true, false) => 3,
                };
                which < q
            }
            "vertical bars" => dx.abs() < t * 0.5,
            "horizontal bars" => dy.abs() < t * 0.5,
            "waveform" => (v - 0.5 - t * 0.38 * (2.0 * PI * u).sin()).abs() < 0.07,
            "pinstripe" => (u * level as f64).fract() < 0.28,
            "dither" => bayer[((v * 4.0) as usize).min(3)][((u * 4.0) as usize).min(3)] < t * 16.0,
            "shapes" => {
                let s = 0.12 + 0.38 * t;
                match level {
                    1..=3 => r < s,
                    4..=6 => dx.abs() < s && dy.abs() < s,
                    _ => dy < s && dy > -s && dx.abs() < (dy + s) / 2.0,
                }
            }
            "lines & circles" => {
                if level <= 4 {
                    dy.abs() < 0.05 && dx.abs() < 0.12 * level as f64
                } else {
                    (r - 0.1 * (level - 3) as f64 * 0.95).abs() < 0.05
                }
            }
            "halftone" => r < t.sqrt() * 0.55,
            "tech grid" => {
                let border = u < 0.06 || v < 0.06;
                let sq = dx.abs() < 0.3 * t && dy.abs() < 0.3 * t;
                let cross = level >= 6 && (dx.abs() < 0.03 || dy.abs() < 0.03) && r < 0.45;
                border || sq || cross
            }
            "strokes" => {
                let (c, s) = (a.cos(), a.sin());
                let along = dx * c + dy * s;
                let across = -dx * s + dy * c;
                along.abs() < 0.12 + 0.36 * t && across.abs() < 0.04 + 0.08 * t
            }
            "ripple" => {
                let rings = level.div_ceil(2);
                (1..=rings).any(|k| (r - k as f64 * 0.5 / (rings as f64 + 0.5)).abs() < 0.04)
            }
            _ => false,
        }
    };
    let mut out = vec![0u8; size * size];
    for y in 0..size {
        for x in 0..size {
            let mut n = 0;
            for sy in 0..4 {
                for sx in 0..4 {
                    if inside((x as f64 + (sx as f64 + 0.5) / 4.0) / size as f64, (y as f64 + (sy as f64 + 0.5) / 4.0) / size as f64) {
                        n += 1;
                    }
                }
            }
            out[y * size + x] = (n * 255 / 16) as u8;
        }
    }
    out
}

fn hash(a: u64, b: u64) -> f64 {
    let mut x = a.wrapping_mul(0x9e3779b97f4a7c15) ^ b.wrapping_add(0x632be59bd9b4e019).wrapping_mul(0xbf58476d1ce4e5b9);
    x ^= x >> 31;
    x = x.wrapping_mul(0x94d049bb133111eb);
    x ^= x >> 29;
    (x >> 11) as f64 / (1u64 << 53) as f64
}

/// One cell: where it is (in base cells), its size (in base cells), its colour and brightness, and the direction
/// of the picture's edge through it.
struct Cell {
    x: usize,
    y: usize,
    n: usize,
    rgb: [f64; 3],
    a: f64,
    l: f64,
    angle: usize,
    edge: f64,
}

/// The picture's cells: the average colour of each, merged into 2× and 4× cells where the size map says.
fn cells(img: &Frame, s: usize, p: &Params) -> (Vec<Cell>, usize, usize) {
    let (w, h) = (img.width, img.height);
    let (cols, rows) = (w.div_ceil(s), h.div_ceil(s));
    let d = &img.data;
    let avg = |x0: usize, y0: usize, n: usize| -> ([f64; 3], f64) {
        let (mut r, mut g, mut b, mut a, mut k) = (0.0, 0.0, 0.0, 0.0, 0.0);
        let step = (s * n / 6).max(1);
        let mut y = y0 * s;
        while y < h.min((y0 + n) * s) {
            let mut x = x0 * s;
            while x < w.min((x0 + n) * s) {
                let i = (y * w + x) * 4;
                r += d[i] as f64;
                g += d[i + 1] as f64;
                b += d[i + 2] as f64;
                a += d[i + 3] as f64;
                k += 1.0;
                x += step;
            }
            y += step;
        }
        if k == 0.0 { ([0.0; 3], 0.0) } else { ([r / k, g / k, b / k], a / k) }
    };
    let lum = |c: &[f64; 3]| (0.299 * c[0] + 0.587 * c[1] + 0.114 * c[2]) / 255.0;
    // Base cells first: colour, brightness.
    let base: Vec<([f64; 3], f64)> = (0..rows * cols).map(|i| avg(i % cols, i / cols, 1)).collect();
    let bl = |x: i64, y: i64| -> f64 { lum(&base[(y.clamp(0, rows as i64 - 1) as usize) * cols + x.clamp(0, cols as i64 - 1) as usize].0) };
    let map = p.str("sizeMap");
    let amt = p.num("sizeAmt");
    let mut taken = vec![false; rows * cols];
    let mut out = vec![];
    for n in [4usize, 2, 1] {
        if n > 1 && map == "off" {
            continue;
        }
        for by in (0..rows).step_by(n) {
            for bx in (0..cols).step_by(n) {
                if (0..n).any(|j| (0..n).any(|i| by + j >= rows || bx + i >= cols || taken[(by + j) * cols + bx + i])) {
                    continue;
                }
                if n > 1 {
                    // Bright (or flat) enough here for a cell this big?
                    let ls: Vec<f64> = (0..n * n).map(|q| bl((bx + q % n) as i64, (by + q / n) as i64)).collect();
                    let mean = ls.iter().sum::<f64>() / ls.len() as f64;
                    let spread = ls.iter().map(|v| (v - mean).abs()).fold(0.0, f64::max);
                    let want = if map == "brightness" { mean > 1.0 - amt * (if n == 4 { 0.5 } else { 0.8 }) } else { spread < amt * (if n == 4 { 0.08 } else { 0.18 }) };
                    if !want {
                        continue;
                    }
                }
                let (rgb, a) = avg(bx, by, n);
                let (cx, cy) = (bx as i64, by as i64);
                let gx = bl(cx + n as i64, cy) - bl(cx - 1, cy);
                let gy = bl(cx, cy + n as i64) - bl(cx, cy - 1);
                let ang = (gy.atan2(gx) + PI / 2.0).rem_euclid(PI);
                let angle = ((ang / PI * ANGLES as f64).round() as usize) % ANGLES;
                for j in 0..n {
                    for i in 0..n {
                        taken[(by + j) * cols + bx + i] = true;
                    }
                }
                out.push(Cell { x: bx, y: by, n, l: lum(&rgb), rgb, a, angle, edge: (gx * gx + gy * gy).sqrt() });
            }
        }
    }
    (out, cols, rows)
}

/// The glyph layer for one input picture (no echo): a frame and its coverage (how much glyph is over each pixel).
#[allow(clippy::too_many_arguments)]
fn layer(img: &Frame, p: &Params, s: usize, seed: u64, frame: u64) -> (Vec<[f32; 3]>, Vec<f32>) {
    let (w, h) = (img.width, img.height);
    let (cells, cols, rows) = cells(img, s, p);
    let style = p.str("chars");
    let custom = p.str("custom");
    let other = p.str("mixWith");
    let mix = if other == "none" { 0.0 } else { p.num("mix") };
    let (gamma, density, invert, hide) = (p.num("gamma"), p.num("density"), p.bool("invert"), p.num("hide"));
    let colour = p.str("colour");
    let steps: Vec<[f64; 3]> = ["c1", "c2", "c3", "c4"].iter().map(|k| hex2rgb(p.str(k))).collect();
    let ink = hex2rgb(p.str("ink"));
    let glitch = p.num("glitch");
    let by = p.str("glitchBy");
    let flicker = p.num("flicker");
    let offset = p.num("offset");
    let lines = p.num("lines");
    let mut rgb = vec![[0.0f32; 3]; w * h];
    let mut cov = vec![0.0f32; w * h];
    // Per frame: a dip for the whole picture (flicker), each strip's push (offset), each row band's glitch.
    let dip = if flicker > 0.0 && hash(seed, frame * 7 + 1) < flicker * 0.5 { 1.0 - flicker * hash(seed, frame * 7 + 2) * 0.8 } else { 1.0 };
    let strip_h = 3usize;
    let row_shift = |r: usize| -> i64 {
        if offset <= 0.0 {
            return 0;
        }
        let band = (r / strip_h) as u64;
        if hash(seed ^ 0x51, band * 131 + frame) < offset * 0.6 { ((hash(seed ^ 0x52, band * 131 + frame) - 0.5) * offset * cols as f64 * 0.6).round() as i64 } else { 0 }
    };
    let row_swap = |r: usize| -> usize {
        if lines <= 0.0 || r + 1 >= rows {
            return r;
        }
        let pair = (r / 2) as u64;
        if hash(seed ^ 0x77, pair * 37 + frame) < lines * 0.5 { if r % 2 == 0 { r + 1 } else { r - 1 } } else { r }
    };
    for c in &cells {
        let mut l = clamp(c.l + density * 0.5, 0.0, 1.0).powf(gamma);
        if invert {
            l = 1.0 - l;
        }
        if l < hide || c.a < 8.0 {
            continue;
        }
        let id = (c.y * cols + c.x) as u64;
        // How much glitch this cell gets: at random, where it's bright, along edges, or inside the cut-out.
        let drive = match by {
            "brightness" => c.l,
            "edges" => clamp(c.edge * 4.0, 0.0, 1.0),
            "cut-out" => c.a / 255.0,
            _ => 1.0,
        };
        let band = (c.y / 2) as u64;
        let glitched = glitch > 0.0 && hash(seed ^ 0x99, band * 977 + frame) < glitch * 0.35 * (0.3 + drive);
        let use_other = mix > 0.0 && hash(seed ^ 0x33, id) < mix;
        let st = stencils(if use_other { other } else { style }, custom, s * c.n);
        let levels = if st.angled.is_empty() { st.levels.len() } else { DRAWN_LEVELS };
        let mut li = ((l * levels as f64).floor() as usize).min(levels - 1);
        if glitched && hash(seed ^ 0x44, id * 13 + frame) < 0.5 {
            li = (hash(seed ^ 0x45, id * 17 + frame) * levels as f64) as usize % levels;
        }
        if flicker > 0.0 && hash(seed ^ 0x46, id * 19 + frame) < flicker * 0.15 {
            continue;
        }
        let mask = if st.angled.is_empty() { &st.levels[li] } else { &st.angled[c.angle][li] };
        let col: [f64; 3] = match colour {
            "single" => ink,
            "steps" => steps[((l * 4.0) as usize).min(3)],
            "gradient" => {
                let t = l * 3.0;
                let i = (t.floor() as usize).min(2);
                let f = t - i as f64;
                [0, 1, 2].map(|k| steps[i][k] + (steps[i + 1][k] - steps[i][k]) * f)
            }
            _ => c.rgb,
        };
        let col = col.map(|v| (v * dip) as f32);
        // Where the cell lands: its row band pushed (offset, glitch), rows swapped (line switch).
        let mut shift = row_shift(c.y) * s as i64;
        if glitched {
            shift += ((hash(seed ^ 0x55, band * 61 + frame) - 0.5) * 8.0).round() as i64 * s as i64;
        }
        let dy_row = row_swap(c.y);
        let (ox, oy) = (c.x as i64 * s as i64 + shift, dy_row as i64 * s as i64);
        let size = s * c.n;
        // A glitched cell splits its colour: red one cell right, blue one cell left.
        let split = if glitched { s as i64 } else { 0 };
        let plain = split == 0 && ox >= 0 && ox as usize + size <= w;
        for yy in 0..size {
            let py = oy + yy as i64;
            if py < 0 || py >= h as i64 {
                continue;
            }
            let row = &mask[yy * size..(yy + 1) * size];
            let base = py as usize * w;
            if plain {
                // In the frame and not split: one write per pixel.
                let start = base + ox as usize;
                for (xx, &mv) in row.iter().enumerate() {
                    if mv == 0 {
                        continue;
                    }
                    let m = mv as f32 / 255.0;
                    let i = start + xx;
                    let px = &mut rgb[i];
                    for ch in 0..3 {
                        px[ch] = px[ch] * (1.0 - m) + col[ch] * m;
                    }
                    cov[i] = cov[i].max(m);
                }
                continue;
            }
            for (xx, &mv) in row.iter().enumerate() {
                if mv == 0 {
                    continue;
                }
                let m = mv as f32 / 255.0;
                for (ch, dx) in [(0usize, split), (1, 0), (2, -split)] {
                    let px = (ox + xx as i64 + dx).rem_euclid(w as i64) as usize;
                    let i = base + px;
                    rgb[i][ch] = rgb[i][ch] * (1.0 - m) + col[ch] * m;
                    if ch == 1 {
                        cov[i] = cov[i].max(m);
                    }
                }
            }
        }
    }
    (rgb, cov)
}

fn run(img: Frame, p: &Params, c: &mut Ctx) -> Frame {
    let (w, h) = (img.width, img.height);
    let s = js_round(p.num("cell") * c.k).max(3.0) as usize;
    let seed = (c.rng() * 4294967296.0) as u64;
    let frame = c.frame.max(0.0) as u64;
    // Stepped time: hold the picture from the start of each step.
    let step = js_round(p.num("step")).max(1.0) as u64;
    let back = (frame % step) as usize;
    let input = if back > 0 { c.history(back).unwrap_or_else(|| img.clone()) } else { img.clone() };
    let held = frame - back as u64;
    let (mut rgb, mut cov) = layer(&input, p, s, seed, held);
    // Echo: earlier pictures' glyphs, fainter, where the current ones aren't.
    let echo = js_round(p.num("echo")).max(0.0) as usize;
    for n in 1..=echo {
        let Some(prev) = c.history(back + n * step as usize) else { break };
        let (er, ec) = layer(&prev, p, s, seed, held.saturating_sub(n as u64 * step));
        let fade = (0.6 * (1.0 - n as f64 / (echo + 1) as f64)) as f32;
        for i in 0..w * h {
            let e = ec[i] * fade;
            if e > cov[i] {
                let m = e - cov[i];
                for k in 0..3 {
                    rgb[i][k] = rgb[i][k] * (1.0 - m) + er[i][k] * m;
                }
                cov[i] = e;
            }
        }
    }
    // Onto the background, then blended over the original by Amount.
    let bg = p.str("bg");
    let bgc = hex2rgb(p.str("bgColor"));
    let blend = p.str("blend");
    let amount = p.num("amount");
    let lines = p.num("lines");
    // The background and blend, decided once.
    let bgm = match bg {
        "picture" => 1u8,
        "dim picture" => 2,
        "transparent" => 3,
        "colour" => 4,
        _ => 0,
    };
    let bm = match blend {
        "screen" => 1u8,
        "add" => 2,
        "multiply" => 3,
        "difference" => 4,
        _ => 0,
    };
    let (amt, dark) = (amount as f32, 1.0 - lines as f32 * 0.3);
    let bgf = [bgc[0] as f32, bgc[1] as f32, bgc[2] as f32];
    let mut out = img.clone();
    out.data.par_chunks_mut(w * 4).zip(img.data.par_chunks(w * 4)).zip(rgb.par_chunks(w)).zip(cov.par_chunks(w)).enumerate().for_each(|(y, (((orow, irow), grow), crow))| {
        let scan = lines > 0.0 && y % 2 == 1;
        for (((op, o), g), &m) in orow.chunks_exact_mut(4).zip(irow.chunks_exact(4)).zip(grow).zip(crow) {
            let of = [o[0] as f32, o[1] as f32, o[2] as f32];
            let base: [f32; 3] = match bgm {
                1 => of,
                2 => [of[0] * 0.3, of[1] * 0.3, of[2] * 0.3],
                3 | 0 => [0.0; 3],
                _ => bgf,
            };
            let mut px = base;
            if m > 0.0 {
                let inv = 1.0 / m.max(1e-6) * m.min(1.0);
                for k in 0..3 {
                    let glyph = g[k] * inv;
                    let under = base[k];
                    let over = match bm {
                        1 => 255.0 - (255.0 - under) * (255.0 - glyph) / 255.0,
                        2 => (under + glyph).min(255.0),
                        3 => under * glyph / 255.0,
                        4 => (under - glyph).abs(),
                        _ => glyph,
                    };
                    px[k] = under + (over - under) * m;
                }
            }
            // Scanlines with the line switch: every other pixel row a little darker.
            if scan {
                for v in &mut px {
                    *v *= dark;
                }
            }
            for k in 0..3 {
                op[k] = ((of[k] + (px[k] - of[k]) * amt).clamp(0.0, 255.0) + 0.5) as u8;
            }
            if bgm == 3 {
                let a = (m * 255.0).min(o[3] as f32);
                op[3] = ((o[3] as f32 + (a - o[3] as f32) * amt).clamp(0.0, 255.0) + 0.5) as u8;
            }
        }
    });    out
}
/// An old ASCII effect's settings: its colour switch becomes the colour mode (the rest keep their keys).
pub fn upgrade(kind: &str, v: &model::Obj) -> Option<(String, model::Obj)> {
    if kind != "ascii" || v.contains_key("colour") || !v.contains_key("colorize") {
        return None;
    }
    let mut o = v.clone();
    let on = o.remove("colorize").and_then(|x| x.as_bool()).unwrap_or(true);
    o.insert("colour".into(), serde_json::json!(if on { "picture" } else { "single" }));
    Some(("ascii".into(), o))
}

pub fn defs() -> Vec<EffectDef> {
    let mut with_none = vec!["none"];
    with_none.extend(STYLES);
    vec![EffectDef::new(
        "ascii",
        "Glyphs",
        vec![
            enum_p("chars", "Style", &STYLES, "classic"),
            text("custom", "Custom glyphs", " .:-=+*#%@"),
            enum_p("mixWith", "Mix with", &with_none, "none"),
            num("mix", "Style mix", 0.0, 1.0, 0.3, 0.01),
            num("cell", "Cell size", 4.0, 64.0, 12.0, 1.0),
            enum_p("sizeMap", "Bigger cells", &["off", "brightness", "detail"], "off"),
            num("sizeAmt", "Bigger cells amount", 0.0, 1.0, 0.5, 0.01),
            num("gamma", "Gamma", 0.3, 3.0, 1.0, 0.01),
            num("density", "Density", -1.0, 1.0, 0.0, 0.01),
            boolean("invert", "Invert", false),
            num("hide", "Hide below", 0.0, 1.0, 0.0, 0.01),
            enum_p("colour", "Colour", &["picture", "single", "steps", "gradient"], "picture"),
            color("ink", "Ink", "#ffffff"),
            color("c1", "Step 1", "#0b0c22"),
            color("c2", "Step 2", "#3e2bff"),
            color("c3", "Step 3", "#ff45d6"),
            color("c4", "Step 4", "#ffffff"),
            enum_p("bg", "Background", &["black", "transparent", "picture", "dim picture", "colour"], "black"),
            color("bgColor", "Background colour", "#000000"),
            enum_p("blend", "Blend", &["normal", "screen", "add", "multiply", "difference"], "normal"),
            num("amount", "Amount", 0.0, 1.0, 1.0, 0.01),
            num("glitch", "Glitch", 0.0, 1.0, 0.0, 0.01),
            enum_p("glitchBy", "Glitch where", &["random", "brightness", "edges", "cut-out"], "random"),
            num("offset", "Strip offset", 0.0, 1.0, 0.0, 0.01),
            num("echo", "Echo frames", 0.0, 4.0, 0.0, 1.0),
            num("step", "Step frames", 1.0, 12.0, 1.0, 1.0),
            num("flicker", "Flicker", 0.0, 1.0, 0.0, 0.01),
            num("lines", "Line switch", 0.0, 1.0, 0.0, 0.01),
        ],
        run,
    )
    .temporal(64)]
}

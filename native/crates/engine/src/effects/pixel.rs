//! Pure pixel-maths effects (effects/pixel.ts): pixel sort, datamosh, RGB split, slices, mirror, crush, grain.

use crate::effect::{Ctx, EffectDef, Source};
use crate::frame::{Frame, u8c};
use crate::params::*;
use crate::rng::Rng;
use crate::util::*;
use std::f64::consts::PI;

// ---------- pixel sort ----------

fn key_of(v: u32, key: &str) -> u8 {
    let (r, g, b) = ((v & 255) as f64, ((v >> 8) & 255) as f64, ((v >> 16) & 255) as f64);
    match key {
        "hue" => {
            let mx = r.max(g).max(b);
            let mn = r.min(g).min(b);
            let d = mx - mn;
            if d == 0.0 {
                return 0;
            }
            let mut h = if mx == r {
                ((g - b) / d) % 6.0
            } else if mx == g {
                (b - r) / d + 2.0
            } else {
                (r - g) / d + 4.0
            };
            h *= 42.5;
            if h < 0.0 {
                h += 255.0;
            }
            to_i32(h) as u8
        }
        "red" => r as u8,
        "blue" => b as u8,
        _ => (((v & 255) * 77 + ((v >> 8) & 255) * 150 + ((v >> 16) & 255) * 29) >> 8) as u8,
    }
}

/// Scratch for sort_runs: a key histogram and a run's values.
pub struct SortScratch {
    counts: Vec<i32>,
    starts: Vec<i32>,
    tmp: Vec<u32>,
}
pub fn sort_scratch(l: usize) -> SortScratch {
    SortScratch { counts: vec![0; 257], starts: vec![0; 257], tmp: vec![0; l] }
}

/// Sort each run of pixels whose key is within [lo, hi]: by key, ties by pixel value (ascending; `rev` flips
/// the run). `max_run` None is unlimited (no RNG read).
#[allow(clippy::too_many_arguments)]
pub fn sort_runs(u: &mut [u32], idx: &[usize], keys: &[u8], l: usize, lo: usize, hi: usize, max_run: Option<f64>, rng: &mut Rng, rev: bool, s: &mut SortScratch) {
    let mut i = 0;
    while i < l {
        if (keys[i] as usize) < lo || keys[i] as usize > hi {
            i += 1;
            continue;
        }
        let lim = match max_run {
            None => l,
            Some(m) => i + (m * (0.3 + rng.next() * 0.7)).floor().max(2.0) as usize,
        };
        let mut j = i;
        while j < l && j < lim && keys[j] as usize >= lo && keys[j] as usize <= hi {
            j += 1;
        }
        let len = j - i;
        if len > 1 && len <= 48 {
            // Short runs: sort (key, value) pairs directly, the same order as the buckets give, without walking
            // the whole key range.
            let mut pairs = [0u64; 48];
            for t in 0..len {
                pairs[t] = ((keys[i + t] as u64) << 32) | u[idx[i + t]] as u64;
            }
            pairs[..len].sort_unstable();
            for t in 0..len {
                u[idx[i + t]] = pairs[if rev { len - 1 - t } else { t }] as u32;
            }
        } else if len > 1 {
            for c in &mut s.counts[lo..hi + 2] {
                *c = 0;
            }
            for t in 0..len {
                s.counts[keys[i + t] as usize + 1] += 1;
            }
            s.starts[lo] = 0;
            for q in lo..=hi {
                s.starts[q + 1] = s.starts[q] + s.counts[q + 1];
            }
            s.counts[lo..hi + 2].copy_from_slice(&s.starts[lo..hi + 2]);
            for t in 0..len {
                let kq = keys[i + t] as usize;
                s.tmp[s.counts[kq] as usize] = u[idx[i + t]];
                s.counts[kq] += 1;
            }
            for q in lo..=hi {
                let (a, b) = (s.starts[q] as usize, s.starts[q + 1] as usize);
                if b - a >= 2 {
                    s.tmp[a..b].sort_unstable();
                }
            }
            for t in 0..len {
                u[idx[i + t]] = s.tmp[if rev { len - 1 - t } else { t }];
            }
        }
        i = j;
    }
}

/// key_of with the key chosen once.
fn key_fn(key: &str) -> fn(u32) -> u8 {
    match key {
        "hue" => |v| key_of(v, "hue"),
        "red" => |v| (v & 255) as u8,
        "blue" => |v| ((v >> 16) & 255) as u8,
        _ => |v| (((v & 255) * 77 + ((v >> 8) & 255) * 150 + ((v >> 16) & 255) * 29) >> 8) as u8,
    }
}

fn pixelsort(mut img: Frame, p: &Params, c: &mut Ctx) -> Frame {
    let (w, h) = (img.width, img.height);
    let mut u = img.to_u32();
    let (lo, hi) = (p.num("lo").min(p.num("hi")) as usize, p.num("lo").max(p.num("hi")) as usize);
    let vert = p.is("dir", "vertical");
    let (l, n) = if vert { (h, w) } else { (w, h) };
    let mut keys = vec![0u8; l];
    let idx: Vec<usize> = (0..l).collect();
    let mut scratch = sort_scratch(l);
    let max_run = if p.num("chunk") > 0.0 { Some(js_round(p.num("chunk") * c.k).max(2.0)) } else { None };
    let key = key_fn(p.str("key"));
    let rev = p.bool("rev");
    if !vert {
        for row in u.chunks_exact_mut(w) {
            for (k, v) in keys.iter_mut().zip(row.iter()) {
                *k = key(*v);
            }
            sort_runs(row, &idx, &keys, l, lo, hi, max_run, &mut c.rng, rev, &mut scratch);
        }
    } else {
        // Columns in groups of 16, gathered a cache line at a time, sorted in order (the RNG is read in column
        // order, as before), then put back.
        const G: usize = 16;
        let mut cols = vec![0u32; G * h];
        let mut x0 = 0;
        while x0 < n {
            let g = G.min(n - x0);
            for y in 0..h {
                for (j, v) in u[y * w + x0..y * w + x0 + g].iter().enumerate() {
                    cols[j * h + y] = *v;
                }
            }
            for j in 0..g {
                let col = &mut cols[j * h..(j + 1) * h];
                for (k, v) in keys.iter_mut().zip(col.iter()) {
                    *k = key(*v);
                }
                sort_runs(col, &idx, &keys, l, lo, hi, max_run, &mut c.rng, rev, &mut scratch);
            }
            for y in 0..h {
                for (j, v) in u[y * w + x0..y * w + x0 + g].iter_mut().enumerate() {
                    *v = cols[j * h + y];
                }
            }
            x0 += g;
        }
    }
    img = Frame::from_u32(w, h, &u);
    img
}

// ---------- datamosh ----------

pub struct MoshField {
    pub b: usize,
    pub bw: usize,
    pub bh: usize,
    pub vx: Vec<i16>,
    pub vy: Vec<i16>,
    pub act: Vec<u8>,
}

/// Datamosh's per-block motion (whole pixels) and which blocks are hit; the RNG is read in a fixed order.
pub fn mosh_field(img: &Frame, p: &Params, k: f64, rng: &mut Rng, sources: &[Source]) -> MoshField {
    let (w, h) = (img.width, img.height);
    let b = js_round(p.num("block") * k).max(4.0) as usize;
    let (bw, bh) = (w.div_ceil(b), h.div_ceil(b));
    let nb = bw * bh;
    let motion = p.num("motion");
    let md: &[u8] = if motion < 0.0 || sources.is_empty() { &img.data } else { &sources[wrap(motion as i64, sources.len() as i64) as usize].frame.data };
    let lum = |x: f64, y: f64| -> f64 {
        let x = clamp(to_i32(x) as f64, 0.0, w as f64 - 1.0) as usize;
        let y = clamp(to_i32(y) as f64, 0.0, h as f64 - 1.0) as usize;
        let o = (y * w + x) * 4;
        md[o] as f64 * 0.299 + md[o + 1] as f64 * 0.587 + md[o + 2] as f64 * 0.114
    };
    let gs = 4usize;
    let gxn = bw.div_ceil(gs) + 2;
    let gyn = bh.div_ceil(gs) + 2;
    let mut nx = vec![0f32; gxn * gyn];
    let mut ny = vec![0f32; gxn * gyn];
    for i in 0..nx.len() {
        nx[i] = (rng.next() * 2.0 - 1.0) as f32;
        ny[i] = (rng.next() * 2.0 - 1.0) as f32;
    }
    let noise = |arr: &[f32], fx: f64, fy: f64| -> f64 {
        let (ix, iy) = (to_i32(fx) as usize, to_i32(fy) as usize);
        let (tx, ty) = (fx - ix as f64, fy - iy as f64);
        let a = arr[iy * gxn + ix] as f64;
        let bb = arr[iy * gxn + ix + 1] as f64;
        let c = arr[(iy + 1) * gxn + ix] as f64;
        let d = arr[(iy + 1) * gxn + ix + 1] as f64;
        (a * (1.0 - tx) + bb * tx) * (1.0 - ty) + (c * (1.0 - tx) + d * tx) * ty
    };
    let mut gx = vec![0f32; nb];
    let mut gy = vec![0f32; nb];
    let mut mg = 1e-3f64;
    let bf = b as f64;
    for by in 0..bh {
        for bx in 0..bw {
            let (cx, cy, hh, i) = (bx as f64 * bf + bf / 2.0, by as f64 * bf + bf / 2.0, bf / 2.0, by * bw + bx);
            gx[i] = (lum(cx + hh, cy) - lum(cx - hh, cy)) as f32;
            gy[i] = (lum(cx, cy + hh) - lum(cx, cy - hh)) as f32;
            mg = mg.max(hypot(gx[i] as f64, gy[i] as f64));
        }
    }
    let (drift, sw) = (p.num("drift") * k, p.num("swirl"));
    let mut vx = vec![0i16; nb];
    let mut vy = vec![0i16; nb];
    let mut act = vec![0u8; nb];
    for by in 0..bh {
        for bx in 0..bw {
            let i = by * bw + bx;
            let (fx, fy) = (bx as f64 / gs as f64, by as f64 / gs as f64);
            vx[i] = js_round(((1.0 - sw) * gx[i] as f64 / mg + sw * noise(&nx, fx, fy)) * drift) as i16;
            vy[i] = js_round(((1.0 - sw) * gy[i] as f64 / mg + sw * noise(&ny, fx, fy)) * drift) as i16;
            act[i] = if rng.next() < p.num("amount") { 1 } else { 0 };
        }
    }
    MoshField { b, bw, bh, vx, vy, act }
}

fn datamosh(img: Frame, p: &Params, c: &mut Ctx) -> Frame {
    let (w, h) = (img.width, img.height);
    let f = mosh_field(&img, p, c.k, &mut c.rng, c.sources);
    let mut cur = img.to_u32();
    let mut nxt = vec![0u32; cur.len()];
    let mut i = 0.0;
    while i < p.num("frames") {
        nxt.copy_from_slice(&cur);
        for by in 0..f.bh {
            for bx in 0..f.bw {
                let bi = by * f.bw + bx;
                if f.act[bi] == 0 {
                    continue;
                }
                let (dx, dy) = (f.vx[bi] as i64, f.vy[bi] as i64);
                if dx == 0 && dy == 0 {
                    continue;
                }
                let (x0, y0) = (bx * f.b, by * f.b);
                let (x1, y1) = (w.min(x0 + f.b), h.min(y0 + f.b));
                // Inside the frame the block's source is one run per row; at an edge it wraps pixel by pixel.
                let inside = x0 as i64 - dx >= 0 && x1 as i64 - dx <= w as i64;
                for y in y0..y1 {
                    let sy = wrap(y as i64 - dy, h as i64) as usize * w;
                    let row = y * w;
                    if inside {
                        let s0 = (sy as i64 + x0 as i64 - dx) as usize;
                        nxt[row + x0..row + x1].copy_from_slice(&cur[s0..s0 + (x1 - x0)]);
                    } else {
                        for x in x0..x1 {
                            nxt[row + x] = cur[sy + wrap(x as i64 - dx, w as i64) as usize];
                        }
                    }
                }
            }
        }
        std::mem::swap(&mut cur, &mut nxt);
        i += 1.0;
    }
    Frame::from_u32(w, h, &cur)
}

// ---------- RGB split ----------

fn rgb(img: Frame, p: &Params, c: &mut Ctx) -> Frame {
    let (w, h) = (img.width as i64, img.height as i64);
    let s = &img.data;
    let mut o = vec![0u8; s.len()];
    let r = |v: f64| js_round(v * c.k) as i64;
    let (rx, ry, bx, by) = (r(p.num("rx")), r(p.num("ry")), r(p.num("bx")), r(p.num("by")));
    let (wu, row) = (w as usize, w as usize * 4);
    // Channel `ch` of row `dst` from row `src` shifted right by `sh` (wrapping): two runs, no per-pixel modulo.
    let shift = |o: &mut [u8], dst: usize, src: usize, sh: i64, ch: usize| {
        let k = wrap(sh, w) as usize;
        let (d, s) = (&mut o[dst * row..(dst + 1) * row], &s[src * row..(src + 1) * row]);
        for x in 0..k {
            d[x * 4 + ch] = s[(wu - k + x) * 4 + ch];
        }
        for x in k..wu {
            d[x * 4 + ch] = s[(x - k) * 4 + ch];
        }
    };
    for y in 0..h {
        let i = (y * w * 4) as usize;
        o[i..i + row].copy_from_slice(&s[i..i + row]);
        shift(&mut o, y as usize, wrap(y - ry, h) as usize, rx, 0);
        shift(&mut o, y as usize, wrap(y - by, h) as usize, bx, 2);
    }
    Frame::from_data(img.width, img.height, o)
}

// ---------- slice shift ----------

fn slices(mut img: Frame, p: &Params, c: &mut Ctx) -> Frame {
    let (w, h) = (img.width, img.height);
    let src = img.to_u32();
    let s8 = img.data.clone();
    let mut u = src.clone();
    let max_h = (p.num("height") * c.k).max(1.0);
    let max_s = p.num("shift") * c.k;
    let mode = p.str("mode").to_string();
    let mut y = 0usize;
    while y < h {
        let hh = js_round((0.15 + c.rng.next() * 0.85) * max_h).max(1.0) as usize;
        let hit = c.rng.next() < p.num("prob");
        let sh = js_round((c.rng.next() * 2.0 - 1.0) * max_s) as i64;
        if hit {
            let ye = h.min(y + hh);
            for yy in y..ye {
                let row = yy * w;
                match mode.as_str() {
                    "shift" => {
                        for x in 0..w {
                            u[row + x] = src[row + wrap(x as i64 - sh, w as i64) as usize];
                        }
                    }
                    "rgb split" => {
                        for x in 0..w {
                            let i = (row + x) * 4;
                            img.data[i] = s8[(row + wrap(x as i64 - sh, w as i64) as usize) * 4];
                            img.data[i + 2] = s8[(row + wrap(x as i64 + sh, w as i64) as usize) * 4 + 2];
                        }
                    }
                    _ => {
                        let r0 = y * w;
                        for x in 0..w {
                            u[row + x] = src[r0 + wrap(x as i64 - sh, w as i64) as usize];
                        }
                    }
                }
            }
        }
        y += hh;
    }
    if mode == "rgb split" { img } else { Frame::from_u32(w, h, &u) }
}

// ---------- mirror / kaleido ----------

fn mirror(img: Frame, p: &Params, _: &mut Ctx) -> Frame {
    let (w, h) = (img.width, img.height);
    let s = img.to_u32();
    let mut u = s.clone();
    let m = p.str("mode");
    if m == "kaleido" {
        let (cx, cy) = (w as f64 / 2.0, h as f64 / 2.0);
        let wedge = (PI * 2.0) / p.num("seg");
        let rot = (p.num("rot") * PI) / 180.0;
        let z = 1.0 / p.num("zoom");
        for y in 0..h {
            for x in 0..w {
                let (dx, dy) = (x as f64 - cx, y as f64 - cy);
                let r = hypot(dx, dy) * z;
                let mut a = dy.atan2(dx) + rot;
                a = ((a % wedge) + wedge) % wedge;
                if a > wedge / 2.0 {
                    a = wedge - a;
                }
                u[y * w + x] = s[reflect(cy + r * a.sin(), h) * w + reflect(cx + r * a.cos(), w)];
            }
        }
        return Frame::from_u32(w, h, &u);
    }
    let (hw, hh) = (w as f64 / 2.0, h as f64 / 2.0);
    for y in 0..h {
        for x in 0..w {
            let (mut sx, mut sy) = (x, y);
            let (xf, yf) = (x as f64, y as f64);
            match m {
                "left → right" => {
                    if xf >= hw {
                        sx = w - 1 - x;
                    }
                }
                "right → left" => {
                    if xf < hw {
                        sx = w - 1 - x;
                    }
                }
                "top → bottom" => {
                    if yf >= hh {
                        sy = h - 1 - y;
                    }
                }
                "bottom → top" => {
                    if yf < hh {
                        sy = h - 1 - y;
                    }
                }
                "quad" => {
                    if xf >= hw {
                        sx = w - 1 - x;
                    }
                    if yf >= hh {
                        sy = h - 1 - y;
                    }
                }
                _ => {}
            }
            u[y * w + x] = s[sy * w + sx];
        }
    }
    Frame::from_u32(w, h, &u)
}

// ---------- crush ----------

fn crush(mut img: Frame, p: &Params, c: &mut Ctx) -> Frame {
    let (w, h) = (img.width, img.height);
    let d = &mut img.data;
    let b = js_round(p.num("block") * c.k).max(1.0) as usize;
    if b > 1 {
        let mut y0 = 0;
        while y0 < h {
            let mut x0 = 0;
            while x0 < w {
                let (x1, y1) = (w.min(x0 + b), h.min(y0 + b));
                let (mut r, mut g, mut bl, mut n) = (0.0, 0.0, 0.0, 0.0);
                for y in y0..y1 {
                    for x in x0..x1 {
                        let i = (y * w + x) * 4;
                        r += d[i] as f64;
                        g += d[i + 1] as f64;
                        bl += d[i + 2] as f64;
                        n += 1.0;
                    }
                }
                let (r, g, bl) = (u8c(r / n), u8c(g / n), u8c(bl / n));
                for y in y0..y1 {
                    for x in x0..x1 {
                        let i = (y * w + x) * 4;
                        d[i] = r;
                        d[i + 1] = g;
                        d[i + 2] = bl;
                    }
                }
                x0 += b;
            }
            y0 += b;
        }
    }
    if p.bool("mono") {
        for px in d.chunks_exact_mut(4) {
            let l = u8c(px[0] as f64 * 0.299 + px[1] as f64 * 0.587 + px[2] as f64 * 0.114);
            px[0] = l;
            px[1] = l;
            px[2] = l;
        }
    }
    if p.num("levels") < 64.0 {
        let st = 255.0 / (p.num("levels") - 1.0);
        for px in d.chunks_exact_mut(4) {
            for v in &mut px[..3] {
                *v = u8c(js_round(*v as f64 / st) * st);
            }
        }
    }
    img
}

// ---------- grain and scanlines ----------

fn noise(mut img: Frame, p: &Params, c: &mut Ctx) -> Frame {
    let (w, h) = (img.width, img.height);
    let sp = js_round(p.num("spacing") * c.k).max(2.0) as usize;
    let g = p.num("grain") * 140.0;
    let mono = p.bool("mono");
    let scan = p.num("scan");
    for (y, row) in img.data.chunks_exact_mut(w * 4).enumerate().take(h) {
        let dark = if y % sp == 0 { 1.0 - scan } else { 1.0 };
        for d in row.chunks_exact_mut(4) {
            if mono {
                let n = (c.rng.next() - 0.5) * g;
                d[0] = u8c((d[0] as f64 + n) * dark);
                d[1] = u8c((d[1] as f64 + n) * dark);
                d[2] = u8c((d[2] as f64 + n) * dark);
            } else {
                d[0] = u8c((d[0] as f64 + (c.rng.next() - 0.5) * g) * dark);
                d[1] = u8c((d[1] as f64 + (c.rng.next() - 0.5) * g) * dark);
                d[2] = u8c((d[2] as f64 + (c.rng.next() - 0.5) * g) * dark);
            }
        }
    }
    img
}

pub fn defs() -> Vec<EffectDef> {
    vec![
        EffectDef::new(
            "datamosh",
            "Datamosh",
            vec![
                num("block", "Macroblock", 4.0, 64.0, 16.0, 1.0),
                num("amount", "Blocks hit", 0.0, 1.0, 0.4, 0.01),
                num("drift", "Motion", 0.0, 40.0, 7.0, 1.0),
                num("frames", "Frames", 1.0, 14.0, 6.0, 1.0),
                num("swirl", "Chaos", 0.0, 1.0, 0.35, 0.01),
                source("motion", "Motion from", -1.0, true),
            ],
            datamosh,
        ),
        // (jpeg sits between datamosh and pixelsort in the menu; see effects/mod.rs)
        EffectDef::new(
            "pixelsort",
            "Pixel sort",
            vec![
                enum_p("dir", "Direction", &["vertical", "horizontal"], "vertical"),
                enum_p("key", "Sort by", &["brightness", "hue", "red", "blue"], "brightness"),
                num("lo", "Threshold low", 0.0, 255.0, 70.0, 1.0),
                num("hi", "Threshold high", 0.0, 255.0, 205.0, 1.0),
                num("chunk", "Max streak", 0.0, 800.0, 0.0, 1.0),
                boolean("rev", "Reverse", false),
            ],
            pixelsort,
        ),
        EffectDef::new(
            "rgb",
            "RGB split",
            vec![
                num("rx", "Red X", -120.0, 120.0, 14.0, 1.0),
                num("ry", "Red Y", -120.0, 120.0, 0.0, 1.0),
                num("bx", "Blue X", -120.0, 120.0, -10.0, 1.0),
                num("by", "Blue Y", -120.0, 120.0, 4.0, 1.0),
            ],
            rgb,
        ),
        EffectDef::new(
            "slices",
            "Slice shift",
            vec![
                enum_p("mode", "Mode", &["shift", "rgb split", "smear"], "shift"),
                num("prob", "Bands hit", 0.0, 1.0, 0.35, 0.01),
                num("shift", "Max shift", 0.0, 500.0, 90.0, 1.0),
                num("height", "Band height", 2.0, 160.0, 26.0, 1.0),
            ],
            slices,
        ),
        EffectDef::new(
            "mirror",
            "Mirror / kaleido",
            vec![
                enum_p("mode", "Mode", &["left → right", "right → left", "top → bottom", "bottom → top", "quad", "kaleido"], "left → right"),
                num("seg", "Segments", 2.0, 16.0, 6.0, 1.0),
                num("rot", "Rotate°", 0.0, 360.0, 0.0, 1.0),
                num("zoom", "Zoom", 0.4, 2.5, 1.0, 0.01),
            ],
            mirror,
        ),
    ]
}

pub fn defs_tail() -> Vec<EffectDef> {
    vec![
        EffectDef::new(
            "crush",
            "Crush",
            vec![num("block", "Pixel size", 1.0, 48.0, 1.0, 1.0), num("levels", "Colour levels", 2.0, 64.0, 64.0, 1.0), boolean("mono", "Black and white", false)],
            crush,
        ),
        EffectDef::new(
            "noise",
            "Grain + scanlines",
            vec![
                num("grain", "Grain", 0.0, 1.0, 0.12, 0.01),
                num("scan", "Scanlines", 0.0, 1.0, 0.25, 0.01),
                num("spacing", "Line spacing", 2.0, 10.0, 3.0, 1.0),
                boolean("mono", "Mono grain", true),
            ],
            noise,
        ),
    ]
}

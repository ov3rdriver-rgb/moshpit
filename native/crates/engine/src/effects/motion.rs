//! Motion effects (effects/motion.ts): Transform and Wave move a still; Feedback and Datamosh bleed are temporal.

use crate::canvas::Canvas;
use crate::effect::{Ctx, EffectDef};
use crate::frame::Frame;
use crate::params::*;
use crate::rng::{Rng, hash_str};
use crate::util::*;
use rayon::prelude::*;
use std::f64::consts::PI;

fn transform(img: Frame, p: &Params, _: &mut Ctx) -> Frame {
    let (w, h) = (img.width as f64, img.height as f64);
    let src = Canvas::from_frame(&img);
    let mut cv = Canvas::new(img.width, img.height);
    {
        let mut x = cv.ctx();
        let zoom = p.num("zoom");
        // Wrap: tile the frame so moving it never shows an empty edge.
        let tiles = if p.is("edge", "wrap") { (1.0f64).max(1.0 / zoom).ceil() as i64 + 1 } else { 0 };
        x.translate(w / 2.0, h / 2.0);
        x.rotate((p.num("rot") * PI) / 180.0);
        x.scale(zoom, zoom);
        let (ox, oy) = if tiles > 0 { (wrapf(p.num("x") * w, w), wrapf(p.num("y") * h, h)) } else { (p.num("x") * w, p.num("y") * h) };
        for ty in -tiles..=tiles {
            for tx in -tiles..=tiles {
                x.draw_image(&src.pix, -w / 2.0 + ox + tx as f64 * w, -h / 2.0 + oy + ty as f64 * h);
            }
        }
    }
    cv.to_frame()
}

fn wave(img: Frame, p: &Params, c: &mut Ctx) -> Frame {
    let (w, h) = (img.width, img.height);
    let s = img.to_u32();
    let mut o = vec![0u32; w * h];
    let amp = p.num("amount") * c.k;
    let len = (p.num("size") * c.k).max(1.0);
    let ph = p.num("phase") * 2.0 * PI;
    if p.is("dir", "horizontal") {
        for y in 0..h {
            let d = js_round(amp * ((2.0 * PI * y as f64) / len + ph).sin()) as i64;
            for x in 0..w {
                o[y * w + x] = s[y * w + wrap(x as i64 - d, w as i64) as usize];
            }
        }
    } else {
        for x in 0..w {
            let d = js_round(amp * ((2.0 * PI * x as f64) / len + ph).sin()) as i64;
            for y in 0..h {
                o[y * w + x] = s[wrap(y as i64 - d, h as i64) as usize * w + x];
            }
        }
    }
    Frame::from_u32(w, h, &o)
}

/// Where a carrying effect continues from: its newest output within `back` frames, and how many frames ago.
fn carry_from(back: usize, c: &Ctx) -> Option<(Frame, usize)> {
    (1..=back).find_map(|m| c.previous(m).map(|f| (f, m)))
}

/// Earlier inputs, oldest first, ending with the current one (skipping frames before the clip starts).
fn inputs(img: &Frame, back: usize, c: &Ctx) -> Vec<Frame> {
    let mut out: Vec<Frame> = (1..=back).rev().filter_map(|n| c.history(n)).collect();
    out.push(img.clone());
    out
}

const FB_BLENDS: [&str; 4] = ["trails", "screen", "lighter", "difference"];

fn feedback(img: Frame, p: &Params, c: &mut Ctx) -> Frame {
    let (w, h) = (img.width as f64, img.height as f64);
    let back = js_round(p.num("frames")).max(1.0) as usize;
    let carry = carry_from(back, c);
    let gap = carry.as_ref().map(|(_, m)| inputs(&img, m - 1, c));
    let carried = matches!((&carry, &gap), (Some((_, m)), Some(g)) if g.len() == *m);
    let steps = if carried { gap.unwrap() } else { inputs(&img, back, c) };
    let mut out = Canvas::from_frame(if carried { &carry.as_ref().unwrap().0 } else { &steps[0] });
    for cur in steps.iter().skip(if carried { 0 } else { 1 }) {
        let mut cv = Canvas::new(img.width, img.height);
        let cur = Canvas::from_frame(cur);
        {
            let mut x = cv.ctx();
            x.draw_image(&cur.pix, 0.0, 0.0);
            if !p.is("op", "trails") {
                x.set_composite(p.str("op"));
            }
            x.save();
            x.translate(w / 2.0 + p.num("dx") * c.k, h / 2.0 + p.num("dy") * c.k);
            x.rotate((p.num("rot") * PI) / 180.0);
            let s = 1.0 + p.num("zoom") / 100.0;
            x.scale(s, s);
            x.set_alpha(p.num("amount"));
            x.draw_image(&out.pix, -w / 2.0, -h / 2.0);
            x.restore();
        }
        out = cv;
    }
    out.to_frame()
}

/// Luma at 1/`s` size, for block matching.
fn small_luma(f: &Frame, s: usize) -> (usize, usize, Vec<f32>) {
    let (w, h) = ((f.width / s).max(1), (f.height / s).max(1));
    let mut o = vec![0f32; w * h];
    for y in 0..h {
        for x in 0..w {
            let i = (y * s * f.width + x * s) * 4;
            o[y * w + x] = (f.data[i] as f64 * 0.3 + f.data[i + 1] as f64 * 0.59 + f.data[i + 2] as f64 * 0.11) as f32;
        }
    }
    (w, h, o)
}

/// Block motion from `a` to `b`: for each B×B block of `b`, the offset (in steps of `s` px) of its best match in `a`.
pub fn motion_field(a: &Frame, b: &Frame, bsz: usize, r: usize, s: usize) -> Vec<i16> {
    let (w, h) = (b.width, b.height);
    let (law, lah, la) = small_luma(a, s);
    let (lbw, lbh, lb) = small_luma(b, s);
    let bw = js_round(bsz as f64 / s as f64).max(1.0) as usize;
    let r = js_round(r as f64 / s as f64).max(1.0) as i64;
    let mut field = vec![0i16; w.div_ceil(bsz) * h.div_ceil(bsz) * 2];
    let mut bi = 0;
    let mut by = 0;
    while by < h {
        let mut bx = 0;
        while bx < w {
            let (cx, cy) = (bx / s, by / s);
            let (mut best, mut vx, mut vy) = (f64::INFINITY, 0i64, 0i64);
            for dy in -r..=r {
                for dx in -r..=r {
                    let mut e = 0.0f64;
                    let mut y = 0;
                    while y < bw && e < best {
                        for x in 0..bw {
                            let (px, py) = (cx + x, cy + y);
                            if px >= lbw || py >= lbh {
                                continue;
                            }
                            let ai = wrap(py as i64 + dy, lah as i64) as usize * law + wrap(px as i64 + dx, law as i64) as usize;
                            e += (lb[py * lbw + px] as f64 - la[ai] as f64).abs();
                        }
                        y += 1;
                    }
                    if e < best || (e == best && dx * dx + dy * dy < vx * vx + vy * vy) {
                        best = e;
                        vx = dx;
                        vy = dy;
                    }
                }
            }
            field[bi * 2] = vx as i16;
            field[bi * 2 + 1] = vy as i16;
            bx += bsz;
            bi += 1;
        }
        by += bsz;
    }
    field
}

fn bleed(img: Frame, p: &Params, c: &mut Ctx) -> Frame {
    let (w, h) = (img.width, img.height);
    let back = js_round(p.num("frames")).max(2.0) as usize;
    let carry = carry_from(back, c);
    // Carrying on from the frame before: one step. From further back (playback left frames out): one step across
    // the gap, from the input at the frame carried from, which the host has (it rendered it). Stepping through
    // every frame left out made the host render each of them for this effect alone, and playback that had
    // begun to drop frames could never catch up.
    let bridge = |m: usize| c.history(m).map(|then| vec![then, img.clone()]);
    let win = carry.as_ref().map(|(_, m)| if *m > 1 { bridge(*m).unwrap_or_else(|| inputs(&img, *m, c)) } else { inputs(&img, *m, c) });
    let carried = matches!((&carry, &win), (Some((_, m)), Some(wn)) if wn.len() == m + 1 || (*m > 1 && wn.len() == 2));
    let steps = if carried { win.unwrap() } else { inputs(&img, back, c) };
    let bsz = js_round(p.num("block") * c.k).max(2.0) as usize;
    let r = js_round(p.num("search") * c.k).max(1.0) as usize;
    let s = js_round(bsz as f64 / 4.0).max(1.0) as usize;
    let seed = (c.rng.next() * 2f64.powi(31)).floor();
    let from = if carried { carry.as_ref().unwrap().0.clone() } else { steps[0].clone() };
    let mut out = from.data.clone();
    let (refresh, boost, detail, smooth) = (p.num("refresh"), p.num("boost"), p.num("detail"), p.num("smooth"));
    let mode = p.str("mode").to_string();
    let (cols, rows) = (w.div_ceil(bsz), h.div_ceil(bsz));
    for j in 1..steps.len() {
        let (then, cur) = (&steps[j - 1].data, &steps[j].data);
        let coarse = motion_field(&steps[j - 1], &steps[j], bsz, r, s);
        let (vecs, miss) = refine(then, cur, w, h, bsz, s, &coarse);
        // A cut in the input: no picture of the new scene comes in (the keyframe a datamosh takes out); the
        // old picture stays, and the new scene's motion moves it from the next frame on.
        if miss > CUT {
            continue;
        }
        let fr = c.frame - (steps.len() - 1 - j) as f64;
        let mut pick = Rng::new(hash_str(&format!("{}:{}", model::jsnum::to_js_string(seed), model::jsnum::to_js_string(fr))));
        let fresh: Vec<bool> = (0..cols * rows).map(|_| pick.next() < refresh).collect();
        // A pixel's vector: its block's, eased towards its neighbours' by Smooth (a codec's deblocking: block
        // edges tear less).
        let at = |x: usize, y: usize| -> (f64, f64) {
            let (bx, by) = (x / bsz, y / bsz);
            let hard = vecs[by * cols + bx];
            if smooth <= 0.0 {
                return (hard.0 as f64, hard.1 as f64);
            }
            let (gx, gy) = ((x as f64 + 0.5) / bsz as f64 - 0.5, (y as f64 + 0.5) / bsz as f64 - 0.5);
            let (x0, y0) = (gx.floor().max(0.0) as usize, gy.floor().max(0.0) as usize);
            let (x1, y1) = ((x0 + 1).min(cols - 1), (y0 + 1).min(rows - 1));
            let (tx, ty) = ((gx - x0 as f64).clamp(0.0, 1.0), (gy - y0 as f64).clamp(0.0, 1.0));
            let v = |i: usize, j: usize| vecs[j * cols + i];
            let mix = |k: fn((i32, i32)) -> i32| {
                let top = k(v(x0, y0)) as f64 * (1.0 - tx) + k(v(x1, y0)) as f64 * tx;
                let low = k(v(x0, y1)) as f64 * (1.0 - tx) + k(v(x1, y1)) as f64 * tx;
                top * (1.0 - ty) + low * ty
            };
            (hard.0 as f64 + (mix(|v| v.0) - hard.0 as f64) * smooth, hard.1 as f64 + (mix(|v| v.1) - hard.1 as f64) * smooth)
        };
        let mut next = vec![0u8; w * h * 4];
        let old = &out;
        // Motion: what is done to the vectors before the kept picture is moved by them (the new frame's own
        // detail still comes in where it really is). `u`, `v`: the pixel from the middle, -0.5 to 0.5.
        let (push, moving) = (2.0 * c.k * boost, miss > 0.5);
        let bend = |vx: f64, vy: f64, u: f64, v: f64| -> (f64, f64) {
            let far = (u * u + v * v).sqrt().max(1e-6);
            match mode.as_str() {
                "sideways" => (vx + vy.abs() * vx.signum(), 0.0),
                "updown" => (0.0, vy + vx.abs() * vy.signum()),
                "swap" => (vy, vx),
                "mirror" => (-vx, -vy),
                // These three move the picture wherever the input moves at all.
                "zoom" if moving => (vx - u / far * push, vy - v / far * push),
                "spin" if moving => (vx + v / far * push, vy - u / far * push),
                "wave" if moving => (vx + (v * 6.0 * PI).sin() * push, vy + (u * 6.0 * PI).sin() * push),
                _ => (vx, vy),
            }
        };
        next.par_chunks_mut(w * 4).enumerate().for_each(|(y, line)| {
            for x in 0..w {
                let d = x * 4;
                let here = (y * w + x) * 4;
                if fresh[(y / bsz) * cols + x / bsz] {
                    line[d..d + 4].copy_from_slice(&cur[here..here + 4]);
                    continue;
                }
                let (vx, vy) = at(x, y);
                // The picture kept, moved by the new frame's motion (bent by Motion)...
                let (bx, by) = bend(vx * boost, vy * boost, x as f64 / w as f64 - 0.5, y as f64 / h as f64 - 0.5);
                let m = (wrap(y as i64 + js_round(by) as i64, h as i64) as usize * w + wrap(x as i64 + js_round(bx) as i64, w as i64) as usize) * 4;
                // ...plus what the motion did not explain of the new frame (a codec's residual).
                let q = (wrap(y as i64 + js_round(vy) as i64, h as i64) as usize * w + wrap(x as i64 + js_round(vx) as i64, w as i64) as usize) * 4;
                for ch in 0..3 {
                    let res = cur[here + ch] as f64 - then[q + ch] as f64;
                    line[d + ch] = (old[m + ch] as f64 + res * detail).round().clamp(0.0, 255.0) as u8;
                }
                line[d + 3] = old[m + 3];
            }
        });
        out = next;
    }
    Frame::from_data(w, h, out)
}

/// Mean luma difference left after motion above which a frame is a cut.
const CUT: f64 = 34.0;

/// `coarse` (`motion_field`'s vectors, in steps of `s` px) to the pixel: each block's best match within a step
/// of its coarse vector, on every second pixel. Also the mean luma difference that is left, per pixel.
fn refine(a: &[u8], b: &[u8], w: usize, h: usize, bsz: usize, s: usize, coarse: &[i16]) -> (Vec<(i32, i32)>, f64) {
    let luma = |d: &[u8]| -> Vec<i16> { d.chunks_exact(4).map(|p| ((p[0] as u32 * 77 + p[1] as u32 * 151 + p[2] as u32 * 28) >> 8) as i16).collect() };
    let (la, lb) = (luma(a), luma(b));
    let (cols, rows) = (w.div_ceil(bsz), h.div_ceil(bsz));
    let reach = s as i64 - 1;
    let found: Vec<((i32, i32), u64, u64)> = (0..cols * rows)
        .into_par_iter()
        .map(|bi| {
            let (bx, by) = ((bi % cols) * bsz, (bi / cols) * bsz);
            let (cx, cy) = (coarse[bi * 2] as i64 * s as i64, coarse[bi * 2 + 1] as i64 * s as i64);
            let (mut best, mut v, mut n) = (u64::MAX, (cx, cy), 0u64);
            for dy in -reach..=reach {
                for dx in -reach..=reach {
                    let (mut e, mut count) = (0u64, 0u64);
                    let mut y = by;
                    while y < h.min(by + bsz) && e < best {
                        let row = wrap(y as i64 + cy + dy, h as i64) as usize * w;
                        let mut x = bx;
                        while x < w.min(bx + bsz) {
                            e += (lb[y * w + x] - la[row + wrap(x as i64 + cx + dx, w as i64) as usize]).unsigned_abs() as u64;
                            count += 1;
                            x += 2;
                        }
                        y += 2;
                    }
                    let nearer = (dx * dx + dy * dy) < ((v.0 - cx).pow(2) + (v.1 - cy).pow(2));
                    if e < best || (e == best && nearer) {
                        best = e;
                        v = (cx + dx, cy + dy);
                        n = count;
                    }
                }
            }
            ((v.0 as i32, v.1 as i32), best, n.max(1))
        })
        .collect();
    let (sum, n) = found.iter().fold((0u64, 0u64), |t, f| (t.0 + f.1, t.1 + f.2));
    (found.iter().map(|f| f.0).collect(), sum as f64 / n.max(1) as f64)
}

pub fn defs() -> Vec<EffectDef> {
    vec![
        EffectDef::new(
            "transform",
            "Transform",
            vec![
                num("x", "Move X", -1.0, 1.0, 0.0, 0.01),
                num("y", "Move Y", -1.0, 1.0, 0.0, 0.01),
                num("zoom", "Zoom", 0.25, 4.0, 1.0, 0.01),
                num("rot", "Rotate°", -180.0, 180.0, 0.0, 0.5),
                enum_p("edge", "Edges", &["wrap", "clear"], "wrap"),
            ],
            transform,
        ),
        EffectDef::new(
            "wave",
            "Wave",
            vec![
                num("amount", "Amount", 0.0, 300.0, 30.0, 1.0),
                num("size", "Wavelength", 4.0, 1024.0, 160.0, 1.0),
                num("phase", "Phase", 0.0, 1.0, 0.0, 0.01),
                enum_p("dir", "Direction", &["horizontal", "vertical"], "horizontal"),
            ],
            wave,
        ),
        EffectDef::new(
            "feedback",
            "Feedback",
            vec![
                num("frames", "Memory", 1.0, 16.0, 8.0, 1.0),
                num("amount", "Amount", 0.0, 0.98, 0.8, 0.01),
                num("zoom", "Zoom %/frame", -10.0, 10.0, 1.5, 0.1),
                num("rot", "Rotate°/frame", -10.0, 10.0, 0.0, 0.1),
                num("dx", "Drift X", -40.0, 40.0, 0.0, 1.0),
                num("dy", "Drift Y", -40.0, 40.0, 0.0, 1.0),
                enum_p("op", "Blend", &FB_BLENDS, "trails"),
            ],
            feedback,
        )
        .temporal(16)
        .carries(),
        EffectDef::new(
            "bleed",
            "Datamosh bleed",
            vec![
                num("frames", "Memory", 2.0, 16.0, 8.0, 1.0),
                num("block", "Macroblock", 4.0, 64.0, 16.0, 1.0),
                num("search", "Search", 2.0, 64.0, 16.0, 1.0),
                num("refresh", "Refresh", 0.0, 1.0, 0.0, 0.01),
                num("boost", "Motion boost", 0.0, 4.0, 1.0, 0.05),
                num("detail", "Detail", 0.0, 1.0, 0.5, 0.01),
                num("smooth", "Smooth", 0.0, 1.0, 0.6, 0.01),
                enum_p("mode", "Motion", &["follow", "sideways", "updown", "swap", "mirror", "zoom", "spin", "wave"], "follow"),
            ],
            bleed,
        )
        .temporal(16)
        .carries(),
    ]
}

//! Motion effects (effects/motion.ts): Transform and Wave move a still; Feedback and Datamosh bleed are temporal.

use crate::canvas::Canvas;
use crate::effect::{Ctx, EffectDef};
use crate::frame::Frame;
use crate::params::*;
use crate::rng::{Rng, hash_str};
use crate::util::*;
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
    let mut out = from.to_u32();
    let (refresh, boost) = (p.num("refresh"), p.num("boost"));
    for j in 1..steps.len() {
        let cur = steps[j].to_u32();
        let field = motion_field(&steps[j - 1], &steps[j], bsz, r, s);
        let fr = c.frame - (steps.len() - 1 - j) as f64;
        let mut pick = Rng::new(hash_str(&format!("{}:{}", model::jsnum::to_js_string(seed), model::jsnum::to_js_string(fr))));
        let mut next = vec![0u32; w * h];
        let mut bi = 0;
        let mut by = 0;
        while by < h {
            let mut bx = 0;
            while bx < w {
                let fresh = pick.next() < refresh;
                let mx = js_round(field[bi * 2] as f64 * s as f64 * boost) as i64;
                let my = js_round(field[bi * 2 + 1] as f64 * s as f64 * boost) as i64;
                let bw = bsz.min(w - bx);
                let sx = wrap(bx as i64 + mx, w as i64) as usize;
                let split = bw.min(w - sx);
                for y in by..h.min(by + bsz) {
                    let d = y * w + bx;
                    if fresh {
                        next[d..d + bw].copy_from_slice(&cur[d..d + bw]);
                    } else {
                        let row = wrap(y as i64 + my, h as i64) as usize * w;
                        next[d..d + split].copy_from_slice(&out[row + sx..row + sx + split]);
                        if split < bw {
                            next[d + split..d + bw].copy_from_slice(&out[row..row + bw - split]);
                        }
                    }
                }
                bx += bsz;
                bi += 1;
            }
            by += bsz;
        }
        out = next;
    }
    Frame::from_u32(w, h, &out)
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
                num("refresh", "Refresh", 0.0, 1.0, 0.04, 0.01),
                num("boost", "Motion boost", 0.0, 4.0, 1.5, 0.05),
            ],
            bleed,
        )
        .temporal(16)
        .carries(),
    ]
}

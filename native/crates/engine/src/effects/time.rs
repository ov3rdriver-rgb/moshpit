//! Time effects (effects/time.ts): stutter, slit-scan, flow sort and a motion-vector overlay. All read earlier
//! frames through ctx.history.

use crate::canvas::Canvas;
use crate::effect::{Ctx, EffectDef};
use crate::effects::motion::motion_field;
use crate::effects::pixel::{sort_runs, sort_scratch};
use crate::frame::Frame;
use crate::params::*;
use crate::util::*;

/// A per-window number in 0–1 (a hash of the window, so every frame of it agrees).
fn window_roll(w: i64, salt: i64) -> f64 {
    let mut h = ((w as i32) ^ (salt as i32) ^ (0x9e3779b9u32 as i32)).wrapping_mul(0x85ebca6bu32 as i32);
    h = (h ^ ((h as u32) >> 13) as i32).wrapping_mul(0xc2b2ae35u32 as i32);
    ((h ^ ((h as u32) >> 16) as i32) as u32) as f64 / 4294967296.0
}

fn stutter(img: Frame, p: &Params, c: &mut Ctx) -> Frame {
    let l = js_round(p.num("length")).max(2.0);
    let frame = c.frame;
    let w = (frame / l).floor();
    let o = frame - w * l;
    if o == 0.0 || c.history.is_none() {
        return img;
    }
    let salt = (c.rng.next() * 2f64.powi(31)).floor();
    if window_roll(w as i64, salt as i64) >= p.num("chance") {
        return img;
    }
    let target = match p.str("mode") {
        "hold" => w * l,
        "rewind" => w * l - o,
        _ => w * l + (o / 2.0).floor(),
    };
    let back = frame - target;
    if back > 0.0 { c.history(back as usize).unwrap_or(img) } else { img }
}

fn slitscan(img: Frame, p: &Params, c: &mut Ctx) -> Frame {
    let (w, h) = (img.width, img.height);
    let d = js_round(p.num("frames")).max(2.0) as usize;
    let mut past: Vec<Option<Frame>> = vec![None];
    for n in 1..d {
        past.push(c.history(n));
    }
    // Straight on the bytes: each line used to convert its whole earlier frame first, half a second a frame at
    // 960 px.
    let mut out = img;
    let dir = p.str("dir");
    let across = dir == "left → right" || dir == "right → left";
    let rev = dir == "bottom → top" || dir == "right → left";
    let n_lines = if across { w } else { h };
    for i in 0..n_lines {
        let t = if rev { n_lines - 1 - i } else { i };
        let n = (d - 1).min(((t as f64 / n_lines as f64) * d as f64).floor() as usize);
        let Some(src) = (if n == 0 { None } else { past[n].as_ref() }) else { continue };
        if src.width != w || src.height != h {
            continue;
        }
        if across {
            for y in 0..h {
                let at = (y * w + i) * 4;
                out.data[at..at + 4].copy_from_slice(&src.data[at..at + 4]);
            }
        } else {
            out.data[i * w * 4..(i + 1) * w * 4].copy_from_slice(&src.data[i * w * 4..(i + 1) * w * 4]);
        }
    }
    out
}

fn flowsort(img: Frame, p: &Params, c: &mut Ctx) -> Frame {
    let Some(prev) = c.history(1) else { return img };
    let (w, h) = (img.width, img.height);
    let b = js_round(p.num("block") * c.k).max(4.0) as usize;
    let s = js_round(b as f64 / 4.0).max(1.0) as usize;
    let field = motion_field(&prev, &img, b, js_round(b as f64 / 2.0).max(2.0) as usize, s);
    let mut u = img.to_u32();
    let n = w.max(h);
    let mut idx = vec![0usize; n];
    let mut keys = vec![0u8; n];
    let mut buf = sort_scratch(n);
    let (lo, hi) = (p.num("lo") as usize, p.num("hi") as usize);
    let mut bi = 0;
    let mut by = 0;
    while by < h {
        let mut bx = 0;
        while bx < w {
            let (vx, vy) = (field[bi * 2] as f64, field[bi * 2 + 1] as f64);
            bi += 1;
            if hypot(vx, vy) * (s as f64) < p.num("thr") * c.k {
                bx += b;
                continue;
            }
            let (x1, y1) = (w.min(bx + b), h.min(by + b));
            let rows = vx.abs() >= vy.abs();
            let (lines, len) = if rows { (y1 - by, x1 - bx) } else { (x1 - bx, y1 - by) };
            for l in 0..lines {
                for i in 0..len {
                    idx[i] = if rows { (by + l) * w + bx + i } else { (by + i) * w + bx + l };
                    keys[i] = lum_of(u[idx[i]]) as u8;
                }
                sort_runs(&mut u, &idx, &keys, len, lo, hi, Some(len as f64), &mut c.rng, if rows { vx < 0.0 } else { vy < 0.0 }, &mut buf);
            }
            bx += b;
        }
        by += b;
    }
    Frame::from_u32(w, h, &u)
}

fn vectors(img: Frame, p: &Params, c: &mut Ctx) -> Frame {
    let prev = c.history(1);
    let (w, h) = (img.width, img.height);
    let b = js_round(p.num("block") * c.k).max(4.0) as usize;
    let s = js_round(b as f64 / 4.0).max(1.0) as usize;
    let mut cv = Canvas::new(w, h);
    {
        let mut x = cv.ctx();
        if p.is("bg", "image") {
            let src = Canvas::from_frame(&img);
            x.draw_image(&src.pix, 0.0, 0.0);
        } else {
            x.set_fill("#000");
            x.fill_rect(0.0, 0.0, w as f64, h as f64);
        }
        if let Some(prev) = prev {
            let field = motion_field(&prev, &img, b, js_round(b as f64 / 2.0).max(2.0) as usize, s);
            x.set_line_width((p.num("width") * c.k).max(0.5));
            x.set_line_cap_round();
            let (bf, sf, sc) = (b as f64, s as f64, p.num("scale"));
            let mut bi = 0;
            let mut by = 0;
            while by < h {
                let mut bx = 0;
                while bx < w {
                    let vx = -(field[bi * 2] as f64) * sf * sc;
                    let vy = -(field[bi * 2 + 1] as f64) * sf * sc;
                    bi += 1;
                    let (cx, cy) = (bx as f64 + bf / 2.0, by as f64 + bf / 2.0);
                    bx += b;
                    let m = hypot(vx, vy);
                    if m < 0.5 {
                        continue;
                    }
                    let a = vy.atan2(vx);
                    let hh = (6.0 * c.k).min(m / 2.0);
                    if p.is("color", "motion") {
                        x.set_stroke(&format!("hsl({}, 90%, 60%)", js_round(((a * 180.0) / std::f64::consts::PI + 360.0) % 360.0)));
                    } else {
                        x.set_stroke(color_hex(p.str("color")));
                    }
                    x.begin_path();
                    x.move_to(cx, cy);
                    x.line_to(cx + vx, cy + vy);
                    x.move_to(cx + vx, cy + vy);
                    x.line_to(cx + vx - hh * (a - 0.5).cos(), cy + vy - hh * (a - 0.5).sin());
                    x.move_to(cx + vx, cy + vy);
                    x.line_to(cx + vx - hh * (a + 0.5).cos(), cy + vy - hh * (a + 0.5).sin());
                    x.stroke();
                }
                by += b;
            }
        }
    }
    cv.to_frame()
}

pub fn defs() -> Vec<EffectDef> {
    let mut colors: Vec<&'static str> = COLOR_NAMES.to_vec();
    colors.push("motion");
    vec![
        EffectDef::new(
            "stutter",
            "Stutter",
            vec![
                num("length", "Window", 2.0, 32.0, 8.0, 1.0),
                enum_p("mode", "Mode", &["hold", "rewind", "slow"], "hold"),
                num("chance", "Chance", 0.0, 1.0, 0.5, 0.01),
            ],
            stutter,
        )
        .temporal(32),
        EffectDef::new(
            "slitscan",
            "Slit-scan",
            vec![
                num("frames", "Depth", 2.0, 32.0, 16.0, 1.0),
                enum_p("dir", "Direction", &["top → bottom", "bottom → top", "left → right", "right → left"], "top → bottom"),
            ],
            slitscan,
        )
        .temporal(32),
        EffectDef::new(
            "flowsort",
            "Flow sort",
            vec![
                num("block", "Block", 8.0, 96.0, 32.0, 1.0),
                num("thr", "Motion threshold", 0.0, 16.0, 1.0, 0.5),
                num("lo", "Low", 0.0, 255.0, 40.0, 1.0),
                num("hi", "High", 0.0, 255.0, 220.0, 1.0),
            ],
            flowsort,
        )
        .temporal(1),
        EffectDef::new(
            "vectors",
            "Motion vectors",
            vec![
                num("block", "Block", 8.0, 96.0, 24.0, 1.0),
                num("scale", "Arrow scale", 0.5, 8.0, 2.0, 0.1),
                enum_p("color", "Colour", &colors, "green"),
                num("width", "Line width", 0.5, 6.0, 1.2, 0.1),
                enum_p("bg", "Background", &["image", "black"], "image"),
            ],
            vectors,
        )
        .temporal(1),
    ]
}

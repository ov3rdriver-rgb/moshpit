//! Glitch effects (effects/glitch.ts): lens, splitter, smear, stretch, melt, shake, glitch blocks, strobe, ASCII.

use crate::canvas::{Align, Baseline, Canvas};
use crate::effect::{Ctx, EffectDef};
use crate::frame::{Frame, u8c};
use crate::params::*;
use crate::rng::Rng;
use crate::util::*;

/// The Noise shader's hash on the CPU: a 0–1 value per lattice point and seed.
fn hash3(x: u32, y: u32, z: u32) -> f64 {
    let (mut a, mut b, mut c) = (
        x.wrapping_mul(1664525).wrapping_add(1013904223),
        y.wrapping_mul(1664525).wrapping_add(1013904223),
        z.wrapping_mul(1664525).wrapping_add(1013904223),
    );
    a = a.wrapping_add(b.wrapping_mul(c));
    b = b.wrapping_add(c.wrapping_mul(a));
    c = c.wrapping_add(a.wrapping_mul(b));
    a ^= a >> 16;
    b ^= b >> 16;
    c ^= c >> 16;
    a = a.wrapping_add(b.wrapping_mul(c));
    b = b.wrapping_add(c.wrapping_mul(a));
    let _ = c.wrapping_add(a.wrapping_mul(b));
    (a & 0xffffff) as f64 / 16777216.0
}

/// Smooth value noise 0–1 over a lattice, matching the GLSL `vnoise`.
pub fn vnoise(x: f64, y: f64, seed: f64) -> f64 {
    let (ix, iy) = (x.floor(), y.floor());
    let (mut fx, mut fy) = (x - ix, y - iy);
    fx = fx * fx * (3.0 - 2.0 * fx);
    fy = fy * fy * (3.0 - 2.0 * fy);
    // `>>> 0` on the lattice coordinates and the seed.
    let u = |v: f64| (v as i64) as u32;
    let (ux, uy, s) = (ix + 4096.0, iy + 4096.0, u(seed));
    let a = hash3(u(ux), u(uy), s);
    let b = hash3(u(ux + 1.0), u(uy), s);
    let c = hash3(u(ux), u(uy + 1.0), s);
    let d = hash3(u(ux + 1.0), u(uy + 1.0), s);
    (a + (b - a) * fx) * (1.0 - fy) + (c + (d - c) * fx) * fy
}

fn seed_of(rng: &mut Rng) -> f64 {
    (rng.next() * 16777216.0).floor()
}

/// Nearest-pixel byte offset with wrap.
#[inline]
fn fetch(f: &Frame, x: f64, y: f64) -> usize {
    (wrap(js_round(y) as i64, f.height as i64) as usize * f.width + wrap(js_round(x) as i64, f.width as i64) as usize) * 4
}
/// Nearest-pixel copy, transparent outside.
#[inline]
fn fetch_clear(f: &Frame, out: &mut [u8], oi: usize, x: f64, y: f64) {
    let (x, y) = (js_round(x), js_round(y));
    if x < 0.0 || y < 0.0 || x >= f.width as f64 || y >= f.height as f64 {
        out[oi..oi + 4].copy_from_slice(&[0, 0, 0, 0]);
        return;
    }
    let i = (y as usize * f.width + x as usize) * 4;
    out[oi..oi + 4].copy_from_slice(&f.data[i..i + 4]);
}
#[inline]
fn copy_px(f: &Frame, out: &mut [u8], oi: usize, x: f64, y: f64, wrap_edge: bool) {
    if wrap_edge {
        let i = fetch(f, x, y);
        out[oi..oi + 4].copy_from_slice(&f.data[i..i + 4]);
    } else {
        fetch_clear(f, out, oi, x, y);
    }
}

fn lens(img: Frame, p: &Params, _: &mut Ctx) -> Frame {
    let (w, h) = (img.width, img.height);
    let mut out = vec![0u8; w * h * 4];
    let (cx, cy) = (w as f64 / 2.0, h as f64 / 2.0);
    let r = hypot(cx, cy);
    let (amount, zoom, wr) = (p.num("amount"), p.num("zoom"), p.is("edge", "wrap"));
    for y in 0..h {
        for x in 0..w {
            let (dx, dy) = ((x as f64 + 0.5 - cx) / r, (y as f64 + 0.5 - cy) / r);
            let m = (1.0 + amount * (dx * dx + dy * dy)) / zoom;
            copy_px(&img, &mut out, (y * w + x) * 4, cx + dx * m * r - 0.5, cy + dy * m * r - 0.5, wr);
        }
    }
    Frame::from_data(w, h, out)
}

fn splitter(img: Frame, p: &Params, _: &mut Ctx) -> Frame {
    let (w, h) = (img.width, img.height);
    let mut out = vec![0u8; w * h * 4];
    let vert = p.is("dir", "vertical");
    let (along, across) = if vert { (w as f64, h as f64) } else { (h as f64, w as f64) };
    let count = p.num("count");
    let sw = along / count;
    for y in 0..h {
        for x in 0..w {
            let u = if vert { x } else { y } as f64;
            let i = (count - 1.0).min((u / sw).floor());
            let sign = if i % 2.0 != 0.0 { -1.0 } else { 1.0 };
            let sh = js_round((sign * p.num("shift") + (i / (count - 1.0) - 0.5) * p.num("spread")) * across);
            let (sx, sy) = if vert { (x as f64, y as f64 - sh) } else { (x as f64 - sh, y as f64) };
            let si = fetch(&img, sx, sy);
            let oi = (y * w + x) * 4;
            out[oi..oi + 4].copy_from_slice(&img.data[si..si + 4]);
        }
    }
    Frame::from_data(w, h, out)
}

fn smear(img: Frame, p: &Params, c: &mut Ctx) -> Frame {
    let (w, h) = (img.width, img.height);
    let d = &img.data;
    let mut out = vec![0u8; w * h * 4];
    let len = p.num("length") * c.k;
    let a = (p.num("angle") * std::f64::consts::PI) / 180.0;
    let (dx, dy) = (a.cos(), a.sin());
    let n = js_round(p.num("taps"));
    let streak = p.is("mode", "streak");
    for y in 0..h {
        for x in 0..w {
            let oi = (y * w + x) * 4;
            let (mut r, mut g, mut b, mut al, mut wsum) = (0.0f64, 0.0f64, 0.0f64, 0.0f64, 0.0f64);
            let mut t = 0.0;
            while t < n {
                let s = (t / (n - 1.0).max(1.0)) * len;
                let wt = if streak { 1.0 - t / n } else { 1.0 };
                let sy = clamp(js_round(y as f64 - dy * s), 0.0, h as f64 - 1.0) as usize;
                let sx = clamp(js_round(x as f64 - dx * s), 0.0, w as f64 - 1.0) as usize;
                let i = (sy * w + sx) * 4;
                if streak {
                    r = r.max(d[i] as f64 * wt);
                    g = g.max(d[i + 1] as f64 * wt);
                    b = b.max(d[i + 2] as f64 * wt);
                    al = al.max(d[i + 3] as f64);
                } else {
                    r += d[i] as f64;
                    g += d[i + 1] as f64;
                    b += d[i + 2] as f64;
                    al += d[i + 3] as f64;
                    wsum += 1.0;
                }
                t += 1.0;
            }
            if !streak {
                r /= wsum;
                g /= wsum;
                b /= wsum;
                al /= wsum;
            }
            out[oi] = u8c(r);
            out[oi + 1] = u8c(g);
            out[oi + 2] = u8c(b);
            out[oi + 3] = u8c(al);
        }
    }
    Frame::from_data(w, h, out)
}

fn stretch(img: Frame, p: &Params, c: &mut Ctx) -> Frame {
    let (w, h) = (img.width, img.height);
    let d = &img.data;
    let mut out = vec![0u8; w * h * 4];
    let dir = p.str("dir");
    let vert = dir == "down" || dir == "up";
    let (along, across) = if vert { (h, w) } else { (w, h) };
    let flip = dir == "up" || dir == "left";
    let line = js_round(p.num("from") * (along as f64 - 1.0));
    let len = js_round(p.num("amount") * along as f64);
    let mut jag = vec![0f32; across];
    for v in jag.iter_mut() {
        *v = ((c.rng.next() * 2.0 - 1.0) * p.num("jag") * c.k) as f32;
    }
    let wave = p.num("wave") * c.k;
    for y in 0..h {
        for x in 0..w {
            let mut u = if vert { y } else { x } as f64;
            let v = if vert { x } else { y };
            if flip {
                u = along as f64 - 1.0 - u;
            }
            let mut su = if u < line {
                u
            } else if u < line + len {
                line + jag[v] as f64 + wave * ((v as f64 / across as f64) * std::f64::consts::PI * 6.0 + (u - line) / 20.0).sin()
            } else {
                u - len
            };
            su = clamp(js_round(su), 0.0, along as f64 - 1.0);
            if flip {
                su = along as f64 - 1.0 - su;
            }
            let su = su as usize;
            let si = (if vert { su * w + x } else { y * w + su }) * 4;
            let oi = (y * w + x) * 4;
            out[oi..oi + 4].copy_from_slice(&d[si..si + 4]);
        }
    }
    Frame::from_data(w, h, out)
}

fn melt(img: Frame, p: &Params, c: &mut Ctx) -> Frame {
    let (w, h) = (img.width, img.height);
    let mut out = vec![0u8; w * h * 4];
    let seed = seed_of(&mut c.rng);
    let s = (p.num("scale") * c.k).max(1.0);
    let amp = p.num("amount") * c.k;
    let dir = p.str("dir");
    let sgn = if dir == "up" || dir == "left" { -1.0 } else { 1.0 };
    let vert = dir == "down" || dir == "up";
    let (phase, wr) = (p.num("phase"), p.is("edge", "wrap"));
    for y in 0..h {
        for x in 0..w {
            let n = vnoise(x as f64 / s + phase, y as f64 / s, seed);
            let off = sgn * amp * n;
            let (sx, sy) = if vert { (x as f64, y as f64 - off) } else { (x as f64 - off, y as f64) };
            copy_px(&img, &mut out, (y * w + x) * 4, sx, sy, wr);
        }
    }
    Frame::from_data(w, h, out)
}

fn shake(img: Frame, p: &Params, c: &mut Ctx) -> Frame {
    let (w, h) = (img.width, img.height);
    let mut out = vec![0u8; w * h * 4];
    let (ax, ay) = (c.rng.next() * 2.0 - 1.0, c.rng.next() * 2.0 - 1.0);
    let dx = js_round(if p.is("dir", "vertical") { 0.0 } else { ax * p.num("amount") * c.k });
    let dy = js_round(if p.is("dir", "horizontal") { 0.0 } else { ay * p.num("amount") * c.k });
    let wr = p.is("edge", "wrap");
    for y in 0..h {
        for x in 0..w {
            copy_px(&img, &mut out, (y * w + x) * 4, x as f64 - dx, y as f64 - dy, wr);
        }
    }
    Frame::from_data(w, h, out)
}

fn glitch(img: Frame, p: &Params, c: &mut Ctx) -> Frame {
    let (w, h) = (img.width, img.height);
    let d = &img.data;
    let mut out = d.clone();
    let k = c.k;
    let mut n = 0.0;
    while n < p.num("count") {
        let bw = js_round((0.3 + c.rng.next() * 0.7) * p.num("size") * k).max(2.0) as usize;
        let bh = js_round((0.1 + c.rng.next() * 0.5) * p.num("size") * k).max(2.0) as usize;
        let x0 = (c.rng.next() * w as f64).floor() as usize;
        let y0 = (c.rng.next() * h as f64).floor() as usize;
        let sh = js_round((c.rng.next() * 2.0 - 1.0) * p.num("shift") * k);
        let sp = js_round(c.rng.next() * p.num("split") * k);
        let hit = c.rng.next() < p.num("chance");
        n += 1.0;
        if !hit {
            continue;
        }
        for y in y0..h.min(y0 + bh) {
            for x in x0..w.min(x0 + bw) {
                let oi = (y * w + x) * 4;
                let (xf, yf) = (x as f64, y as f64);
                let i = fetch(&img, xf - sh, yf);
                let ir = fetch(&img, xf - sh - sp, yf);
                let ib = fetch(&img, xf - sh + sp, yf);
                out[oi] = d[ir];
                out[oi + 1] = d[i + 1];
                out[oi + 2] = d[ib + 2];
                out[oi + 3] = d[i + 3];
            }
        }
    }
    Frame::from_data(w, h, out)
}

fn strobe(mut img: Frame, p: &Params, c: &mut Ctx) -> Frame {
    if c.frame % p.num("every") >= p.num("hold") {
        return img;
    }
    let a = p.num("amount");
    let mode = p.str("mode");
    for px in img.data.chunks_exact_mut(4) {
        match mode {
            "white" => {
                for v in &mut px[..3] {
                    *v = u8c(*v as f64 + (255.0 - *v as f64) * a);
                }
            }
            "black" => {
                for v in &mut px[..3] {
                    *v = u8c(*v as f64 * (1.0 - a));
                }
            }
            "invert" => {
                for v in &mut px[..3] {
                    *v = u8c(*v as f64 + (255.0 - 2.0 * *v as f64) * a);
                }
            }
            _ => px[3] = u8c(px[3] as f64 * (1.0 - a)),
        }
    }
    img
}

fn ramp(name: &str) -> &'static str {
    match name {
        "blocks" => " ░▒▓█",
        "digits" => " 1248",
        "binary" => " 01",
        "glyphs" => " ·∘○◎●◉",
        _ => " .:-=+*#%@",
    }
}

fn ascii(img: Frame, p: &Params, c: &mut Ctx) -> Frame {
    let (w, h) = (img.width, img.height);
    let d = &img.data;
    let s = js_round(p.num("cell") * c.k).max(2.0) as usize;
    let chars: Vec<char> = ramp(p.str("chars")).chars().collect();
    let mut cv = Canvas::new(w, h);
    {
        let mut x = cv.ctx();
        if p.is("bg", "picture") {
            let src = Canvas::from_frame(&img);
            x.draw_image(&src.pix, 0.0, 0.0);
        } else if p.is("bg", "black") {
            x.set_fill("#000");
            x.fill_rect(0.0, 0.0, w as f64, h as f64);
        }
        x.set_font(&format!("{s}px ui-monospace, Consolas, monospace"));
        x.set_baseline(Baseline::Top);
        x.set_align(Align::Left);
        let (cols, rows) = (w.div_ceil(s), h.div_ceil(s));
        for cy in 0..rows {
            for cx in 0..cols {
                let (mut r, mut g, mut b, mut n) = (0.0, 0.0, 0.0, 0.0);
                let mut yy = cy * s;
                while yy < h.min(cy * s + s) {
                    let mut xx = cx * s;
                    while xx < w.min(cx * s + s) {
                        let i = (yy * w + xx) * 4;
                        r += d[i] as f64;
                        g += d[i + 1] as f64;
                        b += d[i + 2] as f64;
                        n += 1.0;
                        xx += 2;
                    }
                    yy += 2;
                }
                if n == 0.0 {
                    continue;
                }
                r /= n;
                g /= n;
                b /= n;
                let mut l = (0.299 * r + 0.587 * g + 0.114 * b) / 255.0;
                if p.bool("invert") {
                    l = 1.0 - l;
                }
                let ch = chars[(chars.len() - 1).min((l * chars.len() as f64).floor().max(0.0) as usize)];
                if ch == ' ' {
                    continue;
                }
                if p.bool("colorize") {
                    x.set_fill(&format!("rgb({},{},{})", js_round(r), js_round(g), js_round(b)));
                } else {
                    x.set_fill("#fff");
                }
                x.fill_text(&ch.to_string(), (cx * s) as f64, (cy * s) as f64);
            }
        }
    }
    cv.to_frame()
}

pub fn defs() -> Vec<EffectDef> {
    vec![
        EffectDef::new(
            "lens",
            "Lens",
            vec![num("amount", "Amount", -1.0, 1.0, 0.3, 0.01), num("zoom", "Zoom", 0.5, 2.0, 1.0, 0.01), enum_p("edge", "Edges", &["clear", "wrap"], "clear")],
            lens,
        ),
        EffectDef::new(
            "splitter",
            "Splitter",
            vec![
                num("count", "Strips", 2.0, 64.0, 8.0, 1.0),
                num("shift", "Shift", -1.0, 1.0, 0.2, 0.01),
                num("spread", "Spread", 0.0, 1.0, 0.0, 0.01),
                enum_p("dir", "Strips", &["vertical", "horizontal"], "vertical"),
            ],
            splitter,
        ),
        EffectDef::new(
            "smear",
            "Smear",
            vec![
                num("length", "Length", 0.0, 400.0, 80.0, 1.0),
                num("angle", "Angle°", -180.0, 180.0, 0.0, 1.0),
                enum_p("mode", "Mode", &["streak", "blur"], "streak"),
                num("taps", "Quality", 4.0, 32.0, 12.0, 1.0),
            ],
            smear,
        ),
        EffectDef::new(
            "stretch",
            "Stretch",
            vec![
                num("from", "Line", 0.0, 1.0, 0.5, 0.005),
                num("amount", "Length", 0.0, 1.0, 0.3, 0.005),
                enum_p("dir", "Direction", &["down", "up", "right", "left"], "down"),
                num("wave", "Wave", 0.0, 100.0, 0.0, 1.0),
                num("jag", "Jaggies", 0.0, 100.0, 0.0, 1.0),
            ],
            stretch,
        ),
        EffectDef::new(
            "melt",
            "Melt",
            vec![
                num("amount", "Amount", 0.0, 400.0, 80.0, 1.0),
                num("scale", "Scale", 10.0, 600.0, 160.0, 1.0),
                num("phase", "Phase", 0.0, 10.0, 0.0, 0.01),
                enum_p("dir", "Direction", &["down", "up", "right", "left"], "down"),
                enum_p("edge", "Edges", &["wrap", "clear"], "wrap"),
            ],
            melt,
        ),
        EffectDef::new(
            "shake",
            "Shake",
            vec![
                num("amount", "Amount", 0.0, 300.0, 24.0, 1.0),
                enum_p("dir", "Direction", &["any", "horizontal", "vertical"], "any"),
                enum_p("edge", "Edges", &["wrap", "clear"], "wrap"),
            ],
            shake,
        ),
        EffectDef::new(
            "glitch",
            "Glitch blocks",
            vec![
                num("count", "Blocks", 1.0, 60.0, 12.0, 1.0),
                num("size", "Block size", 4.0, 400.0, 120.0, 1.0),
                num("shift", "Shift", 0.0, 300.0, 60.0, 1.0),
                num("split", "Colour split", 0.0, 100.0, 16.0, 1.0),
                num("chance", "Chance", 0.0, 1.0, 0.7, 0.01),
            ],
            glitch,
        ),
        EffectDef::new(
            "strobe",
            "Strobe",
            vec![
                num("every", "Every N frames", 1.0, 64.0, 4.0, 1.0),
                num("hold", "Hold frames", 1.0, 16.0, 1.0, 1.0),
                enum_p("mode", "Flash", &["white", "black", "invert", "transparent"], "white"),
                num("amount", "Amount", 0.0, 1.0, 1.0, 0.01),
            ],
            strobe,
        ),
        EffectDef::new(
            "ascii",
            "ASCII",
            vec![
                num("cell", "Cell size", 4.0, 64.0, 12.0, 1.0),
                enum_p("chars", "Characters", &["classic", "blocks", "digits", "binary", "glyphs"], "classic"),
                boolean("colorize", "Colour from picture", true),
                boolean("invert", "Invert", false),
                enum_p("bg", "Background", &["black", "transparent", "picture"], "black"),
            ],
            ascii,
        ),
    ]
}

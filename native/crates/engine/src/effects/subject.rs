//! Cut-out, detail mosaic and pixel drip (effects/subject.ts).

use crate::effect::{Ctx, EffectDef};
use crate::frame::{Frame, u8c};
use crate::params::*;
use crate::util::*;

const AI_KEYS: [&str; 4] = ["person (AI)", "face (AI)", "hair (AI)", "clothes (AI)"];

fn cutout(mut img: Frame, p: &Params, c: &mut Ctx) -> Frame {
    let (w, h) = (img.width, img.height);
    let thr = p.num("thr");
    let key = p.str("key");
    let d = &img.data;
    let mut m = vec![0u8; w * h];
    if AI_KEYS.contains(&key) {
        let Some(v) = crate::vision::get() else {
            c.note("the AI keys need the app (no segmentation model here)");
            return img;
        };
        // Keep the chosen classes ('person': anything but background); average the matte over the last smooth
        // frames so it doesn't flicker.
        let class: Option<u8> = match key {
            "face (AI)" => Some(3),
            "hair (AI)" => Some(1),
            "clothes (AI)" => Some(4),
            _ => None,
        };
        let mut frames = vec![img.clone()];
        let mut n = 1;
        while n as f64 <= p.num("smooth") && c.history.is_some() {
            if let Some(f) = c.history(n) {
                frames.push(f);
            }
            n += 1;
        }
        let mut votes = vec![0u8; w * h];
        for f in &frames {
            let seg = match v.segment(f) {
                Ok(s) => s,
                Err(e) => {
                    c.note(format!("segmentation unavailable: {e}"));
                    return img;
                }
            };
            for (vt, s) in votes.iter_mut().zip(&seg) {
                if class.map_or(*s != 0, |k| *s == k) {
                    *vt += 1;
                }
            }
        }
        for (mm, vt) in m.iter_mut().zip(&votes) {
            *mm = (*vt as usize * 2 >= frames.len()) as u8;
        }
    } else if key == "background colour" {
        let (mut r, mut g, mut b, mut n) = (0.0, 0.0, 0.0, 0.0);
        let sp = js_round(w.min(h) as f64 / 60.0).max(1.0) as usize;
        let mut add = |x: usize, y: usize| {
            let i = (y * w + x) * 4;
            r += d[i] as f64;
            g += d[i + 1] as f64;
            b += d[i + 2] as f64;
            n += 1.0;
        };
        let mut x = 0;
        while x < w {
            for y in [0, 1, h - 2, h - 1] {
                add(x, y);
            }
            x += sp;
        }
        let mut y = 0;
        while y < h {
            for x in [0, 1, w - 2, w - 1] {
                add(x, y);
            }
            y += sp;
        }
        let (r, g, b) = (r / n, g / n, b / n);
        let t2 = (thr * 1.4).powi(2);
        for j in 0..m.len() {
            let i = j * 4;
            let (a, bb, cc) = (d[i] as f64 - r, d[i + 1] as f64 - g, d[i + 2] as f64 - b);
            m[j] = (a * a + bb * bb + cc * cc > t2) as u8;
        }
    } else {
        for j in 0..m.len() {
            let i = j * 4;
            let (r, g, b) = (d[i] as f64, d[i + 1] as f64, d[i + 2] as f64);
            let l = r * 0.299 + g * 0.587 + b * 0.114;
            m[j] = match key {
                "brights" => l < 255.0 - thr,
                "darks" => l > thr,
                "non-skin" => is_skin(r, g, b),
                _ => r.max(g).max(b) - r.min(g).min(b) > thr * 0.6,
            } as u8;
        }
    }
    if p.bool("inv") {
        for v in &mut m {
            *v ^= 1;
        }
    }
    if !p.is("keep", "everything") {
        let (lab, sizes) = components(&m, w, h);
        let mut order: Vec<(usize, usize)> = sizes.iter().enumerate().skip(1).map(|(i, s)| (*s, i)).collect();
        order.sort_by(|a, b| b.0.cmp(&a.0));
        let mut keep = vec![0u8; sizes.len()];
        for (_, i) in order.iter().take(if p.is("keep", "largest 3") { 3 } else { 1 }) {
            keep[*i] = 1;
        }
        for i in 0..m.len() {
            m[i] = keep[lab[i] as usize];
        }
    }
    if p.bool("holes") {
        fill_holes(&mut m, w, h);
    }
    let b = js_round(p.num("block") * c.k).max(1.0) as usize;
    if b > 1 {
        let mut y0 = 0;
        while y0 < h {
            let mut x0 = 0;
            while x0 < w {
                let (x1, y1) = (w.min(x0 + b), h.min(y0 + b));
                let (mut s, mut n) = (0, 0);
                for y in y0..y1 {
                    for x in x0..x1 {
                        s += m[y * w + x] as usize;
                        n += 1;
                    }
                }
                let v = (s * 2 >= n) as u8;
                for y in y0..y1 {
                    for x in x0..x1 {
                        m[y * w + x] = v;
                    }
                }
                x0 += b;
            }
            y0 += b;
        }
    }
    let mut kept = 0usize;
    for (j, v) in m.iter().enumerate() {
        if *v == 0 {
            img.data[j * 4 + 3] = 0;
        } else {
            kept += 1;
        }
    }
    if AI_KEYS.contains(&key) {
        c.note(format!("kept {}% · {}", js_round(kept as f64 / m.len() as f64 * 100.0), key.replace(" (AI)", "")));
    }
    img
}

#[derive(Clone, Copy)]
struct St {
    r: f64,
    g: f64,
    b: f64,
    std: f64,
    a: f64,
}

fn quad(mut img: Frame, p: &Params, c: &mut Ctx) -> Frame {
    let (w, h) = (img.width, img.height);
    let min_s = js_round(p.num("min") * c.k).max(1.0) as usize;
    let max_s = (js_round(p.num("max") * c.k) as usize).max(min_s + 1);
    let (detail, keep_fine, mask_only) = (p.num("detail"), p.bool("keepFine"), p.bool("maskOnly"));
    let d = &mut img.data;
    fn stats(d: &[u8], w: usize, x0: usize, y0: usize, x1: usize, y1: usize) -> St {
        let st = (to_i32((x1 - x0) as f64 / 20.0)).max(1) as usize;
        let (mut n, mut r, mut g, mut b, mut sl, mut ss, mut a) = (0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
        let mut y = y0;
        while y < y1 {
            let mut x = x0;
            while x < x1 {
                let i = (y * w + x) * 4;
                let l = d[i] as f64 * 0.299 + d[i + 1] as f64 * 0.587 + d[i + 2] as f64 * 0.114;
                r += d[i] as f64;
                g += d[i + 1] as f64;
                b += d[i + 2] as f64;
                sl += l;
                ss += l * l;
                a += d[i + 3] as f64;
                n += 1.0;
                x += st;
            }
            y += st;
        }
        let mean = sl / n;
        St { r: r / n, g: g / n, b: b / n, std: (ss / n - mean * mean).max(0.0).sqrt(), a: a / n }
    }
    #[allow(clippy::too_many_arguments)]
    fn node(d: &mut [u8], w: usize, h: usize, x0: usize, y0: usize, s: usize, min_s: usize, detail: f64, keep_fine: bool, mask_only: bool) {
        if x0 >= w || y0 >= h {
            return;
        }
        let (x1, y1) = (w.min(x0 + s), h.min(y0 + s));
        let st = stats(d, w, x0, y0, x1, y1);
        if mask_only && st.a < 6.0 {
            return;
        }
        if s > min_s && st.std > detail {
            let hh = s.div_ceil(2);
            node(d, w, h, x0, y0, hh, min_s, detail, keep_fine, mask_only);
            node(d, w, h, x0 + hh, y0, hh, min_s, detail, keep_fine, mask_only);
            node(d, w, h, x0, y0 + hh, hh, min_s, detail, keep_fine, mask_only);
            node(d, w, h, x0 + hh, y0 + hh, hh, min_s, detail, keep_fine, mask_only);
            return;
        }
        if keep_fine && s <= min_s && st.std > detail * 1.8 {
            return;
        }
        let (r, g, b) = (u8c(st.r), u8c(st.g), u8c(st.b));
        for y in y0..y1 {
            for x in x0..x1 {
                let i = (y * w + x) * 4;
                if mask_only && d[i + 3] < 128 {
                    continue;
                }
                d[i] = r;
                d[i + 1] = g;
                d[i + 2] = b;
            }
        }
    }
    let mut y = 0;
    while y < h {
        let mut x = 0;
        while x < w {
            node(d, w, h, x, y, max_s, min_s, detail, keep_fine, mask_only);
            x += max_s;
        }
        y += max_s;
    }
    img
}

fn drag(img: Frame, p: &Params, c: &mut Ctx) -> Frame {
    let (w, h) = (img.width, img.height);
    let mut u = img.to_u32();
    let mut m = vec![0u8; w * h];
    let from = p.str("from");
    for i in 0..m.len() {
        m[i] = if from == "cut-out edges" {
            (img.data[i * 4 + 3] > 127) as u8
        } else {
            let l = lum_of(u[i]) as f64;
            if from == "bright areas" { (l > p.num("thr")) as u8 } else { (l < p.num("thr")) as u8 }
        };
    }
    let step = js_round(p.num("step") * c.k).max(1.0) as usize;
    let max_l = p.num("length") * c.k;
    let mut ta = vec![0f32; 4096];
    let mut tb = vec![0f32; 4096];
    for i in 0..4096 {
        ta[i] = c.rng.next() as f32;
        tb[i] = c.rng.next() as f32;
    }
    let dirs: Vec<&str> = match p.str("dir") {
        "down + left" => vec!["down", "left"],
        "all four" => vec!["down", "up", "left", "right"],
        d => vec![d],
    };
    let chance = p.num("chance");
    for (di, dir) in dirs.iter().enumerate() {
        let vert = *dir == "down" || *dir == "up";
        let (n_lines, l_len) = if vert { (w, h) } else { (h, w) };
        let idx = |n: usize, i: usize| -> usize {
            match *dir {
                "down" => i * w + n,
                "up" => (h - 1 - i) * w + n,
                "right" => n * w + i,
                _ => n * w + w - 1 - i,
            }
        };
        for n in 0..n_lines {
            let g = n / step;
            let (mut last, mut inside, mut end) = (0u32, false, -1.0f64);
            for i in 0..l_len {
                let id = idx(n, i);
                if m[id] != 0 {
                    last = u[id];
                    inside = true;
                    end = -1.0;
                    continue;
                }
                if inside {
                    inside = false;
                    let hh = (g * 131 + (i / step) * 7919 + di * 977) & 4095;
                    end = if (ta[hh] as f64) < chance {
                        ((i as f64 + max_l * (0.1 + 0.9 * (tb[hh] as f64).powf(1.6))) / step as f64).ceil() * step as f64
                    } else {
                        -1.0
                    };
                }
                if (i as f64) < end {
                    u[id] = last;
                }
            }
        }
    }
    Frame::from_u32(w, h, &u)
}

pub fn defs() -> Vec<EffectDef> {
    vec![
        EffectDef::new(
            "cutout",
            "Cut-out subject",
            vec![
                enum_p(
                    "key",
                    "Remove",
                    &["background colour", "brights", "darks", "non-skin", "dull colours", "person (AI)", "face (AI)", "hair (AI)", "clothes (AI)"],
                    "background colour",
                ),
                num("thr", "Tolerance", 0.0, 255.0, 60.0, 1.0),
                enum_p("keep", "Keep", &["largest shape", "largest 3", "everything"], "largest shape"),
                boolean("holes", "Fill holes", true),
                num("block", "Blocky edge", 1.0, 48.0, 1.0, 1.0),
                boolean("inv", "Invert", false),
                num("smooth", "Matte smoothing", 0.0, 8.0, 2.0, 1.0),
            ],
            cutout,
        )
        .temporal(8),
        EffectDef::new(
            "quad",
            "Detail mosaic",
            vec![
                num("min", "Smallest block", 1.0, 32.0, 4.0, 1.0),
                num("max", "Largest block", 8.0, 160.0, 48.0, 1.0),
                num("detail", "Split at detail", 1.0, 80.0, 14.0, 1.0),
                boolean("keepFine", "Keep fine detail", true),
                boolean("maskOnly", "Only on subject", true),
            ],
            quad,
        ),
        EffectDef::new(
            "drag",
            "Pixel drip",
            vec![
                enum_p("dir", "Direction", &["down", "up", "left", "right", "down + left", "all four"], "down"),
                enum_p("from", "Drag from", &["cut-out edges", "bright areas", "dark areas"], "cut-out edges"),
                num("thr", "Threshold", 0.0, 255.0, 140.0, 1.0),
                num("length", "Max length", 4.0, 800.0, 240.0, 1.0),
                num("step", "Stair width", 1.0, 64.0, 14.0, 1.0),
                num("chance", "Drips", 0.0, 1.0, 0.65, 0.01),
            ],
            drag,
        ),
    ]
}

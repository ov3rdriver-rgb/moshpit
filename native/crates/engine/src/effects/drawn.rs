//! Effects that draw through the canvas (effects/drawn.ts): echo, type labels, face glitch, tracking overlay.

use crate::canvas::{Align, Baseline, Canvas};
use crate::effect::{Ctx, EffectDef};
use crate::effects::pixel::{sort_runs, sort_scratch};
use crate::frame::Frame;
use crate::params::*;
use crate::rng::Rng;
use crate::util::*;
use std::collections::HashMap;
use std::f64::consts::PI;

const BLENDS: [&str; 7] = ["difference", "screen", "lighter", "exclusion", "hue", "overlay", "color-dodge"];

// ---------- echo ----------

fn echo(img: Frame, p: &Params, c: &mut Ctx) -> Frame {
    let (w, h) = (img.width as f64, img.height as f64);
    let mut cv = Canvas::from_frame(&img);
    let base = Canvas::from_frame(&img);
    {
        let mut x = cv.ctx();
        x.set_composite(p.str("op"));
        let copies = p.num("copies");
        let mut i = 1.0;
        while i <= copies {
            x.save();
            x.set_alpha(p.num("alpha") * (1.0 - (i - 1.0) / (copies + 1.0)));
            x.translate(w / 2.0 + p.num("dx") * c.k * i, h / 2.0 + p.num("dy") * c.k * i);
            x.rotate((p.num("rot") * i * PI) / 180.0);
            let s = 1.0 + (p.num("scale") / 100.0) * i;
            x.scale(s, s);
            x.draw_image(&base.pix, -w / 2.0, -h / 2.0);
            x.restore();
            i += 1.0;
        }
    }
    cv.to_frame()
}

// ---------- type labels ----------

fn labels(img: Frame, p: &Params, c: &mut Ctx) -> Frame {
    let (w, h) = (img.width as f64, img.height as f64);
    let words: Vec<String> = p.str("text").split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
    if words.is_empty() {
        return img;
    }
    let mut cv = Canvas::from_frame(&img);
    let sz = (p.num("size") * c.k).max(6.0);
    let col = color_hex(p.str("color"));
    let fam = match p.str("font") {
        "mono" => "\"IBM Plex Mono\", ui-monospace, monospace",
        "serif" => "Georgia, \"Times New Roman\", serif",
        _ => "\"Helvetica Neue\", Helvetica, Arial, sans-serif",
    };
    {
        let mut x = cv.ctx();
        x.set_font(&format!("{} {}px {}", if p.is("font", "grotesk") { 600 } else { 500 }, model::jsnum::to_js_string(sz), fam));
        x.set_baseline(Baseline::Middle);
        let mut i = 0.0;
        while i < p.num("count") {
            let wd = &words[(c.rng.next() * words.len() as f64).floor() as usize];
            let tw = x.measure_text(wd);
            let turn = c.rng.next() < p.num("rot");
            let px = c.rng.next() * (w - if turn { sz } else { tw });
            let py = c.rng.next() * (h - if turn { tw } else { sz });
            x.save();
            x.translate(px + if turn { sz / 2.0 } else { tw / 2.0 }, py + if turn { tw / 2.0 } else { sz / 2.0 });
            if turn {
                x.rotate(if c.rng.next() < 0.5 { -PI / 2.0 } else { PI / 2.0 });
            }
            if p.bool("tag") {
                x.set_fill("rgba(255,255,255,.72)");
                x.fill_rect(-tw / 2.0 - sz * 0.25, -sz * 0.62, tw + sz * 0.5, sz * 1.24);
            }
            if p.bool("glow") {
                x.set_shadow(col, sz * 0.5);
            }
            x.set_fill(col);
            x.set_align(Align::Center);
            x.fill_text(wd, 0.0, 0.0);
            x.restore();
            i += 1.0;
        }
    }
    cv.to_frame()
}

// ---------- faces ----------

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Box4 {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

/// Skin-tone blob finder (the engine's face finder without a vision model).
pub fn detect_faces(img: &Frame) -> Vec<Box4> {
    let (w, h) = (img.width, img.height);
    let d = &img.data;
    let s = js_round(w.max(h) as f64 / 140.0).max(1.0) as usize;
    let (gw, gh) = (w / s, h / s);
    let mut m = vec![0u8; gw * gh];
    for gy in 0..gh {
        for gx in 0..gw {
            let i = (gy * s * w + gx * s) * 4;
            m[gy * gw + gx] = is_skin(d[i] as f64, d[i + 1] as f64, d[i + 2] as f64) as u8;
        }
    }
    let mut seen = vec![0u8; m.len()];
    let mut q = vec![0usize; m.len()];
    struct C {
        n: usize,
        x0: usize,
        x1: usize,
        y0: usize,
        y1: usize,
    }
    let mut comps = Vec::new();
    for i in 0..m.len() {
        if m[i] == 0 || seen[i] != 0 {
            continue;
        }
        let (mut qh, mut qt, mut n, mut x0, mut x1, mut y0, mut y1) = (0, 0, 0, gw, 0, gh, 0);
        q[qt] = i;
        qt += 1;
        seen[i] = 1;
        while qh < qt {
            let c = q[qh];
            qh += 1;
            let (cx, cy) = (c % gw, c / gw);
            n += 1;
            x0 = x0.min(cx);
            x1 = x1.max(cx);
            y0 = y0.min(cy);
            y1 = y1.max(cy);
            let nb = [
                if cx > 0 { Some(c - 1) } else { None },
                if cx < gw - 1 { Some(c + 1) } else { None },
                if cy > 0 { Some(c - gw) } else { None },
                if cy < gh - 1 { Some(c + gw) } else { None },
            ];
            for t in nb.into_iter().flatten() {
                if m[t] != 0 && seen[t] == 0 {
                    seen[t] = 1;
                    q[qt] = t;
                    qt += 1;
                }
            }
        }
        comps.push(C { n, x0, x1, y0, y1 });
    }
    let min_n = (gw * gh) as f64 * 0.006;
    let mut kept: Vec<&C> = comps
        .iter()
        .filter(|c| {
            let (bw, bh) = ((c.x1 - c.x0 + 1) as f64, (c.y1 - c.y0 + 1) as f64);
            let asp = bh / bw;
            c.n as f64 >= min_n && c.n as f64 / (bw * bh) > 0.33 && asp > 0.55 && asp < 2.6
        })
        .collect();
    kept.sort_by(|a, b| b.n.cmp(&a.n));
    kept.iter()
        .take(4)
        .map(|c| {
            let w = ((c.x1 - c.x0 + 1) * s) as f64;
            let h = (((c.y1 - c.y0 + 1) * s) as f64).min(w * 1.4);
            Box4 { x: (c.x0 * s) as f64, y: (c.y0 * s) as f64, w, h }
        })
        .collect()
}

fn plural(n: usize, word: &str) -> String {
    format!("{n} {word}{}", if n == 1 { "" } else { "s" })
}

#[derive(Clone, Copy)]
struct R {
    x0: usize,
    y0: usize,
    x1: usize,
    y1: usize,
}

fn face(mut img: Frame, p: &Params, c: &mut Ctx) -> Frame {
    let (w, h) = (img.width, img.height);
    // The host's face mesh where it has one ('face mesh' also limits the glitch to the face outline); 'auto' only
    // needs boxes, from the detector when there is one. No model (or one that fails): the skin-tone finder.
    let v = crate::vision::get();
    let method = p.str("method");
    let meshes = if method == "face mesh" { v.as_ref().and_then(|v| v.faces(&img).ok()) } else { None };
    // The detector's answer: None when the host has no detector, Some(Err) when it failed.
    let detected = if meshes.is_none() && method == "auto" { v.as_ref().and_then(|v| v.face_boxes(&img)) } else { None };
    let no_detector = detected.is_none();
    let found = detected.and_then(Result::ok);
    let fallback = if meshes.is_none() && found.is_none() && method == "auto" && no_detector { v.as_ref().and_then(|v| v.faces(&img).ok()) } else { None };
    let to_box = |b: [f64; 4]| Box4 { x: b[0], y: b[1], w: b[2], h: b[3] };
    let (how, boxes) = match (&meshes, &found, &fallback) {
        (Some(m), _, _) => ("face mesh", m.iter().map(|m| to_box(m.bbox)).collect()),
        (None, Some(f), _) => ("face detector", f.iter().map(|b| to_box(*b)).collect()),
        (None, None, Some(m)) => ("face mesh", m.iter().map(|m| to_box(m.bbox)).collect()),
        _ => ("skin-tone finder", detect_faces(&img)),
    };
    let boxes: Vec<Box4> = boxes;
    c.note(format!("{} · {how}{}", plural(boxes.len(), "face"), if method == "face mesh" && meshes.is_none() { " (no face mesh here)" } else { "" }));
    if boxes.is_empty() {
        return img;
    }
    let before = meshes.as_ref().map(|_| img.data.clone());
    let strength = js_round(p.num("size") * c.k).max(2.0) as usize;
    let pad = p.num("pad");
    let bs: Vec<R> = boxes
        .iter()
        .map(|b| {
            let (px, py) = ((b.w * pad) / 100.0, (b.h * pad) / 100.0);
            let x0 = clamp(js_round(b.x - px), 0.0, w as f64 - 1.0);
            let y0 = clamp(js_round(b.y - py), 0.0, h as f64 - 1.0);
            R {
                x0: x0 as usize,
                y0: y0 as usize,
                x1: clamp(js_round(b.x + b.w + px), x0 + 1.0, w as f64) as usize,
                y1: clamp(js_round(b.y + b.h + py), y0 + 1.0, h as f64) as usize,
            }
        })
        .collect();
    let in_ell = |b: &R, x: usize, y: usize| {
        let (cx, cy) = ((b.x0 + b.x1) as f64 / 2.0, (b.y0 + b.y1) as f64 / 2.0);
        let (rx, ry) = ((b.x1 - b.x0) as f64 / 2.0, (b.y1 - b.y0) as f64 / 2.0);
        let (a, cc) = ((x as f64 - cx) / rx, (y as f64 - cy) / ry);
        a * a + cc * cc <= 1.0
    };
    let action = p.str("action");
    if action == "swap" || action == "ghost" {
        let mut cv = Canvas::from_frame(&img);
        let snap = Canvas::from_frame(&img);
        {
            let mut x = cv.ctx();
            for b in &bs {
                let (bw, bh) = ((b.x1 - b.x0) as f64, (b.y1 - b.y0) as f64);
                let (bx0, by0) = (b.x0 as f64, b.y0 as f64);
                x.save();
                x.begin_path();
                x.ellipse(bx0 + bw / 2.0, by0 + bh / 2.0, bw / 2.0, bh / 2.0);
                x.clip();
                if action == "swap" && !c.sources.is_empty() {
                    let sc = &c.sources[wrap(p.num("src") as i64, c.sources.len() as i64) as usize].canvas.pix;
                    x.set_alpha(clamp(0.35 + p.num("size") / 120.0, 0.0, 1.0));
                    x.draw_image_sub(sc, 0.0, 0.0, w as f64, h as f64, bx0, by0, bw, bh);
                } else if action == "ghost" {
                    x.set_composite("difference");
                    for i in 1..=4 {
                        x.set_alpha(0.55 - i as f64 * 0.1);
                        let dir = if c.rng.next() < 0.5 { -1.0 } else { 1.0 };
                        x.draw_image_sub(&snap.pix, bx0, by0, bw, bh, bx0 + i as f64 * strength as f64 * 0.4 * dir, by0, bw, bh);
                    }
                }
                x.restore();
            }
        }
        img = cv.to_frame();
    } else {
        let mut u = img.to_u32();
        for b in &bs {
            match action {
                "pixelate" => {
                    let mut y0 = b.y0;
                    while y0 < b.y1 {
                        let mut x0 = b.x0;
                        while x0 < b.x1 {
                            let v = u[(h - 1).min(y0 + (strength >> 1)) * w + (w - 1).min(x0 + (strength >> 1))];
                            for y in y0..b.y1.min(y0 + strength) {
                                for x in x0..b.x1.min(x0 + strength) {
                                    if in_ell(b, x, y) {
                                        u[y * w + x] = v;
                                    }
                                }
                            }
                            x0 += strength;
                        }
                        y0 += strength;
                    }
                }
                "melt" => {
                    let bh = (b.y1 - b.y0) as f64;
                    for x in b.x0..b.x1 {
                        let start = b.y0 + (bh * (0.25 + c.rng.next() * 0.35)).floor() as usize;
                        let drip = h.min(b.y1 + (c.rng.next() * strength as f64 * 4.0).floor() as usize);
                        let v0 = start * w + x;
                        for y in start + 1..drip {
                            let t = (y - start) as f64 / (drip - start) as f64;
                            let sy = start + (((y - start) as f64) * (1.0 - t) * 0.25).floor() as usize;
                            let v = u[sy * w + x];
                            u[y * w + x] = if v != 0 { v } else { u[v0] };
                        }
                    }
                }
                "sort" => {
                    let l = b.y1 - b.y0;
                    let mut idx = vec![0usize; l];
                    let mut keys = vec![0u8; l];
                    let mut buf = sort_scratch(l);
                    for x in b.x0..b.x1 {
                        for i in 0..l {
                            idx[i] = (b.y0 + i) * w + x;
                            keys[i] = lum_of(u[idx[i]]) as u8;
                        }
                        sort_runs(&mut u, &idx, &keys, l, 0, 255, Some(((strength * 3) as f64).max(2.0)), &mut c.rng, false, &mut buf);
                    }
                }
                "invert" => {
                    for y in b.y0..b.y1 {
                        for x in b.x0..b.x1 {
                            if in_ell(b, x, y) {
                                u[y * w + x] ^= 0x00ffffff;
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        img = Frame::from_u32(w, h, &u);
    }
    if p.bool("outline") {
        let mut cv = Canvas::from_frame(&img);
        {
            let mut x = cv.ctx();
            x.set_stroke("#3ee0ff");
            x.set_line_width((2.0 * c.k).max(1.0));
            for b in &bs {
                x.stroke_rect(b.x0 as f64 + 0.5, b.y0 as f64 + 0.5, (b.x1 - b.x0) as f64, (b.y1 - b.y0) as f64);
            }
        }
        img = cv.to_frame();
    }
    if let (Some(before), Some(m)) = (before, &meshes) {
        img = keep_outlines(img, &before, m);
    }
    img
}

/// Put back the original pixels outside the faces' outlines (the 'face mesh' region shape).
fn keep_outlines(mut img: Frame, before: &[u8], meshes: &[crate::vision::FaceMesh]) -> Frame {
    let mut cv = Canvas::new(img.width, img.height);
    {
        let mut x = cv.ctx();
        x.set_fill("#fff");
        for m in meshes {
            x.begin_path();
            for (i, p) in m.outline.iter().enumerate() {
                if i == 0 {
                    x.move_to(p[0], p[1]);
                } else {
                    x.line_to(p[0], p[1]);
                }
            }
            x.fill();
        }
    }
    let mask = cv.to_frame().data;
    for i in (0..img.data.len()).step_by(4) {
        if mask[i + 3] < 128 {
            img.data[i..i + 4].copy_from_slice(&before[i..i + 4]);
        }
    }
    img
}

/// The tracker's 'face mesh' mode: the host's mesh, its edges and a label per face.
#[allow(clippy::too_many_arguments)]
fn draw_face_mesh(img: Frame, col: &str, lw: f64, fs: f64, labels: bool, c: &mut Ctx) -> Frame {
    let Some(v) = crate::vision::get() else {
        c.note("face mesh needs the app (no vision model here)");
        return img;
    };
    let meshes = match v.faces(&img) {
        Ok(m) => m,
        Err(e) => {
            c.note(format!("face model unavailable: {e}"));
            return img;
        }
    };
    c.note(format!("{} · face mesh", plural(meshes.len(), "face")));
    let edges = v.mesh_edges();
    let mut cv = Canvas::from_frame(&img);
    {
        let mut x = cv.ctx();
        x.set_stroke(col);
        x.set_fill(col);
        x.set_line_width(lw);
        x.set_font(&format!("500 {}px \"IBM Plex Mono\", ui-monospace, monospace", model::jsnum::to_js_string(fs)));
        x.set_baseline(Baseline::Top);
        for (n, m) in meshes.iter().enumerate() {
            x.begin_path();
            for e in edges {
                let (Some(a), Some(b)) = (m.points.get(e[0]), m.points.get(e[1])) else { continue };
                x.move_to(a[0], a[1]);
                x.line_to(b[0], b[1]);
            }
            x.stroke();
            for p in &m.points {
                x.fill_rect(p[0] - lw, p[1] - lw, lw * 2.0, lw * 2.0);
            }
            if labels {
                x.fill_text(&format!("FACE {n:02}"), m.bbox[0], m.bbox[1] - fs - 2.0);
            }
        }
    }
    cv.to_frame()
}

// ---------- tracking overlay ----------

#[derive(Clone, Copy, Debug)]
struct Pt {
    x: f64,
    y: f64,
    r: f64,
}

fn feature_points(img: &Frame, n: f64, ok: &dyn Fn(usize, usize) -> bool) -> Vec<Pt> {
    let (w, h) = (img.width, img.height);
    let d = &img.data;
    let s = js_round(w.max(h) as f64 / 320.0).max(1.0) as usize;
    let (gw, gh) = (w / s, h / s);
    let mut g = vec![0f32; gw * gh];
    for y in 0..gh {
        for x in 0..gw {
            let i = (y * s * w + x * s) * 4;
            g[y * gw + x] = (d[i] as f64 * 0.299 + d[i + 1] as f64 * 0.587 + d[i + 2] as f64 * 0.114) as f32;
        }
    }
    let mut xx = vec![0f32; gw * gh];
    let mut yy = vec![0f32; gw * gh];
    let mut xy = vec![0f32; gw * gh];
    for y in 1..gh.saturating_sub(1) {
        for x in 1..gw - 1 {
            let i = y * gw + x;
            let ix = g[i + 1] as f64 - g[i - 1] as f64;
            let iy = g[i + gw] as f64 - g[i - gw] as f64;
            xx[i] = (ix * ix) as f32;
            yy[i] = (iy * iy) as f32;
            xy[i] = (ix * iy) as f32;
        }
    }
    let mut cand: Vec<Pt> = Vec::new();
    for y in 2..gh.saturating_sub(2) {
        for x in 2..gw - 2 {
            let (mut a, mut b, mut c) = (0.0f64, 0.0f64, 0.0f64);
            for v in -1i64..=1 {
                for u in -1i64..=1 {
                    let j = ((y as i64 + v) * gw as i64 + x as i64 + u) as usize;
                    a += xx[j] as f64;
                    b += yy[j] as f64;
                    c += xy[j] as f64;
                }
            }
            let r = a * b - c * c - 0.05 * (a + b).powi(2);
            if r > 0.0 {
                let (px, py) = ((x * s) as f64 + s as f64 / 2.0, (y * s) as f64 + s as f64 / 2.0);
                if ok(to_i32(px) as usize, to_i32(py) as usize) {
                    cand.push(Pt { x: px, y: py, r });
                }
            }
        }
    }
    cand.sort_by(|a, b| b.r.partial_cmp(&a.r).unwrap());
    let rad = (w.max(h) as f64) / n.sqrt() / 2.2;
    let cell = rad;
    let cols = (w as f64 / cell).ceil() as i64 + 1;
    let mut grid: HashMap<i64, Vec<Pt>> = HashMap::new();
    let mut out = Vec::new();
    for c in cand {
        if out.len() as f64 >= n {
            break;
        }
        let (cx, cy) = ((c.x / cell).floor() as i64, (c.y / cell).floor() as i64);
        let mut near = false;
        'o: for v in -1..=1 {
            for u in -1..=1 {
                if let Some(arr) = grid.get(&((cy + v) * cols + cx + u)) {
                    for q in arr {
                        if (q.x - c.x).powi(2) + (q.y - c.y).powi(2) < rad * rad {
                            near = true;
                            break 'o;
                        }
                    }
                }
            }
        }
        if near {
            continue;
        }
        out.push(c);
        grid.entry(cy * cols + cx).or_default().push(c);
    }
    out
}

/// Bowyer-Watson, with the seeded jitter that breaks collinear ties.
fn delaunay(pp: &[Pt]) -> Vec<[usize; 3]> {
    let n = pp.len();
    if n < 3 {
        return vec![];
    }
    let mut jitter = Rng::new(1);
    let mut pts: Vec<(f64, f64)> = pp.iter().map(|p| (p.x + jitter.next() * 1e-3, p.y)).collect();
    let (mut x0, mut y0, mut x1, mut y1) = (f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
    for p in &pts {
        x0 = x0.min(p.0);
        y0 = y0.min(p.1);
        x1 = x1.max(p.0);
        y1 = y1.max(p.1);
    }
    let dm = (x1 - x0).max(y1 - y0) * 20.0 + 10.0;
    let (mx, my) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
    pts.push((mx - dm, my - dm));
    pts.push((mx, my + dm));
    pts.push((mx + dm, my - dm));
    let circ = |a: usize, b: usize, c: usize| -> (f64, f64, f64) {
        let (ax, ay) = pts[a];
        let (bx, by) = pts[b];
        let (cx, cy) = pts[c];
        let d = 2.0 * (ax * (by - cy) + bx * (cy - ay) + cx * (ay - by));
        if d.abs() < 1e-12 {
            return (0.0, 0.0, f64::INFINITY);
        }
        let (a2, b2, c2) = (ax * ax + ay * ay, bx * bx + by * by, cx * cx + cy * cy);
        let ux = (a2 * (by - cy) + b2 * (cy - ay) + c2 * (ay - by)) / d;
        let uy = (a2 * (cx - bx) + b2 * (ax - cx) + c2 * (bx - ax)) / d;
        (ux, uy, (ax - ux).powi(2) + (ay - uy).powi(2))
    };
    type T = ([usize; 3], (f64, f64, f64));
    let mut tris: Vec<T> = vec![([n, n + 1, n + 2], circ(n, n + 1, n + 2))];
    for i in 0..n {
        let p = pts[i];
        let mut keep: Vec<T> = Vec::new();
        // An insertion-ordered map of edges: an edge seen twice is shared (null).
        let mut order: Vec<(usize, usize)> = Vec::new();
        let mut edges: HashMap<(usize, usize), Option<(usize, usize)>> = HashMap::new();
        for t in &tris {
            let c = t.1;
            if (p.0 - c.0).powi(2) + (p.1 - c.1).powi(2) < c.2 {
                for (a, b) in [(t.0[0], t.0[1]), (t.0[1], t.0[2]), (t.0[2], t.0[0])] {
                    let key = if a < b { (a, b) } else { (b, a) };
                    match edges.get_mut(&key) {
                        Some(e) => *e = None,
                        None => {
                            edges.insert(key, Some((a, b)));
                            order.push(key);
                        }
                    }
                }
            } else {
                keep.push(*t);
            }
        }
        for key in order {
            if let Some(Some((a, b))) = edges.get(&key) {
                keep.push(([*a, *b, i], circ(*a, *b, i)));
            }
        }
        tris = keep;
    }
    tris.into_iter().filter(|t| t.0[0] < n && t.0[1] < n && t.0[2] < n).map(|t| t.0).collect()
}

#[derive(Clone, Debug)]
struct Blob {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    cx: f64,
    cy: f64,
    hex: String,
    line: String,
}

fn find_blobs(img: &Frame, w: usize, h: usize, p: &Params, ok: &dyn Fn(usize, usize) -> bool) -> Vec<Blob> {
    let d = &img.data;
    let s = js_round(w.max(h) as f64 / 220.0).max(1.0) as usize;
    let (gw, gh) = (w / s, h / s);
    let mut m = vec![0u8; gw * gh];
    let [r0, g0, b0] = hex2rgb(p.str("target"));
    let th = hsv(r0, g0, b0)[0];
    let gg = p.num("groups");
    let from = p.str("from");
    for gy in 0..gh {
        for gx in 0..gw {
            let i = (gy * s * w + gx * s) * 4;
            let (r, g, b) = (d[i] as f64, d[i + 1] as f64, d[i + 2] as f64);
            let l = r * 0.299 + g * 0.587 + b * 0.114;
            let mut v: u8 = 0;
            if from == "colour" || from == "every colour" {
                let [hh, sa, va] = hsv(r, g, b);
                if sa >= p.num("sat") && va > 0.12 {
                    if from == "colour" {
                        let dh = (hh - th).abs();
                        v = (dh.min(360.0 - dh) <= p.num("tol")) as u8;
                    } else {
                        v = (1.0 + ((((hh + 180.0 / gg) % 360.0) / 360.0) * gg).floor()) as u8;
                    }
                }
            } else {
                v = match from {
                    "bright" => l > p.num("thr"),
                    "dark" => l < 255.0 - p.num("thr"),
                    "skin" => is_skin(r, g, b),
                    _ => d[i + 3] > 127,
                } as u8;
            }
            if v != 0 && !ok(gx * s, gy * s) {
                v = 0;
            }
            m[gy * gw + gx] = v;
        }
    }
    let (lab, sizes) = components(&m, gw, gh);
    let min_n = p.num("minSize").max(1.0);
    struct O {
        x0: usize,
        x1: usize,
        y0: usize,
        y1: usize,
        sx: f64,
        sy: f64,
        n: usize,
        r: f64,
        g: f64,
        b: f64,
        grp: u8,
    }
    let mut order: Vec<i32> = Vec::new();
    let mut bb: HashMap<i32, O> = HashMap::new();
    for i in 0..lab.len() {
        let ll = lab[i];
        if ll == 0 || m[i] == 0 || (sizes[ll as usize] as f64) < min_n {
            continue;
        }
        let (gx, gy) = (i % gw, i / gw);
        let o = bb.entry(ll).or_insert_with(|| {
            order.push(ll);
            O { x0: gx, x1: gx, y0: gy, y1: gy, sx: 0.0, sy: 0.0, n: 0, r: 0.0, g: 0.0, b: 0.0, grp: m[i] }
        });
        let j = (gy * s * w + gx * s) * 4;
        o.r += d[j] as f64;
        o.g += d[j + 1] as f64;
        o.b += d[j + 2] as f64;
        o.x0 = o.x0.min(gx);
        o.x1 = o.x1.max(gx);
        o.y0 = o.y0.min(gy);
        o.y1 = o.y1.max(gy);
        o.sx += gx as f64;
        o.sy += gy as f64;
        o.n += 1;
    }
    let mut list: Vec<&O> = order.iter().map(|l| &bb[l]).collect();
    list.sort_by(|a, b| b.n.cmp(&a.n));
    let sf = s as f64;
    list.iter()
        .take(p.num("count").max(0.0) as usize)
        .map(|o| {
            let n = o.n as f64;
            let (r, g, b) = (o.r / n, o.g / n, o.b / n);
            let [hh, sa, _] = hsv(r, g, b);
            let hue = if from == "every colour" { ((o.grp as f64 - 1.0) / gg) * 360.0 } else { hh };
            Blob {
                x: o.x0 as f64 * sf,
                y: o.y0 as f64 * sf,
                w: (o.x1 - o.x0 + 1) as f64 * sf,
                h: (o.y1 - o.y0 + 1) as f64 * sf,
                cx: (o.sx / n) * sf,
                cy: (o.sy / n) * sf,
                hex: rgb2hex(r, g, b),
                line: if sa < 0.12 && from != "every colour" { "#ffffff".into() } else { format!("hsl({},100%,58%)", js_round(hue)) },
            }
        })
        .collect()
}

fn tracker(img: Frame, p: &Params, c: &mut Ctx) -> Frame {
    let (w, h) = (img.width, img.height);
    let col: &str = if p.is("color", "blob colour") { "#39ff6a" } else { color_hex(p.str("color")) };
    let k = c.k;
    let lw = (p.num("width") * k).max(0.5);
    let fs = js_round(12.0 * k).max(9.0);
    if p.is("mode", "face mesh") {
        return draw_face_mesh(img, col, lw, fs, p.bool("labels"), c);
    }
    let mut boxes: Option<Vec<Box4>> = None;
    if p.is("region", "faces only") {
        let b = detect_faces(&img);
        if b.is_empty() {
            c.note("no faces found");
            return img;
        }
        boxes = Some(b);
    }
    let region = p.str("region").to_string();
    let alpha_of = img.data.clone();
    let ok = |x: usize, y: usize| -> bool {
        if region == "cut-out only" {
            return alpha_of[(y * w + x) * 4 + 3] > 127;
        }
        if let Some(bs) = &boxes {
            let (xf, yf) = (x as f64, y as f64);
            return bs.iter().any(|b| xf >= b.x && xf < b.x + b.w && yf >= b.y && yf < b.y + b.h);
        }
        true
    };
    let mut cv = Canvas::from_frame(&img);
    let note: String;
    {
        let mut x = cv.ctx();
        x.set_stroke(col);
        x.set_fill(col);
        x.set_line_width(lw);
        x.set_font(&format!("500 {}px \"IBM Plex Mono\", ui-monospace, monospace", model::jsnum::to_js_string(fs)));
        x.set_baseline(Baseline::Top);
        if p.is("mode", "blobs") {
            let mut blobs = find_blobs(&img, w, h, p, &ok);
            let trail_n = js_round(p.num("trail")).max(0.0) as usize;
            let mut ghosts: Vec<(Blob, usize)> = Vec::new();
            // Each blob's chain back through earlier frames (index 0 is the blob now).
            let mut chains: Vec<Vec<Blob>> = blobs.iter().map(|b| vec![b.clone()]).collect();
            let mut has_chains = false;
            let mut ids: Vec<usize> = (1..=blobs.len()).collect();
            // What the trails are drawn from: each blob (by its head position) and its chain. Smoothing adds the
            // moved blobs after the originals, as the TypeScript Map gains new keys.
            let mut trails: Vec<(f64, f64, usize)> = Vec::new();
            let mut avail_n = 0;
            if trail_n > 0 && c.history.is_some() {
                has_chains = true;
                let mut past: Vec<Vec<Blob>> = Vec::new();
                for n in 1..=trail_n {
                    match c.history(n) {
                        Some(f) => {
                            past.push(find_blobs(&f, w, h, p, &ok));
                            avail_n += 1;
                        }
                        None => past.push(vec![]),
                    }
                }
                let gate = (p.num("gate") * k).max(1.0);
                // Links from one frame's blobs to the next frame back's: index pairs.
                let link = |from: &[Blob], to: &[Blob]| -> Vec<Option<usize>> {
                    let mut used = vec![false; to.len()];
                    from.iter()
                        .map(|a| {
                            let (mut best, mut bd) = (None, gate);
                            for (j, b) in to.iter().enumerate() {
                                let dd = hypot(a.cx - b.cx, a.cy - b.cy);
                                if !used[j] && dd < bd {
                                    bd = dd;
                                    best = Some(j);
                                }
                            }
                            if let Some(j) = best {
                                used[j] = true;
                            }
                            best
                        })
                        .collect()
                };
                let mut back: Vec<Vec<Option<usize>>> = Vec::new();
                let mut prev: &[Blob] = &blobs;
                for fr in &past {
                    back.push(link(prev, fr));
                    prev = fr;
                }
                // Chains as indices into each frame back, then as blobs.
                let mut chain_idx: Vec<Vec<usize>> = Vec::new();
                for (bi, _) in blobs.iter().enumerate() {
                    let mut ch = vec![bi];
                    let mut cur = Some(bi);
                    for l in &back {
                        cur = cur.and_then(|ci| l.get(ci).copied().flatten());
                        match cur {
                            Some(ci) => ch.push(ci),
                            None => break,
                        }
                    }
                    chain_idx.push(ch);
                }
                chains = chain_idx
                    .iter()
                    .enumerate()
                    .map(|(bi, ch)| ch.iter().enumerate().map(|(lvl, &ci)| if lvl == 0 { blobs[bi].clone() } else { past[lvl - 1][ci].clone() }).collect())
                    .collect();
                // IDs: blobs alive across the whole window by where they were at its start; newer ones after.
                let mut order: Vec<usize> = (0..blobs.len()).collect();
                order.sort_by(|&a, &b| {
                    let (ca, cb) = (&chains[a], &chains[b]);
                    let v = cb.len() as f64 - ca.len() as f64;
                    let v = if v != 0.0 { v } else { ca[ca.len() - 1].cx - cb[cb.len() - 1].cx };
                    v.partial_cmp(&0.0).unwrap()
                });
                ids = (0..blobs.len()).map(|b| order.iter().position(|&o| o == b).unwrap() + 1).collect();
                trails = blobs.iter().enumerate().map(|(i, b)| (b.cx, b.cy, i)).collect();
                let sm = js_round(p.num("smooth")).max(0.0) as usize;
                if sm > 0 {
                    for (bi, b) in blobs.iter_mut().enumerate() {
                        let cc = &chains[bi][..chains[bi].len().min(sm + 1)];
                        let dx = cc.iter().map(|q| q.cx).sum::<f64>() / cc.len() as f64 - b.cx;
                        let dy = cc.iter().map(|q| q.cy).sum::<f64>() / cc.len() as f64 - b.cy;
                        b.cx += dx;
                        b.cy += dy;
                        b.x += dx;
                        b.y += dy;
                        trails.push((b.cx, b.cy, bi));
                    }
                }
                // Deaths: blobs 1–3 frames back that no current blob links to fade out as ghosts.
                for (lvl, fr) in past.iter().enumerate().take(3) {
                    for (j, b) in fr.iter().enumerate() {
                        let linked = chain_idx.iter().any(|ch| ch.get(lvl + 1) == Some(&j));
                        if !linked {
                            ghosts.push((b.clone(), lvl + 1));
                        }
                    }
                }
            }
            note = format!("{}{}", plural(blobs.len(), "blob"), if p.is("from", "colour") { format!(" · {}", p.str("target")) } else { String::new() });
            let by_colour = p.is("color", "blob colour");
            if p.bool("invert") {
                x.save();
                x.set_composite("difference");
                x.set_fill("#fff");
                for b in &blobs {
                    x.fill_rect(b.x, b.y, b.w, b.h);
                }
                x.restore();
            }
            if has_chains {
                for &(hx, hy, bi) in &trails {
                    let chain = &chains[bi];
                    if chain.len() < 2 {
                        continue;
                    }
                    let b = &blobs[bi];
                    x.set_stroke(if by_colour { &b.line } else { col });
                    for i in 1..chain.len() {
                        x.set_alpha(0.8 * (1.0 - i as f64 / (chain.len() + 1) as f64));
                        x.begin_path();
                        if i == 1 {
                            x.move_to(hx, hy);
                        } else {
                            x.move_to(chain[i - 1].cx, chain[i - 1].cy);
                        }
                        x.line_to(chain[i].cx, chain[i].cy);
                        x.stroke();
                    }
                }
            }
            for (g, age) in &ghosts {
                x.set_alpha(0.5 * (1.0 - *age as f64 / 4.0));
                x.set_stroke(if by_colour { &g.line } else { col });
                x.stroke_rect(g.x + 0.5, g.y + 0.5, g.w, g.h);
            }
            x.set_alpha(1.0);
            x.set_stroke(col);
            let mut sorted: Vec<&Blob> = blobs.iter().collect();
            sorted.sort_by(|a, b| a.cx.partial_cmp(&b.cx).unwrap());
            x.set_alpha(0.7);
            x.begin_path();
            for (i, b) in sorted.iter().enumerate() {
                if i == 0 {
                    x.move_to(b.cx, b.cy);
                } else {
                    x.line_to(b.cx, b.cy);
                }
            }
            x.stroke();
            x.set_alpha(1.0);
            for (i, b) in blobs.iter().enumerate() {
                let lc: &str = if by_colour { &b.line } else { col };
                let seen = chains[i].len();
                x.set_alpha(if trail_n > 0 && seen - 1 < avail_n.min(2) { (seen as f64 / 3.0).min(1.0) } else { 1.0 });
                x.set_stroke(lc);
                x.set_fill(lc);
                x.stroke_rect(b.x + 0.5, b.y + 0.5, b.w, b.h);
                let ch = (6.0 * k).max(4.0);
                x.begin_path();
                x.move_to(b.cx - ch, b.cy);
                x.line_to(b.cx + ch, b.cy);
                x.move_to(b.cx, b.cy - ch);
                x.line_to(b.cx, b.cy + ch);
                x.stroke();
                if p.bool("labels") {
                    let tag = if p.is("from", "colour") || p.is("from", "every colour") { format!("  {}", b.hex.to_uppercase()) } else { String::new() };
                    let t = format!("ID {:02}{}  {},{}", ids[i], tag, js_round(b.cx), js_round(b.cy));
                    let ly = if b.y - fs - 4.0 < 0.0 { b.y + b.h } else { b.y - fs - 4.0 };
                    let tw = x.measure_text(&t);
                    x.fill_rect(b.x, ly, tw + 8.0, fs + 4.0);
                    x.set_fill(if lc == "#000000" { "#fff" } else { "#000" });
                    x.fill_text(&t, b.x + 4.0, ly + 2.0);
                }
            }
            x.set_alpha(1.0);
        } else {
            let pts = feature_points(&img, p.num("points"), &ok);
            let max_l = p.num("link") * k;
            note = format!("{} points", pts.len());
            x.begin_path();
            if p.is("mode", "mesh") {
                let mut seen = std::collections::HashSet::new();
                for t in delaunay(&pts) {
                    for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
                        let key = if a < b { (a, b) } else { (b, a) };
                        if !seen.insert(key) {
                            continue;
                        }
                        let (pa, pb) = (pts[a], pts[b]);
                        if hypot(pa.x - pb.x, pa.y - pb.y) > max_l {
                            continue;
                        }
                        x.move_to(pa.x, pa.y);
                        x.line_to(pb.x, pb.y);
                    }
                }
            } else {
                for i in 0..pts.len() {
                    let (mut best, mut bd) = (None, f64::INFINITY);
                    for j in 0..pts.len() {
                        if i == j {
                            continue;
                        }
                        let dd = hypot(pts[i].x - pts[j].x, pts[i].y - pts[j].y);
                        if dd < bd && dd < max_l {
                            bd = dd;
                            best = Some(j);
                        }
                    }
                    if let Some(b) = best {
                        x.move_to(pts[i].x, pts[i].y);
                        x.line_to(pts[b].x, pts[b].y);
                    }
                }
            }
            x.stroke();
            let r = (3.2 * k).max(2.0);
            let mesh = p.is("mode", "mesh");
            for (i, q) in pts.iter().enumerate() {
                x.begin_path();
                x.circle(q.x, q.y, r);
                if mesh {
                    x.stroke();
                } else {
                    x.fill();
                }
                if p.bool("labels") && !mesh {
                    x.fill_text(&format!("{i:03}"), q.x + r + 2.0, q.y + r);
                }
            }
        }
    }
    c.note(note);
    cv.to_frame()
}

pub fn defs_tracker_labels() -> Vec<EffectDef> {
    let mut colors: Vec<&'static str> = COLOR_NAMES.to_vec();
    colors.push("blob colour");
    vec![
        EffectDef::new(
            "tracker",
            "Tracking overlay",
            vec![
                enum_p("mode", "Mode", &["mesh", "blobs", "points + lines", "face mesh"], "mesh"),
                enum_p("region", "Region", &["whole frame", "faces only", "cut-out only"], "whole frame"),
                num("points", "Points", 8.0, 300.0, 90.0, 1.0),
                num("link", "Max line length", 20.0, 700.0, 170.0, 1.0),
                enum_p("from", "Blobs from", &["bright", "dark", "skin", "colour", "every colour", "cut-out"], "bright"),
                color("target", "Track colour", "#ff2a2a"),
                num("tol", "Hue range °", 2.0, 90.0, 22.0, 1.0),
                num("groups", "Colour groups", 2.0, 12.0, 6.0, 1.0),
                num("sat", "Min saturation", 0.0, 1.0, 0.3, 0.01),
                num("minSize", "Min blob size", 1.0, 200.0, 6.0, 1.0),
                num("thr", "Blob threshold", 0.0, 255.0, 175.0, 1.0),
                num("count", "Max blobs", 1.0, 30.0, 8.0, 1.0),
                boolean("invert", "Invert inside boxes", true),
                enum_p("color", "Line colour", &colors, "green"),
                num("width", "Line width", 0.5, 6.0, 1.5, 0.1),
                boolean("labels", "ID labels", true),
                num("trail", "Trail frames", 0.0, 16.0, 0.0, 1.0),
                num("gate", "Max jump", 4.0, 400.0, 80.0, 1.0),
                num("smooth", "Smoothing", 0.0, 4.0, 1.0, 1.0),
            ],
            tracker,
        )
        .temporal(16),
        EffectDef::new(
            "labels",
            "Type labels",
            vec![
                text("text", "Words", "Ears, Neck, Hands, Skin, Hair, Head, Legs"),
                num("count", "How many", 1.0, 40.0, 10.0, 1.0),
                num("size", "Size", 8.0, 160.0, 22.0, 1.0),
                enum_p("font", "Face", &["grotesk", "mono", "serif"], "grotesk"),
                enum_p("color", "Colour", &COLOR_NAMES, "black"),
                num("rot", "Turn 90° chance", 0.0, 1.0, 0.3, 0.01),
                boolean("tag", "Tag background", false),
                boolean("glow", "Glow", false),
            ],
            labels,
        ),
        EffectDef::new(
            "face",
            "Face glitch",
            vec![
                enum_p("method", "Detector", &["auto", "skin tone", "face mesh"], "auto"),
                enum_p("action", "Action", &["pixelate", "melt", "sort", "swap", "invert", "ghost"], "melt"),
                num("size", "Strength", 2.0, 120.0, 40.0, 1.0),
                num("pad", "Padding %", 0.0, 80.0, 15.0, 1.0),
                source("src", "Swap source", 1.0, false),
                boolean("outline", "Show boxes", false),
            ],
            face,
        ),
    ]
}

pub fn defs_echo() -> Vec<EffectDef> {
    vec![EffectDef::new(
        "echo",
        "Echo feedback",
        vec![
            num("copies", "Copies", 1.0, 12.0, 4.0, 1.0),
            num("scale", "Scale %/copy", -12.0, 12.0, 3.0, 0.1),
            num("rot", "Rotate°/copy", -12.0, 12.0, 1.5, 0.1),
            num("dx", "Drift X", -80.0, 80.0, 10.0, 1.0),
            num("dy", "Drift Y", -80.0, 80.0, 0.0, 1.0),
            enum_p("op", "Blend", &BLENDS, "difference"),
            num("alpha", "Opacity", 0.0, 1.0, 0.6, 0.01),
        ],
        echo,
    )]
}

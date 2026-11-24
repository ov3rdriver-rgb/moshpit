//! Blob tracker (native only): regions found by brightness, colour, skin, a cut-out or motion, followed from frame
//! to frame, and drawn as interface graphics. Each blob gets a box (rectangle, square, ellipse, circle or corner
//! brackets) with an optional treatment inside it (hatching, invert, a patch from elsewhere, X-ray, duotone,
//! glitch, solid), a marker (dot, plus, cross, polygon), connections to the others (chain, nearest, star, full,
//! minimum spanning tree) routed straight, as a spline, a smooth or stepped bend, or as circuit traces, a readout
//! (ID, coordinates, size, area, colour, share of the frame, a matrix) and, behind it all, a grid on the frame's
//! edges or through its centre.
//!
//! It replaces the Tracking overlay's blob mode in the app (that mode stays in the engine only for parity with the
//! TypeScript engine). Sizes are authored at 1024 px on the long side.

use crate::canvas::{Baseline, Canvas};
use crate::effect::{Ctx, EffectDef};
use crate::effects::drawn::{Blob, find_blobs};
use crate::frame::Frame;
use crate::params::*;
use crate::util::*;
use std::f64::consts::PI;

/// One tracked blob: where it is now, its ID, its path back through earlier frames (newest first).
struct Tracked {
    b: Blob,
    id: usize,
    path: Vec<(f64, f64)>,
}

fn blobs_at(c: &Ctx, img: &Frame, p: &Params, n: usize) -> Option<Vec<Blob>> {
    let (w, h) = (img.width, img.height);
    let before = if p.is("from", "motion") { c.history(n + 1) } else { None };
    if p.is("from", "motion") && before.is_none() {
        return Some(vec![]);
    }
    Some(find_blobs(img, w, h, p, &|_, _| true, before.as_ref()))
}

/// The blobs now, linked back through `trail` earlier frames (nearest within `gate`), numbered so that a blob
/// keeps its ID while it lives, and eased towards where it has been (`smooth`).
fn track(img: &Frame, p: &Params, c: &Ctx) -> Vec<Tracked> {
    let now = blobs_at(c, img, p, 0).unwrap_or_default();
    let trail = js_round(p.num("trail")).max(0.0) as usize;
    let gate = (p.num("gate") * c.k).max(1.0);
    let mut past: Vec<Vec<Blob>> = vec![];
    if trail > 0 && c.history.is_some() {
        for n in 1..=trail {
            match c.history(n) {
                Some(f) => past.push(blobs_at(c, &f, p, n).unwrap_or_default()),
                None => break,
            }
        }
    }
    // Each blob's chain back (indices into each earlier frame).
    let mut paths: Vec<Vec<usize>> = (0..now.len()).map(|i| vec![i]).collect();
    let mut prev: &[Blob] = &now;
    let mut alive: Vec<usize> = (0..now.len()).collect();
    for fr in &past {
        let mut used = vec![false; fr.len()];
        let mut next_alive = vec![];
        for &bi in &alive {
            let cur = &prev[*paths[bi].last().unwrap()];
            let mut best: Option<(usize, f64)> = None;
            for (j, b) in fr.iter().enumerate() {
                let d = hypot(cur.cx - b.cx, cur.cy - b.cy);
                if !used[j] && d < best.map_or(gate, |x| x.1) {
                    best = Some((j, d));
                }
            }
            if let Some((j, _)) = best {
                used[j] = true;
                paths[bi].push(j);
                next_alive.push(bi);
            }
        }
        alive = next_alive;
        prev = fr;
    }
    // IDs: the longest-lived first, then left to right where they started.
    let start_x = |bi: usize| -> f64 {
        let ch = &paths[bi];
        let lvl = ch.len() - 1;
        if lvl == 0 { now[bi].cx } else { past[lvl - 1][ch[lvl]].cx }
    };
    let mut order: Vec<usize> = (0..now.len()).collect();
    order.sort_by(|&a, &b| paths[b].len().cmp(&paths[a].len()).then(start_x(a).total_cmp(&start_x(b))));
    let sm = js_round(p.num("smooth")).max(0.0) as usize;
    (0..now.len())
        .map(|bi| {
            let pts: Vec<(f64, f64)> = paths[bi]
                .iter()
                .enumerate()
                .map(|(lvl, &j)| if lvl == 0 { (now[bi].cx, now[bi].cy) } else { (past[lvl - 1][j].cx, past[lvl - 1][j].cy) })
                .collect();
            let mut b = now[bi].clone();
            if sm > 0 && pts.len() > 1 {
                let take = &pts[..pts.len().min(sm + 1)];
                let (mx, my) = (take.iter().map(|q| q.0).sum::<f64>() / take.len() as f64, take.iter().map(|q| q.1).sum::<f64>() / take.len() as f64);
                let (dx, dy) = (mx - b.cx, my - b.cy);
                b.cx += dx;
                b.cy += dy;
                b.x += dx;
                b.y += dy;
            }
            Tracked { b, id: order.iter().position(|&o| o == bi).unwrap() + 1, path: pts }
        })
        .collect()
}

/// A blob's box after padding and shape: (x, y, w, h).
fn boxed(b: &Blob, shape: &str, pad: f64) -> (f64, f64, f64, f64) {
    let (mut x, mut y, mut w, mut h) = (b.x - pad, b.y - pad, (b.w + 2.0 * pad).max(1.0), (b.h + 2.0 * pad).max(1.0));
    if matches!(shape, "square" | "circle") {
        let s = w.max(h);
        x -= (s - w) / 2.0;
        y -= (s - h) / 2.0;
        w = s;
        h = s;
    }
    (x, y, w, h)
}

fn inside(shape: &str, bx: (f64, f64, f64, f64), px: f64, py: f64) -> bool {
    let (x, y, w, h) = bx;
    if matches!(shape, "ellipse" | "circle") {
        let (u, v) = ((px - x - w / 2.0) / (w / 2.0), (py - y - h / 2.0) / (h / 2.0));
        u * u + v * v <= 1.0
    } else {
        px >= x && px < x + w && py >= y && py < y + h
    }
}

fn hash(a: u64, b: u64) -> f64 {
    let mut x = a.wrapping_mul(0x9e3779b97f4a7c15) ^ b.wrapping_mul(0xbf58476d1ce4e5b9);
    x ^= x >> 31;
    x = x.wrapping_mul(0x94d049bb133111eb);
    x ^= x >> 29;
    (x >> 11) as f64 / (1u64 << 53) as f64
}

/// The pixel treatments inside each box (hatching and solid are drawn with the lines).
fn fill_boxes(img: &mut Frame, list: &[Tracked], p: &Params, k: f64, seed: u64) {
    let mode = p.str("fill");
    if !matches!(mode, "invert" | "random patch" | "x-ray" | "duotone" | "glitch") {
        return;
    }
    let (w, h) = (img.width, img.height);
    let src = img.clone();
    let amt = p.num("fillAmt");
    let shape = p.str("shape");
    let pad = p.num("pad") * k;
    let band = (4.0 * k).max(1.0);
    for t in list {
        let bx = boxed(&t.b, shape, pad);
        let (x0, y0) = (bx.0.floor().max(0.0) as usize, bx.1.floor().max(0.0) as usize);
        let (x1, y1) = (((bx.0 + bx.2).ceil()).min(w as f64).max(0.0) as usize, ((bx.1 + bx.3).ceil()).min(h as f64).max(0.0) as usize);
        let id = t.id as u64;
        // A patch from elsewhere: where it comes from stays with the blob's ID.
        let (ox, oy) = ((hash(seed, id * 2) * w as f64) as i64, (hash(seed, id * 2 + 1) * h as f64) as i64);
        for y in y0..y1 {
            // Glitch: bands of rows pushed sideways, red split from blue.
            let shift = if mode == "glitch" { ((hash(seed ^ id, (y as f64 / band) as u64) - 0.5) * bx.2 * 0.4) as i64 } else { 0 };
            for x in x0..x1 {
                if !inside(shape, bx, x as f64 + 0.5, y as f64 + 0.5) {
                    continue;
                }
                let i = (y * w + x) * 4;
                let s = &src.data[i..i + 4];
                let at = |xx: i64, yy: i64| -> &[u8] {
                    let (xx, yy) = (xx.rem_euclid(w as i64) as usize, yy.rem_euclid(h as i64) as usize);
                    let j = (yy * w + xx) * 4;
                    &src.data[j..j + 4]
                };
                let l = 0.299 * s[0] as f64 + 0.587 * s[1] as f64 + 0.114 * s[2] as f64;
                let out: [f64; 3] = match mode {
                    "invert" => [255.0 - s[0] as f64, 255.0 - s[1] as f64, 255.0 - s[2] as f64],
                    "random patch" => {
                        let q = at(x as i64 + ox, y as i64 + oy);
                        [q[0] as f64, q[1] as f64, q[2] as f64]
                    }
                    "x-ray" => {
                        let v = 255.0 - l;
                        let v = clamp((v - 128.0) * 1.4 + 128.0, 0.0, 255.0);
                        [v * 0.55, v * 0.88, v]
                    }
                    "duotone" => {
                        let v = clamp((l - 128.0) * 3.0 + 128.0, 0.0, 255.0);
                        [v, v, v]
                    }
                    _ => {
                        let r = at(x as i64 + shift + (6.0 * k) as i64, y as i64);
                        let g = at(x as i64 + shift, y as i64);
                        let b = at(x as i64 + shift - (6.0 * k) as i64, y as i64);
                        [r[0] as f64, g[1] as f64, b[2] as f64]
                    }
                };
                for ch in 0..3 {
                    let v = img.data[i + ch] as f64;
                    img.data[i + ch] = crate::frame::u8c(v + (out[ch] - v) * amt);
                }
            }
        }
    }
}

/// The connections between blob centres, as index pairs.
fn edges(pts: &[(f64, f64)], how: &str, max_len: f64) -> Vec<(usize, usize)> {
    let n = pts.len();
    let d = |a: usize, b: usize| hypot(pts[a].0 - pts[b].0, pts[a].1 - pts[b].1);
    let ok = |a: usize, b: usize| max_len <= 0.0 || d(a, b) <= max_len;
    let mut out = vec![];
    match how {
        "chain" => {
            let mut by_x: Vec<usize> = (0..n).collect();
            by_x.sort_by(|&a, &b| pts[a].0.total_cmp(&pts[b].0));
            for w in by_x.windows(2) {
                if ok(w[0], w[1]) {
                    out.push((w[0], w[1]));
                }
            }
        }
        "nearest" => {
            for a in 0..n {
                if let Some(b) = (0..n).filter(|&b| b != a && ok(a, b)).min_by(|&x, &y| d(a, x).total_cmp(&d(a, y))) {
                    if !out.contains(&(b, a)) {
                        out.push((a, b));
                    }
                }
            }
        }
        "star" => {
            // Every blob to the topmost one.
            if let Some(hub) = (0..n).min_by(|&a, &b| pts[a].1.total_cmp(&pts[b].1)) {
                for a in 0..n {
                    if a != hub && ok(hub, a) {
                        out.push((hub, a));
                    }
                }
            }
        }
        "full" => {
            for a in 0..n {
                for b in a + 1..n {
                    if ok(a, b) {
                        out.push((a, b));
                    }
                }
            }
        }
        "tree" => {
            // Prim's minimum spanning tree.
            if n > 1 {
                let mut inn = vec![false; n];
                let mut best = vec![(f64::INFINITY, 0usize); n];
                inn[0] = true;
                for b in 1..n {
                    best[b] = (d(0, b), 0);
                }
                for _ in 1..n {
                    let Some(v) = (0..n).filter(|&v| !inn[v]).min_by(|&x, &y| best[x].0.total_cmp(&best[y].0)) else { break };
                    inn[v] = true;
                    if ok(best[v].1, v) {
                        out.push((best[v].1, v));
                    }
                    for u in 0..n {
                        if !inn[u] && d(v, u) < best[u].0 {
                            best[u] = (d(v, u), v);
                        }
                    }
                }
            }
        }
        _ => {}
    }
    out
}

/// One connection, routed: straight, a spline that bows to one side, a smooth S-bend, a stepped right-angle
/// route, or circuit traces (straight runs and 45° diagonals, with pads at the ends).
fn route(x: &mut crate::canvas::Ctx, a: (f64, f64), b: (f64, f64), how: &str, bend: f64, balance: f64, corner: f64, pad: f64) {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    x.begin_path();
    x.move_to(a.0, a.1);
    match how {
        "spline" => {
            // Bowed sideways by Bend, leaning towards one end by Balance.
            let (nx, ny) = (-dy, dx);
            let off = (bend - 0.5) * 1.2;
            let (t1, t2) = (balance * 0.66, 0.34 + balance * 0.66);
            x.bezier_to(a.0 + dx * t1 + nx * off, a.1 + dy * t1 + ny * off, a.0 + dx * t2 + nx * off, a.1 + dy * t2 + ny * off, b.0, b.1);
        }
        "smooth bend" => {
            // Out sideways, across at Corner, in sideways; Bend sets how round, Balance horizontal or vertical.
            if balance <= 0.5 {
                let m = a.0 + dx * corner;
                let r = bend.max(0.05);
                x.bezier_to(a.0 + (m - a.0) * (1.0 + r), a.1, b.0 - (b.0 - m) * (1.0 + r), b.1, b.0, b.1);
            } else {
                let m = a.1 + dy * corner;
                let r = bend.max(0.05);
                x.bezier_to(a.0, a.1 + (m - a.1) * (1.0 + r), b.0, b.1 - (b.1 - m) * (1.0 + r), b.0, b.1);
            }
        }
        "step bend" => {
            if balance <= 0.5 {
                let m = a.0 + dx * corner;
                x.line_to(m, a.1);
                x.line_to(m, b.1);
            } else {
                let m = a.1 + dy * corner;
                x.line_to(a.0, m);
                x.line_to(b.0, m);
            }
            x.line_to(b.0, b.1);
        }
        "traces" => {
            // A run, a 45° diagonal for the difference, a run: the diagonal sits at Corner.
            let (ax, ay) = (dx.abs(), dy.abs());
            let (sx, sy) = (dx.signum(), dy.signum());
            if ax >= ay {
                let run = ax - ay;
                let p1 = (a.0 + sx * run * corner, a.1);
                x.line_to(p1.0, p1.1);
                x.line_to(p1.0 + sx * ay, b.1);
            } else {
                let run = ay - ax;
                let p1 = (a.0, a.1 + sy * run * corner);
                x.line_to(p1.0, p1.1);
                x.line_to(b.0, p1.1 + sy * ax);
            }
            x.line_to(b.0, b.1);
        }
        _ => x.line_to(b.0, b.1),
    }
    x.stroke();
    if how == "traces" {
        for q in [a, b] {
            x.begin_path();
            x.circle(q.0, q.1, pad);
            x.stroke();
        }
    }
}

fn marker(x: &mut crate::canvas::Ctx, t: &Tracked, bx: (f64, f64, f64, f64), p: &Params, k: f64) {
    let kind = p.str("marker");
    let (cx, cy) = (t.b.cx, t.b.cy);
    let r = (p.num("markerSize") * k).max(1.0);
    let rot = p.num("markerRot").to_radians();
    let stretch = p.bool("stretch");
    match kind {
        "dot" => {
            x.begin_path();
            x.circle(cx, cy, r / 2.0);
            x.fill();
        }
        "plus" | "cross" => {
            let base = if kind == "cross" { PI / 4.0 } else { 0.0 } + rot;
            x.begin_path();
            for i in 0..2 {
                let a = base + i as f64 * PI / 2.0;
                let (c, s) = (a.cos(), a.sin());
                // Stretched: each arm runs to the box's edge along its direction.
                let len = if stretch {
                    let (hw, hh) = (bx.2 / 2.0, bx.3 / 2.0);
                    let tx = if c.abs() > 1e-6 { hw / c.abs() } else { f64::INFINITY };
                    let ty = if s.abs() > 1e-6 { hh / s.abs() } else { f64::INFINITY };
                    tx.min(ty)
                } else {
                    r
                };
                x.move_to(cx - c * len, cy - s * len);
                x.line_to(cx + c * len, cy + s * len);
            }
            x.stroke();
        }
        "polygon" => {
            let n = js_round(p.num("sides")).clamp(3.0, 12.0) as usize;
            x.begin_path();
            for i in 0..n {
                let a = rot - PI / 2.0 + i as f64 * 2.0 * PI / n as f64;
                let (px, py) = (cx + a.cos() * r, cy + a.sin() * r);
                if i == 0 {
                    x.move_to(px, py);
                } else {
                    x.line_to(px, py);
                }
            }
            x.close_path();
            if p.bool("markerFill") {
                x.fill();
            } else {
                x.stroke();
            }
        }
        _ => {}
    }
}

fn units(v: f64, of: f64, pct: bool) -> String {
    if pct { format!("{:.1}%", v / of * 100.0) } else { format!("{}", js_round(v)) }
}

/// A blob's readout.
fn readout(t: &Tracked, bx: (f64, f64, f64, f64), p: &Params, w: f64, h: f64) -> Vec<String> {
    let pct = p.is("units", "percent");
    match p.str("label") {
        "id" => vec![format!("ID {:02}", t.id)],
        "coordinates" => vec![format!("X {}  Y {}", units(t.b.cx, w, pct), units(t.b.cy, h, pct))],
        "dimensions" => vec![format!("W {}  H {}", units(bx.2, w, pct), units(bx.3, h, pct))],
        "area" => vec![format!("{} px²", js_round(bx.2 * bx.3))],
        "hex" => vec![t.b.hex.to_uppercase()],
        "percent" => vec![format!("{:.1}%", bx.2 * bx.3 / (w * h) * 100.0)],
        "matrix" => vec![
            format!("[{:>6} {:>6}]", units(t.b.cx, w, pct), units(t.b.cy, h, pct)),
            format!("[{:>6} {:>6}]", units(bx.2, w, pct), units(bx.3, h, pct)),
        ],
        _ => vec![],
    }
}

fn grid(x: &mut crate::canvas::Ctx, list: &[Tracked], p: &Params, k: f64, w: f64, h: f64, fs: f64) {
    let mode = p.str("grid");
    if mode == "off" {
        return;
    }
    let step = (p.num("gridStep") * k).max(4.0);
    let pct = p.is("units", "percent");
    let tick = (5.0 * k).max(2.0);
    if mode == "edge" {
        // Rulers on all four edges, a longer, numbered tick every fourth.
        x.set_alpha(p.num("opacity") * 0.8);
        x.begin_path();
        let mut i = 0;
        let mut v = 0.0;
        while v <= w {
            let l = if i % 4 == 0 { tick * 2.0 } else { tick };
            x.move_to(v, 0.0);
            x.line_to(v, l);
            x.move_to(v, h);
            x.line_to(v, h - l);
            v += step;
            i += 1;
        }
        let (mut i, mut v) = (0, 0.0);
        while v <= h {
            let l = if i % 4 == 0 { tick * 2.0 } else { tick };
            x.move_to(0.0, v);
            x.line_to(l, v);
            x.move_to(w, v);
            x.line_to(w - l, v);
            v += step;
            i += 1;
        }
        x.stroke();
        let (mut i, mut v) = (0, 0.0);
        while v <= w {
            if i % 4 == 0 && i > 0 {
                x.fill_text(&units(v, w, pct), v + 2.0, tick * 2.0 + 1.0);
            }
            v += step;
            i += 1;
        }
        let (mut i, mut v) = (0, 0.0);
        while v <= h {
            if i % 4 == 0 && i > 0 {
                x.fill_text(&units(v, h, pct), tick * 2.0 + 2.0, v + 1.0);
            }
            v += step;
            i += 1;
        }
        // Each blob projected onto the top and left rulers.
        x.set_alpha(p.num("opacity") * 0.35);
        x.begin_path();
        for t in list {
            x.move_to(t.b.cx, 0.0);
            x.line_to(t.b.cx, t.b.cy);
            x.move_to(0.0, t.b.cy);
            x.line_to(t.b.cx, t.b.cy);
        }
        x.stroke();
    } else {
        // A faint grid from the centre out, the axes through the centre, numbered from it (up is positive).
        let (ox, oy) = (w / 2.0, h / 2.0);
        x.set_alpha(p.num("opacity") * 0.18);
        x.begin_path();
        let mut v = 0.0;
        while v <= w / 2.0 {
            for s in [-1.0, 1.0] {
                x.move_to(ox + s * v, 0.0);
                x.line_to(ox + s * v, h);
            }
            v += step;
        }
        let mut v = 0.0;
        while v <= h / 2.0 {
            for s in [-1.0, 1.0] {
                x.move_to(0.0, oy + s * v);
                x.line_to(w, oy + s * v);
            }
            v += step;
        }
        x.stroke();
        x.set_alpha(p.num("opacity") * 0.7);
        x.begin_path();
        x.move_to(ox, 0.0);
        x.line_to(ox, h);
        x.move_to(0.0, oy);
        x.line_to(w, oy);
        x.stroke();
        let mut v = step * 2.0;
        while v <= w / 2.0 {
            for s in [-1.0, 1.0] {
                x.fill_text(&units(s * v, w, pct), ox + s * v + 2.0, oy + 2.0);
            }
            v += step * 2.0;
        }
        let mut v = step * 2.0;
        while v <= h / 2.0 {
            for s in [-1.0, 1.0] {
                x.fill_text(&units(-s * v, h, pct), ox + 3.0, oy + s * v + 2.0 - fs / 2.0);
            }
            v += step * 2.0;
        }
    }
    x.set_alpha(p.num("opacity"));
}

fn run(mut img: Frame, p: &Params, c: &mut Ctx) -> Frame {
    let (w, h) = (img.width, img.height);
    let (wf, hf) = (w as f64, h as f64);
    let k = c.k;
    let seed = (c.rng() * 4294967296.0) as u64;
    let list = track(&img, p, c);
    c.note(format!("{} blob{}", list.len(), if list.len() == 1 { "" } else { "s" }));
    fill_boxes(&mut img, &list, p, k, seed);
    let col = p.str("color").to_string();
    let by_blob = p.bool("byBlob");
    let lw = (p.num("width") * k).max(0.5);
    let fs = js_round(p.num("fontSize") * k).max(6.0);
    let shape = p.str("shape").to_string();
    let pad = p.num("pad") * k;
    let op = p.num("opacity");
    let mut cv = Canvas::from_frame(&img);
    {
        let mut x = cv.ctx();
        x.set_line_width(lw);
        x.set_stroke(&col);
        x.set_fill(&col);
        x.set_alpha(op);
        x.set_font(&format!("500 {}px \"{}\", ui-monospace, monospace", model::jsnum::to_js_string(fs), p.str("font")));
        x.set_baseline(Baseline::Top);
        grid(&mut x, &list, p, k, wf, hf, fs);
        let colour = |t: &Tracked| if by_blob { t.b.line.clone() } else { col.clone() };
        // Trails: each blob's path back, fading.
        for t in &list {
            if t.path.len() < 2 {
                continue;
            }
            x.set_stroke(&colour(t));
            for i in 1..t.path.len() {
                x.set_alpha(op * 0.8 * (1.0 - i as f64 / (t.path.len() + 1) as f64));
                x.begin_path();
                x.move_to(t.path[i - 1].0, t.path[i - 1].1);
                x.line_to(t.path[i].0, t.path[i].1);
                x.stroke();
            }
        }
        // Connections.
        let pts: Vec<(f64, f64)> = list.iter().map(|t| (t.b.cx, t.b.cy)).collect();
        x.set_alpha(op * 0.85);
        x.set_stroke(&col);
        for (a, b) in edges(&pts, p.str("links"), p.num("maxLink") * k) {
            if by_blob {
                x.set_stroke(&list[a].b.line);
            }
            route(&mut x, pts[a], pts[b], p.str("route"), p.num("bend"), p.num("balance"), p.num("corner"), (3.0 * k).max(1.5));
        }
        x.set_alpha(op);
        for t in &list {
            let lc = colour(t);
            x.set_stroke(&lc);
            x.set_fill(&lc);
            let bx = boxed(&t.b, &shape, pad);
            // Hatching and solid fills, inside the box's shape.
            match p.str("fill") {
                "hatch" | "solid" => {
                    x.save();
                    x.begin_path();
                    if matches!(shape.as_str(), "ellipse" | "circle") {
                        x.ellipse(bx.0 + bx.2 / 2.0, bx.1 + bx.3 / 2.0, bx.2 / 2.0, bx.3 / 2.0);
                    } else {
                        x.move_to(bx.0, bx.1);
                        x.line_to(bx.0 + bx.2, bx.1);
                        x.line_to(bx.0 + bx.2, bx.1 + bx.3);
                        x.line_to(bx.0, bx.1 + bx.3);
                        x.close_path();
                    }
                    x.clip();
                    x.set_alpha(op * p.num("fillAmt") * if p.is("fill", "solid") { 0.5 } else { 0.9 });
                    if p.is("fill", "solid") {
                        x.fill_rect(bx.0, bx.1, bx.2, bx.3);
                    } else {
                        let gap = (6.0 * k).max(3.0);
                        x.begin_path();
                        let mut s = -bx.3;
                        while s < bx.2 {
                            x.move_to(bx.0 + s, bx.1 + bx.3);
                            x.line_to(bx.0 + s + bx.3, bx.1);
                            s += gap;
                        }
                        x.stroke();
                    }
                    x.restore();
                    x.set_line_width(lw);
                    x.set_stroke(&lc);
                    x.set_fill(&lc);
                    x.set_alpha(op);
                }
                _ => {}
            }
            match shape.as_str() {
                "rectangle" | "square" => x.stroke_rect(bx.0 + 0.5, bx.1 + 0.5, bx.2, bx.3),
                "ellipse" | "circle" => {
                    x.begin_path();
                    x.ellipse(bx.0 + bx.2 / 2.0, bx.1 + bx.3 / 2.0, bx.2 / 2.0, bx.3 / 2.0);
                    x.stroke();
                }
                "corners" => {
                    // Brackets at the four corners, a fifth of the shorter side long.
                    let l = bx.2.min(bx.3) * 0.22;
                    x.begin_path();
                    for (px, py, sx, sy) in [(bx.0, bx.1, 1.0, 1.0), (bx.0 + bx.2, bx.1, -1.0, 1.0), (bx.0, bx.1 + bx.3, 1.0, -1.0), (bx.0 + bx.2, bx.1 + bx.3, -1.0, -1.0)] {
                        x.move_to(px + sx * l, py);
                        x.line_to(px, py);
                        x.line_to(px, py + sy * l);
                    }
                    x.stroke();
                }
                _ => {}
            }
            marker(&mut x, t, bx, p, k);
            // The readout, on a chip above the box (below it at the top of the frame).
            let lines = readout(t, bx, p, wf, hf);
            if !lines.is_empty() {
                let lh = fs + 3.0;
                let tall = lh * lines.len() as f64 + 2.0;
                let ly = if bx.1 - tall - 2.0 < 0.0 { bx.1 + bx.3 + 2.0 } else { bx.1 - tall - 2.0 };
                let tw = lines.iter().map(|l| x.measure_text(l)).fold(0.0, f64::max);
                // Kept inside the frame.
                let lx = bx.0.clamp(0.0, (wf - tw - 8.0).max(0.0));
                let ly = ly.clamp(0.0, (hf - tall).max(0.0));
                if p.bool("tag") {
                    x.fill_rect(lx, ly, tw + 8.0, tall);
                    x.set_fill(if lc == "#000000" { "#ffffff" } else { "#000000" });
                }
                for (i, l) in lines.iter().enumerate() {
                    x.fill_text(l, lx + 4.0, ly + 2.0 + i as f64 * lh);
                }
                x.set_fill(&lc);
            }
        }
    }
    cv.to_frame()
}

/// The Tracking overlay's old blob mode, as a Blob tracker with the same detection, tracking and colour: boxes,
/// a plus at each centre, a chain through them left to right, ID chips, and Invert inside the boxes when it was on.
pub fn upgrade(kind: &str, v: &model::Obj) -> Option<(String, model::Obj)> {
    if kind != "tracker" || v.get("mode").and_then(|m| m.as_str()) != Some("blobs") {
        return None;
    }
    let mut o = model::Obj::new();
    for k in ["from", "target", "tol", "groups", "sat", "minSize", "thr", "count", "trail", "gate", "smooth", "width"] {
        if let Some(x) = v.get(k) {
            o.insert(k.into(), x.clone());
        }
    }
    let colour = v.get("color").and_then(|c| c.as_str()).unwrap_or("green");
    if colour == "blob colour" {
        o.insert("byBlob".into(), serde_json::json!(true));
    } else {
        o.insert("color".into(), serde_json::json!(color_hex(colour)));
    }
    let labels = v.get("labels").and_then(|x| x.as_bool()).unwrap_or(true);
    o.insert("label".into(), serde_json::json!(if labels { "id" } else { "none" }));
    if v.get("invert").and_then(|x| x.as_bool()).unwrap_or(true) {
        o.insert("fill".into(), serde_json::json!("invert"));
    }
    Some(("blobs".into(), o))
}

pub fn defs() -> Vec<EffectDef> {
    vec![EffectDef::new(
        "blobs",
        "Blob tracker",
        vec![
            enum_p("from", "Detect", &["bright", "dark", "colour", "every colour", "skin", "motion", "cut-out"], "bright"),
            color("target", "Key colour", "#ff2a2a"),
            num("tol", "Hue range °", 2.0, 90.0, 22.0, 1.0),
            num("groups", "Colour groups", 2.0, 12.0, 6.0, 1.0),
            num("sat", "Min saturation", 0.0, 1.0, 0.3, 0.01),
            num("thr", "Threshold", 0.0, 255.0, 175.0, 1.0),
            num("minSize", "Min blob size", 1.0, 200.0, 6.0, 1.0),
            num("count", "Max blobs", 1.0, 60.0, 12.0, 1.0),
            num("trail", "Trail frames", 0.0, 16.0, 0.0, 1.0),
            num("gate", "Max jump", 4.0, 400.0, 80.0, 1.0),
            num("smooth", "Smoothing", 0.0, 4.0, 1.0, 1.0),
            enum_p("shape", "Box", &["rectangle", "square", "ellipse", "circle", "corners", "none"], "rectangle"),
            num("pad", "Box padding", -20.0, 80.0, 0.0, 0.5),
            enum_p("fill", "Box fill", &["none", "hatch", "invert", "random patch", "x-ray", "duotone", "glitch", "solid"], "none"),
            num("fillAmt", "Fill strength", 0.0, 1.0, 1.0, 0.01),
            enum_p("marker", "Marker", &["none", "dot", "plus", "cross", "polygon"], "plus"),
            num("markerSize", "Marker size", 2.0, 80.0, 8.0, 0.5),
            num("markerRot", "Marker turn°", 0.0, 360.0, 0.0, 1.0),
            boolean("stretch", "Stretch to box", false),
            num("sides", "Polygon sides", 3.0, 12.0, 6.0, 1.0),
            boolean("markerFill", "Filled polygon", false),
            enum_p("links", "Connect", &["none", "chain", "nearest", "star", "full", "tree"], "chain"),
            enum_p("route", "Route", &["straight", "spline", "smooth bend", "step bend", "traces"], "straight"),
            num("bend", "Bend amount", 0.0, 1.0, 0.5, 0.01),
            num("balance", "Bend balance", 0.0, 1.0, 0.25, 0.01),
            num("corner", "Corner position", 0.0, 1.0, 0.5, 0.01),
            num("maxLink", "Max link length", 0.0, 2000.0, 0.0, 1.0),
            enum_p("grid", "Grid", &["off", "edge", "cartesian"], "off"),
            enum_p("units", "Units", &["pixels", "percent"], "pixels"),
            num("gridStep", "Grid step", 10.0, 400.0, 64.0, 1.0),
            enum_p("label", "Readout", &["none", "id", "coordinates", "dimensions", "area", "hex", "percent", "matrix"], "id"),
            text("font", "Font", "IBM Plex Mono"),
            num("fontSize", "Text size", 6.0, 60.0, 12.0, 0.5),
            boolean("tag", "Readout chip", true),
            color("color", "Colour", "#39ff6a"),
            boolean("byBlob", "Colour by blob", false),
            num("width", "Line width", 0.5, 8.0, 1.5, 0.1),
            num("opacity", "Opacity", 0.0, 1.0, 1.0, 0.01),
        ],
        run,
    )
    .temporal(17)]
}

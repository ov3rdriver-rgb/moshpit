//! Blob tracker (native only): regions found by brightness, colour, skin, a cut-out or motion, or by the vision
//! models (faces, people, 80 kinds of object, bodies with their skeletons) or where the picture stands out
//! (saliency), followed from frame to frame, and drawn as interface graphics. Each blob gets a box (rectangle,
//! square, ellipse, circle or corner brackets, corners rounded or not) with an optional treatment inside it
//! (hatching, invert, a patch from elsewhere, X-ray, duotone, glitch, solid), a marker (dot, plus, cross, polygon),
//! connections to the others (chain, nearest, star, full, minimum spanning tree) routed straight, as a spline, a
//! smooth or stepped bend, or as circuit traces, a readout (ID, name, confidence, coordinates, size, area, colour,
//! share of the frame, a matrix) and, behind it all, a grid on the frame's edges or through its centre. Colours
//! come from one colour, the blob's own, or a palette; it draws on the picture, on black or on nothing, or turns
//! the boxes into the cut-out (matte) for the effects after it.
//!
//! It replaces the Tracking overlay's blob mode in the app (that mode stays in the engine only for parity with the
//! TypeScript engine). Sizes are authored at 1024 px on the long side.

use crate::canvas::{Baseline, Canvas};
use crate::effect::{Ctx, EffectDef};
use crate::effects::drawn::{Blob, detect_faces, find_blobs};
use crate::frame::Frame;
use crate::params::*;
use crate::util::*;
use crate::vision::{OBJECT_CLASSES, POSE_EDGES};
use std::f64::consts::PI;

/// A blob as found in one frame: its region, what it is (a name, how sure the finder is, a class for the
/// palette) and, for a body, its pose points (x, y, visibility).
#[derive(Clone)]
struct Found {
    b: Blob,
    label: String,
    score: f64,
    class: Option<usize>,
    pose: Option<Vec<[f64; 3]>>,
}

/// One tracked blob: where it is now, its ID, its path back through earlier frames (newest first).
struct Tracked {
    b: Blob,
    id: usize,
    path: Vec<(f64, f64)>,
    label: String,
    score: f64,
    class: Option<usize>,
    pose: Option<Vec<[f64; 3]>>,
}

const MODEL_SOURCES: [&str; 4] = ["faces", "people", "objects", "pose"];

/// A blob for a box (x, y, w, h): its centre and the mean colour inside it.
fn blob_of_box(img: &Frame, bx: [f64; 4]) -> Blob {
    let (w, h) = (img.width, img.height);
    let (mut r, mut g, mut b, mut n) = (0.0, 0.0, 0.0, 0.0);
    for j in 0..12 {
        for i in 0..12 {
            let x = ((bx[0] + (i as f64 + 0.5) / 12.0 * bx[2]) as usize).min(w - 1);
            let y = ((bx[1] + (j as f64 + 0.5) / 12.0 * bx[3]) as usize).min(h - 1);
            let q = (y * w + x) * 4;
            (r, g, b, n) = (r + img.data[q] as f64, g + img.data[q + 1] as f64, b + img.data[q + 2] as f64, n + 1.0);
        }
    }
    let (r, g, b) = (r / n, g / n, b / n);
    let [hh, sa, _] = hsv(r, g, b);
    Blob {
        x: bx[0],
        y: bx[1],
        w: bx[2],
        h: bx[3],
        cx: bx[0] + bx[2] / 2.0,
        cy: bx[1] + bx[3] / 2.0,
        hex: rgb2hex(r, g, b),
        line: if sa < 0.12 { "#ffffff".into() } else { format!("hsl({},100%,58%)", js_round(hh)) },
    }
}

/// Box-blurs a grid of `ch` channels (radius r, twice).
fn grid_blur(v: &mut [f32], ch: usize, gw: usize, gh: usize, r: usize) {
    if r == 0 {
        return;
    }
    let mut tmp = vec![0f32; v.len()];
    for _ in 0..2 {
        for y in 0..gh {
            for x in 0..gw {
                let (a, b) = (x.saturating_sub(r), (x + r).min(gw - 1));
                for c in 0..ch {
                    let s: f32 = (a..=b).map(|xx| v[(y * gw + xx) * ch + c]).sum();
                    tmp[(y * gw + x) * ch + c] = s / (b - a + 1) as f32;
                }
            }
        }
        for y in 0..gh {
            let (a, b) = (y.saturating_sub(r), (y + r).min(gh - 1));
            for x in 0..gw {
                for c in 0..ch {
                    let s: f32 = (a..=b).map(|yy| tmp[(yy * gw + x) * ch + c]).sum();
                    v[(y * gw + x) * ch + c] = s / (b - a + 1) as f32;
                }
            }
        }
    }
}

/// Where the picture stands out, 0–255 on a grid of cells `s` pixels wide (about 160 on the long side): how far
/// each place's colour is from the picture's average and from its surroundings, in an opponent colour space.
fn saliency(img: &Frame) -> (Vec<f32>, usize, usize, usize) {
    let (w, h) = (img.width, img.height);
    let s = w.max(h).div_ceil(160).max(1);
    let (gw, gh) = ((w / s).max(1), (h / s).max(1));
    let mut lab = vec![0f32; gw * gh * 3];
    for gy in 0..gh {
        for gx in 0..gw {
            let (mut r, mut g, mut b) = (0.0f32, 0.0f32, 0.0f32);
            for y in gy * s..(gy * s + s).min(h) {
                for x in gx * s..(gx * s + s).min(w) {
                    let q = (y * w + x) * 4;
                    (r, g, b) = (r + img.data[q] as f32, g + img.data[q + 1] as f32, b + img.data[q + 2] as f32);
                }
            }
            let n = (s * s) as f32;
            let (r, g, b) = (r / n, g / n, b / n);
            lab[(gy * gw + gx) * 3..][..3].copy_from_slice(&[0.299 * r + 0.587 * g + 0.114 * b, r - g, 0.5 * (r + g) - b]);
        }
    }
    let mut mean = [0f32; 3];
    for c in lab.chunks_exact(3) {
        for k in 0..3 {
            mean[k] += c[k] / (gw * gh) as f32;
        }
    }
    let mut near = lab.clone();
    grid_blur(&mut near, 3, gw, gh, 1);
    let mut far = lab;
    grid_blur(&mut far, 3, gw, gh, (gw.max(gh) / 10).max(2));
    let d = |a: &[f32], b: &[f32]| ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt();
    let mut sal: Vec<f32> = (0..gw * gh).map(|i| 0.5 * d(&near[i * 3..i * 3 + 3], &mean) + 0.5 * d(&near[i * 3..i * 3 + 3], &far[i * 3..i * 3 + 3])).collect();
    grid_blur(&mut sal, 1, gw, gh, 1);
    let top = sal.iter().cloned().fold(1e-3, f32::max);
    for v in &mut sal {
        *v = *v / top * 255.0;
    }
    (sal, gw, gh, s)
}

/// People in a segmentation mask (anything not background): its parts grouped on a coarse grid with small gaps
/// closed (the segmenter often loses a neck or an arm), each group's box tight around its pixels, the biggest first,
/// groups under 1% of the frame left out.
fn people_boxes(seg: &[u8], w: usize, h: usize) -> Vec<[f64; 4]> {
    let s = w.max(h).div_ceil(48).max(1);
    let (gw, gh) = (w.div_ceil(s), h.div_ceil(s));
    let mut cnt = vec![0usize; gw * gh];
    for (i, &c) in seg.iter().enumerate() {
        if c != 0 {
            cnt[(i / w / s) * gw + (i % w) / s] += 1;
        }
    }
    let on: Vec<bool> = cnt.iter().map(|&n| n * 8 >= s * s).collect();
    // Closed by a cell: a cell joins when a neighbour is on.
    let grown: Vec<bool> = (0..gw * gh)
        .map(|i| {
            let (x, y) = ((i % gw) as i64, (i / gw) as i64);
            (-1..=1).any(|dy| (-1..=1).any(|dx| {
                let (xx, yy) = (x + dx, y + dy);
                xx >= 0 && yy >= 0 && xx < gw as i64 && yy < gh as i64 && on[yy as usize * gw + xx as usize]
            }))
        })
        .collect();
    let mut group = vec![usize::MAX; gw * gh];
    let mut boxes: Vec<([usize; 4], usize)> = vec![];
    for start in 0..gw * gh {
        if !grown[start] || group[start] != usize::MAX {
            continue;
        }
        let id = boxes.len();
        let (mut stack, mut cells) = (vec![start], vec![]);
        group[start] = id;
        while let Some(c) = stack.pop() {
            cells.push(c);
            let (x, y) = (c % gw, c / gw);
            for (dx, dy) in [(-1i64, 0i64), (1, 0), (0, -1), (0, 1)] {
                let (xx, yy) = (x as i64 + dx, y as i64 + dy);
                if xx >= 0 && yy >= 0 && xx < gw as i64 && yy < gh as i64 {
                    let j = yy as usize * gw + xx as usize;
                    if grown[j] && group[j] == usize::MAX {
                        group[j] = id;
                        stack.push(j);
                    }
                }
            }
        }
        let _ = cells;
        boxes.push(([w, h, 0, 0], 0));
    }
    // Each group's box, tight around its person pixels.
    for (i, &c) in seg.iter().enumerate() {
        if c == 0 {
            continue;
        }
        let (x, y) = (i % w, i / w);
        let g = group[(y / s) * gw + x / s];
        if g == usize::MAX {
            continue;
        }
        let (b, n) = &mut boxes[g];
        *b = [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)];
        *n += 1;
    }
    let mut out: Vec<([usize; 4], usize)> = boxes.into_iter().filter(|(_, n)| *n * 100 >= w * h).collect();
    out.sort_by(|a, b| b.1.cmp(&a.1));
    out.into_iter().map(|(b, _)| [b[0] as f64, b[1] as f64, (b[2] - b[0] + 1) as f64, (b[3] - b[1] + 1) as f64]).collect()
}

/// The picture with its alpha replaced by `keep(x, y)`, for finding blobs in a mask (as a cut-out).
fn masked(img: &Frame, keep: impl Fn(usize, usize) -> bool) -> Frame {
    let mut m = img.clone();
    let w = img.width;
    for (i, px) in m.data.chunks_exact_mut(4).enumerate() {
        px[3] = if keep(i % w, i / w) { 255 } else { 0 };
    }
    m
}

/// The blobs in one frame (`n` frames back), and for the frame itself a word on how they were found when it isn't
/// the way asked for (no models).
fn blobs_at(c: &Ctx, img: &Frame, p: &Params, n: usize) -> (Vec<Found>, Option<&'static str>) {
    let (w, h) = (img.width, img.height);
    let from = p.str("from");
    let count = p.num("count").max(0.0) as usize;
    let plain = |b: Blob, label: &str| Found { b, label: label.into(), score: 1.0, class: None, pose: None };
    let v = if MODEL_SOURCES.contains(&from) { crate::vision::get() } else { None };
    match from {
        "faces" => {
            let boxes = v.as_ref().and_then(|v| v.face_boxes(img)).and_then(Result::ok);
            let how = boxes.is_none().then_some("skin-tone finder (no face model)");
            let boxes = boxes.unwrap_or_else(|| detect_faces(img).into_iter().map(|b| [b.x, b.y, b.w, b.h]).collect());
            (boxes.into_iter().take(count).map(|b| plain(blob_of_box(img, b), "face")).collect(), how)
        }
        "people" => match v.as_ref().map(|v| v.segment(img)) {
            Some(Ok(seg)) => (people_boxes(&seg, w, h).into_iter().take(count).map(|b| plain(blob_of_box(img, b), "person")).collect(), None),
            _ => (vec![], Some("no segmenter (pnpm models)")),
        },
        "objects" => match v.as_ref().and_then(|v| v.objects(img)) {
            Some(Ok(list)) => {
                let min = p.num("minScore");
                let only: Vec<String> = p.str("classes").split(',').map(|s| s.trim().to_lowercase()).filter(|s| !s.is_empty()).collect();
                let out = list
                    .into_iter()
                    .filter(|o| o.score >= min && (only.is_empty() || only.iter().any(|s| s == OBJECT_CLASSES[o.class])))
                    .take(count)
                    .map(|o| Found { b: blob_of_box(img, o.bbox), label: OBJECT_CLASSES[o.class].into(), score: o.score, class: Some(o.class), pose: None })
                    .collect();
                (out, None)
            }
            _ => (vec![], Some("no object model (pnpm models)")),
        },
        "pose" => match v.as_ref().and_then(|v| v.poses(img)) {
            Some(Ok(list)) => {
                let min = p.num("minScore");
                let out = list
                    .into_iter()
                    .filter(|o| o.score >= min)
                    .take(count)
                    .map(|o| Found { b: blob_of_box(img, o.bbox), label: "person".into(), score: o.score, class: None, pose: Some(o.points) })
                    .collect();
                (out, None)
            }
            _ => (vec![], Some("no pose model (pnpm models)")),
        },
        "saliency" => {
            let (sal, gw, gh, s) = saliency(img);
            let thr = p.num("thr") as f32;
            let m = masked(img, |x, y| sal[(y / s).min(gh - 1) * gw + (x / s).min(gw - 1)] > thr);
            // How sure: how much the blob's box stands out on average.
            let sure = |b: &Blob| {
                let (x0, y0, x1, y1) = ((b.x as usize / s).min(gw - 1), (b.y as usize / s).min(gh - 1), (((b.x + b.w) as usize).div_ceil(s)).clamp(1, gw), (((b.y + b.h) as usize).div_ceil(s)).clamp(1, gh));
                let cells: Vec<f32> = (y0..y1.max(y0 + 1)).flat_map(|y| (x0..x1.max(x0 + 1)).map(move |x| (x, y))).map(|(x, y)| sal[y.min(gh - 1) * gw + x.min(gw - 1)]).collect();
                cells.iter().sum::<f32>() as f64 / cells.len().max(1) as f64 / 255.0
            };
            (find_blobs(&m, w, h, p, &|_, _| true, None).into_iter().map(|b| Found { score: sure(&b), ..plain(b, "salient") }).collect(), None)
        }
        "motion" => match c.history(n + 1) {
            Some(before) => (find_blobs(img, w, h, p, &|_, _| true, Some(&before)).into_iter().map(|b| plain(b, "motion")).collect(), None),
            None => (vec![], None),
        },
        _ => (find_blobs(img, w, h, p, &|_, _| true, None).into_iter().map(|b| plain(b, "blob")).collect(), None),
    }
}

/// The blobs now, linked back through `trail` earlier frames (nearest within `gate`), numbered so that a blob
/// keeps its ID while it lives, and eased towards where it has been (`smooth`).
fn track(img: &Frame, p: &Params, c: &Ctx) -> (Vec<Tracked>, Option<&'static str>) {
    let (now, how) = blobs_at(c, img, p, 0);
    let trail = js_round(p.num("trail")).max(0.0) as usize;
    let gate = (p.num("gate") * c.k).max(1.0);
    let mut past: Vec<Vec<Found>> = vec![];
    if trail > 0 && c.history.is_some() {
        for n in 1..=trail {
            match c.history(n) {
                Some(f) => past.push(blobs_at(c, &f, p, n).0),
                None => break,
            }
        }
    }
    let now: Vec<Found> = now;
    let past_b: Vec<Vec<Blob>> = past.iter().map(|fr| fr.iter().map(|f| f.b.clone()).collect()).collect();
    let now_b: Vec<Blob> = now.iter().map(|f| f.b.clone()).collect();
    let (now_f, now, past) = (now, now_b, past_b);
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
    let list = (0..now.len())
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
            let f = &now_f[bi];
            // A body's points move with its box when it's smoothed.
            let pose = f.pose.as_ref().map(|q| q.iter().map(|v| [v[0] + b.cx - f.b.cx, v[1] + b.cy - f.b.cy, v[2]]).collect());
            Tracked { b, id: order.iter().position(|&o| o == bi).unwrap() + 1, path: pts, label: f.label.clone(), score: f.score, class: f.class, pose }
        })
        .collect();
    (list, how)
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

fn inside(shape: &str, bx: (f64, f64, f64, f64), radius: f64, px: f64, py: f64) -> bool {
    let (x, y, w, h) = bx;
    if matches!(shape, "ellipse" | "circle") {
        let (u, v) = ((px - x - w / 2.0) / (w / 2.0), (py - y - h / 2.0) / (h / 2.0));
        u * u + v * v <= 1.0
    } else {
        if !(px >= x && px < x + w && py >= y && py < y + h) {
            return false;
        }
        // Rounded corners: outside the quarter circle in a corner square is out.
        let r = radius.min(w / 2.0).min(h / 2.0);
        if r <= 0.0 {
            return true;
        }
        let (qx, qy) = ((px - x).min(x + w - px), (py - y).min(y + h - py));
        qx >= r || qy >= r || hypot(r - qx, r - qy) <= r
    }
}

/// The box's outline as the current path: an ellipse, or a rectangle with corners rounded by `radius`.
fn box_path(x: &mut crate::canvas::Ctx, shape: &str, bx: (f64, f64, f64, f64), radius: f64) {
    let (l, t, w, h) = bx;
    x.begin_path();
    if matches!(shape, "ellipse" | "circle") {
        x.ellipse(l + w / 2.0, t + h / 2.0, w / 2.0, h / 2.0);
        return;
    }
    let r = radius.min(w / 2.0).min(h / 2.0).max(0.0);
    let q = r * 0.5523;
    let (rt, bt) = (l + w, t + h);
    x.move_to(l + r, t);
    x.line_to(rt - r, t);
    x.bezier_to(rt - r + q, t, rt, t + r - q, rt, t + r);
    x.line_to(rt, bt - r);
    x.bezier_to(rt, bt - r + q, rt - r + q, bt, rt - r, bt);
    x.line_to(l + r, bt);
    x.bezier_to(l + r - q, bt, l, bt - r + q, l, bt - r);
    x.line_to(l, t + r);
    x.bezier_to(l, t + r - q, l + r - q, t, l + r, t);
    x.close_path();
}

/// Turbo (Google's rainbow colour map, the polynomial fit) at t (0–1), as RGB 0–255.
fn turbo(t: f64) -> [f64; 3] {
    let t = clamp(t, 0.0, 1.0);
    let r = 0.13572138 + t * (4.6153926 + t * (-42.66032258 + t * (132.13108234 + t * (-152.94239396 + t * 59.28637943))));
    let g = 0.09140261 + t * (2.19418839 + t * (4.84296658 + t * (-14.18503333 + t * (4.27729857 + t * 2.82956604))));
    let b = 0.1066733 + t * (12.64194608 + t * (-60.58204836 + t * (110.36276771 + t * (-89.90310912 + t * 27.34824973))));
    [clamp(r, 0.0, 1.0) * 255.0, clamp(g, 0.0, 1.0) * 255.0, clamp(b, 0.0, 1.0) * 255.0]
}

/// The named palettes (the first colour goes to the first blob or class, and so on round).
const PALETTES: [(&str, &[&str]); 8] = [
    ("poppy", &["#ff3b30", "#ffcc00", "#34c759", "#0a84ff", "#ff2d95", "#5ac8fa", "#ff9500"]),
    ("military", &["#4b5320", "#8a9a5b", "#c3b091", "#6b8e23", "#d2b48c", "#556b2f"]),
    ("pastel", &["#ffb3ba", "#ffdfba", "#ffffba", "#baffc9", "#bae1ff", "#e0bbff"]),
    ("red alert", &["#ff0000", "#ff5a4f", "#c40000", "#ff9a8f", "#e60026"]),
    ("neon", &["#39ff14", "#ff073a", "#00f0ff", "#fe53bb", "#f5d300", "#9d00ff"]),
    ("sunset", &["#ff5e62", "#ff9966", "#ffc371", "#d7266f", "#9b3a8a", "#f76b1c"]),
    ("retro", &["#f4a261", "#e76f51", "#2a9d8f", "#e9c46a", "#3d7ea6", "#d62828"]),
    ("night vision", &["#39ff14", "#2ecc40", "#7fff00", "#b6ff9e", "#00ff7f"]),
];

/// A blob's line colour: the one colour, the blob's own, or from the palette by its class (objects) or ID.
/// Random colours stay with the blob from frame to frame (they don't follow the frame's seed).
fn colour_of(t: &Tracked, p: &Params) -> String {
    let key = t.class.unwrap_or(t.id.saturating_sub(1));
    match p.str("palette") {
        "blob colour" => t.b.line.clone(),
        "random" => format!("hsl({},95%,60%)", js_round(hash(0xc01, key as u64) * 360.0)),
        "turbo" => {
            let [r, g, b] = turbo(0.05 + 0.9 * (key as f64 * 0.618034).fract());
            rgb2hex(r, g, b)
        }
        name => match PALETTES.iter().find(|(n, _)| *n == name) {
            Some((_, list)) => list[key % list.len()].to_string(),
            None => p.str("color").to_string(),
        },
    }
}

fn hash(a: u64, b: u64) -> f64 {
    let mut x = a.wrapping_mul(0x9e3779b97f4a7c15) ^ b.wrapping_mul(0xbf58476d1ce4e5b9);
    x ^= x >> 31;
    x = x.wrapping_mul(0x94d049bb133111eb);
    x ^= x >> 29;
    (x >> 11) as f64 / (1u64 << 53) as f64
}

/// The pixel treatments inside each box, from the picture src onto img (hatching and solid are drawn with the
/// lines). On black or on nothing, the treated picture shows inside the boxes.
fn fill_boxes(img: &mut Frame, src: &Frame, list: &[Tracked], p: &Params, k: f64, seed: u64) {
    let mode = p.str("fill");
    if !matches!(mode, "invert" | "random patch" | "x-ray" | "duotone" | "glitch") {
        return;
    }
    let (w, h) = (img.width, img.height);
    let amt = p.num("fillAmt");
    let radius = p.num("radius") * k;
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
                if !inside(shape, bx, radius, x as f64 + 0.5, y as f64 + 0.5) {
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
                let a = img.data[i + 3] as f64;
                img.data[i + 3] = crate::frame::u8c(a + (s[3] as f64 - a).max(0.0) * amt);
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

/// A marker at (cx, cy), scale times its size (a body's joints are drawn at half size).
fn marker(x: &mut crate::canvas::Ctx, (cx, cy): (f64, f64), bx: (f64, f64, f64, f64), p: &Params, k: f64, scale: f64) {
    let kind = p.str("marker");
    let r = (p.num("markerSize") * k * scale).max(1.0);
    let rot = p.num("markerRot").to_radians();
    let stretch = p.bool("stretch") && scale == 1.0;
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
        "name" => vec![t.label.to_uppercase()],
        "confidence" => vec![format!("{:.0}%", t.score * 100.0)],
        "name + confidence" => vec![format!("{} {:.0}%", t.label.to_uppercase(), t.score * 100.0)],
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

fn run(img: Frame, p: &Params, c: &mut Ctx) -> Frame {
    let (w, h) = (img.width, img.height);
    let (wf, hf) = (w as f64, h as f64);
    let k = c.k;
    let seed = (c.rng() * 4294967296.0) as u64;
    let (list, how) = track(&img, p, c);
    let noun = match p.str("from") {
        "faces" => "face",
        "people" | "pose" => "person",
        "objects" => "object",
        _ => "blob",
    };
    let many = if list.len() == 1 { noun.to_string() } else if noun == "person" { "people".into() } else { format!("{noun}s") };
    c.note(format!("{} {many}{}", list.len(), how.map(|h| format!(" · {h}")).unwrap_or_default()));
    let shape = p.str("shape").to_string();
    let pad = p.num("pad") * k;
    let radius = p.num("radius") * k;
    // Matte: the boxes become the picture's alpha (inside them it keeps its own), nothing drawn.
    if p.is("output", "matte") {
        let mut out = img;
        let boxes: Vec<_> = list.iter().map(|t| boxed(&t.b, &shape, pad)).collect();
        for (i, px) in out.data.chunks_exact_mut(4).enumerate() {
            let (x, y) = ((i % w) as f64 + 0.5, (i / w) as f64 + 0.5);
            if !boxes.iter().any(|&bx| inside(if shape == "corners" || shape == "none" { "rectangle" } else { &shape }, bx, radius, x, y)) {
                px[3] = 0;
            }
        }
        return out;
    }
    let mut base = match p.str("output") {
        "black" => Frame::from_data(w, h, [0u8, 0, 0, 255].repeat(w * h)),
        "transparent" => Frame::new(w, h),
        _ => img.clone(),
    };
    // The saliency heatmap, under the graphics.
    let heat = p.num("heat");
    if p.is("from", "saliency") && heat > 0.0 {
        let (sal, gw, gh, s) = saliency(&img);
        for (i, px) in base.data.chunks_exact_mut(4).enumerate() {
            let v = sal[((i / w) / s).min(gh - 1) * gw + ((i % w) / s).min(gw - 1)] as f64 / 255.0;
            let col = turbo(v);
            for ch in 0..3 {
                px[ch] = crate::frame::u8c(px[ch] as f64 + (col[ch] - px[ch] as f64) * heat);
            }
            px[3] = crate::frame::u8c(px[3] as f64 + (255.0 - px[3] as f64) * heat);
        }
    }
    fill_boxes(&mut base, &img, &list, p, k, seed);
    let col = p.str("color").to_string();
    let lw = (p.num("width") * k).max(0.5);
    let fs = js_round(p.num("fontSize") * k).max(6.0);
    let op = p.num("opacity");
    let fill_col = p.bool("fillOwn").then(|| p.str("fillColor").to_string());
    let mut cv = Canvas::from_frame(&base);
    {
        let mut x = cv.ctx();
        x.set_line_width(lw);
        x.set_stroke(&col);
        x.set_fill(&col);
        x.set_alpha(op);
        x.set_font(&format!("500 {}px \"{}\", ui-monospace, monospace", model::jsnum::to_js_string(fs), p.str("font")));
        x.set_baseline(Baseline::Top);
        grid(&mut x, &list, p, k, wf, hf, fs);
        let colour = |t: &Tracked| colour_of(t, p);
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
        let joint_pad = (3.0 * k).max(1.5);
        for (a, b) in edges(&pts, p.str("links"), p.num("maxLink") * k) {
            x.set_stroke(&colour(&list[a]));
            route(&mut x, pts[a], pts[b], p.str("route"), p.num("bend"), p.num("balance"), p.num("corner"), joint_pad);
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
                    let fc = fill_col.clone().unwrap_or_else(|| lc.clone());
                    x.save();
                    box_path(&mut x, if shape == "corners" || shape == "none" { "rectangle" } else { &shape }, bx, radius);
                    x.clip();
                    x.set_alpha(op * p.num("fillAmt") * if p.is("fill", "solid") { 0.5 } else { 0.9 });
                    x.set_fill(&fc);
                    x.set_stroke(&fc);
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
                "rectangle" | "square" if radius <= 0.0 => x.stroke_rect(bx.0 + 0.5, bx.1 + 0.5, bx.2, bx.3),
                "rectangle" | "square" | "ellipse" | "circle" => {
                    box_path(&mut x, &shape, bx, radius);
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
            // A body: its skeleton, routed as the connections are, and a marker at each joint it can see.
            if let Some(pose) = t.pose.as_ref().filter(|_| p.bool("skeleton")) {
                let seen = |i: usize| pose[i][2] >= 0.5;
                for [a, b] in POSE_EDGES {
                    if seen(a) && seen(b) {
                        route(&mut x, (pose[a][0], pose[a][1]), (pose[b][0], pose[b][1]), p.str("route"), p.num("bend"), p.num("balance"), p.num("corner"), joint_pad);
                    }
                }
                for q in pose.iter().filter(|q| q[2] >= 0.5) {
                    marker(&mut x, (q[0], q[1]), bx, p, k, 0.5);
                }
            } else {
                marker(&mut x, (t.b.cx, t.b.cy), bx, p, k, 1.0);
            }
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
/// An earlier Blob tracker's Colour by blob switch becomes the palette.
pub fn upgrade(kind: &str, v: &model::Obj) -> Option<(String, model::Obj)> {
    if kind == "blobs" {
        let by = v.get("byBlob")?.as_bool().unwrap_or(false);
        let mut o = v.clone();
        o.remove("byBlob");
        if by {
            o.insert("palette".into(), serde_json::json!("blob colour"));
        }
        return Some(("blobs".into(), o));
    }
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
        o.insert("palette".into(), serde_json::json!("blob colour"));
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
            enum_p("from", "Detect", &["bright", "dark", "colour", "every colour", "skin", "motion", "cut-out", "faces", "people", "objects", "pose", "saliency"], "bright"),
            num("minScore", "Min confidence", 0.0, 1.0, 0.3, 0.01),
            text("classes", "Only these objects", ""),
            boolean("skeleton", "Skeleton", true),
            num("heat", "Heatmap", 0.0, 1.0, 0.0, 0.01),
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
            num("radius", "Corner radius", 0.0, 100.0, 0.0, 0.5),
            enum_p("fill", "Box fill", &["none", "hatch", "invert", "random patch", "x-ray", "duotone", "glitch", "solid"], "none"),
            num("fillAmt", "Fill strength", 0.0, 1.0, 1.0, 0.01),
            boolean("fillOwn", "Own fill colour", false),
            color("fillColor", "Fill colour", "#39ff6a"),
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
            enum_p("label", "Readout", &["none", "id", "name", "confidence", "name + confidence", "coordinates", "dimensions", "area", "hex", "percent", "matrix"], "id"),
            text("font", "Font", "IBM Plex Mono"),
            num("fontSize", "Text size", 6.0, 60.0, 12.0, 0.5),
            boolean("tag", "Readout chip", true),
            color("color", "Colour", "#39ff6a"),
            enum_p("palette", "Palette", &["one colour", "blob colour", "random", "poppy", "military", "pastel", "turbo", "red alert", "neon", "sunset", "retro", "night vision"], "one colour"),
            num("width", "Line width", 0.5, 8.0, 1.5, 0.1),
            num("opacity", "Opacity", 0.0, 1.0, 1.0, 0.01),
            enum_p("output", "Draw on", &["image", "black", "transparent", "matte"], "image"),
        ],
        run,
    )
    .temporal(17)]
}

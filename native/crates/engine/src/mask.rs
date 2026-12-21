//! Masks (native only): where an effect applies. Every effect instance can carry one, as settings beside its own
//! in `params` (keys starting `mask`, in `schema()`, plus the pen path's points in `maskPath`), so automation,
//! LFOs, the stage cache and old files need nothing new. The effect renders the whole frame as ever; the chain
//! then mixes its output with its input through the mask: `out = mix(input, effect(input), mask)`.
//!
//! A mask is a plane of 0–1 at frame size, from a shape (rectangle, ellipse, pen path) or from the effect's input
//! (brightness, a colour range, alpha), then grown or shrunk, feathered and inverted. Shapes are placed in 0–1
//! frame coordinates; feather and grow are authored at 1024 px and scaled by `k`.

use crate::effect::{EffectDef, Source};
use crate::frame::{Frame, u8c};
use crate::params::{ParamDef, Params, Schema, boolean, color, enum_p, num, resolve, source, text};
use model::Obj;
use rayon::prelude::*;
use serde_json::Value;
use std::sync::OnceLock;

pub const SHAPES: [&str; 3] = ["rectangle", "ellipse", "path"];

/// The mask's settings, as an effect's param schema (the rack draws them the same way).
pub fn schema() -> &'static Schema {
    static S: OnceLock<Schema> = OnceLock::new();
    S.get_or_init(|| {
        vec![
            boolean("maskOn", "On", false),
            enum_p("maskFrom", "From", &["rectangle", "ellipse", "path", "brightness", "colour", "alpha", "person", "face", "hair", "clothes", "objects", "source"], "rectangle"),
            num("maskX", "X", 0.0, 1.0, 0.5, 0.001),
            num("maskY", "Y", 0.0, 1.0, 0.5, 0.001),
            num("maskW", "Width", 0.0, 2.0, 0.5, 0.001),
            num("maskH", "Height", 0.0, 2.0, 0.5, 0.001),
            num("maskRot", "Rotate", -180.0, 180.0, 0.0, 1.0),
            num("maskRound", "Corners", 0.0, 1.0, 0.0, 0.01),
            boolean("maskSmooth", "Curved", false),
            num("maskLow", "Darkest", 0.0, 1.0, 0.5, 0.01),
            num("maskHigh", "Brightest", 0.0, 1.0, 1.0, 0.01),
            color("maskColor", "Colour", "#39ff6a"),
            num("maskRange", "Range", 0.0, 1.0, 0.25, 0.01),
            num("maskSoft", "Softness", 0.0, 1.0, 0.1, 0.01),
            text("maskClass", "Only", ""),
            source("maskSource", "Source", 0.0, false),
            enum_p("maskUse", "Use its", &["brightness", "alpha"], "brightness"),
            num("maskGrow", "Grow", -100.0, 100.0, 0.0, 1.0),
            num("maskFeather", "Feather", 0.0, 200.0, 0.0, 1.0),
            boolean("maskInvert", "Invert", false),
            num("maskAmount", "Amount", 0.0, 1.0, 1.0, 0.01),
            boolean("maskShow", "Show mask", false),
        ]
    })
}

/// Is this one of a mask's settings (a key an effect's own schema doesn't know, kept all the same)?
pub fn is_key(key: &str) -> bool {
    key == "maskPath" || point_key(key).is_some() || schema().iter().any(|d| d.key == key)
}

/// The Mask effect ("mask"): it changes nothing itself; its mask, on from the start, cuts the picture's alpha
/// instead (what is outside the mask goes transparent). On a clip's chain it masks the clip, on a track's insert
/// the track, on the final chain the comp.
pub const CUT: &str = "mask";

pub fn def() -> EffectDef {
    EffectDef::new(CUT, "Mask", vec![], |img, _, _| img)
}

/// An effect's mask settings resolved (the Mask effect's is on unless switched off).
pub fn settings(kind: &str, values: &Obj) -> Params {
    let mut o = resolve(schema(), values);
    if kind == CUT && !values.contains_key("maskOn") {
        o.insert("maskOn".into(), Value::Bool(true));
    }
    Params(o)
}

/// One coordinate of one point of the pen path as a setting of its own, so it can be automated or take an LFO:
/// `maskPath.<point>.<x|y>` is (point, 0 for x or 1 for y).
pub fn point_key(key: &str) -> Option<(usize, usize)> {
    let mut parts = key.strip_prefix("maskPath.")?.split('.');
    let (i, axis) = (parts.next()?.parse::<usize>().ok()?, parts.next()?);
    if parts.next().is_some() || i >= 256 {
        return None;
    }
    Some((i, match axis {
        "x" => 0,
        "y" => 1,
        _ => return None,
    }))
}

/// A mask setting's definition: one of the schema's, or a path point's coordinate.
pub fn param_def(key: &str) -> Option<ParamDef> {
    if let Some((i, axis)) = point_key(key) {
        // (Schemas hold static names: a point's are made once and kept.)
        static NAMES: OnceLock<std::sync::Mutex<std::collections::HashMap<String, (&'static str, &'static str)>>> = OnceLock::new();
        let mut names = NAMES.get_or_init(Default::default).lock().unwrap();
        let (k, l) = *names.entry(key.to_string()).or_insert_with(|| (Box::leak(key.to_string().into_boxed_str()), Box::leak(format!("Point {} {}", i + 1, if axis == 0 { "X" } else { "Y" }).into_boxed_str())));
        return Some(num(k, l, 0.0, 1.0, 0.5, 0.001));
    }
    schema().iter().find(|d| d.key == key).cloned()
}

/// A mask setting's stored value (a path point's coordinate comes out of the path).
pub fn get(values: &Obj, key: &str) -> Option<Value> {
    match point_key(key) {
        Some((i, axis)) => values.get("maskPath")?.get(i)?.get(axis).cloned(),
        None => values.get(key).cloned(),
    }
}

/// Store a mask setting (a path point's coordinate goes into the path; a point that isn't there is left alone).
pub fn put(values: &mut Obj, key: &str, v: Value) {
    match point_key(key) {
        Some((i, axis)) => {
            if let Some(c) = values.get_mut("maskPath").and_then(|p| p.get_mut(i)).and_then(|p| p.get_mut(axis)) {
                *c = v;
            }
        }
        None => {
            values.insert(key.to_string(), v);
        }
    }
}

/// Which mask settings matter for these (resolved) settings: the rack shows only those.
pub fn visible(key: &str, p: &Params) -> bool {
    let from = p.str("maskFrom");
    let shape = SHAPES.contains(&from);
    match key {
        "maskOn" => true,
        _ if !p.bool("maskOn") => false,
        "maskX" | "maskY" | "maskW" | "maskH" | "maskRot" => shape,
        "maskRound" => from == "rectangle",
        "maskSmooth" => from == "path",
        "maskLow" | "maskHigh" => from == "brightness",
        "maskColor" | "maskRange" => from == "colour",
        "maskSoft" => from == "brightness" || from == "colour",
        "maskClass" => from == "objects",
        "maskSource" | "maskUse" => from == "source",
        _ => true,
    }
}

/// The stored mask settings of an effect's params, each resolved against the schema: what survives when the
/// effect's own settings are resolved (which drops keys its schema doesn't have).
pub fn stored(values: &Obj) -> Obj {
    let mut out = Obj::new();
    for d in schema() {
        if let Some(v) = values.get(d.key) {
            out.insert(d.key.to_string(), d.resolve(Some(v)));
        }
    }
    if let Some(p) = values.get("maskPath").filter(|p| p.is_array()) {
        out.insert("maskPath".into(), p.clone());
    }
    out
}

/// A pen path's points from its stored value: `[[x, y], …]` in 0–1 frame coordinates.
pub fn points(v: Option<&Value>) -> Vec<(f64, f64)> {
    v.and_then(Value::as_array)
        .map(|a| a.iter().filter_map(|p| Some((p.get(0)?.as_f64()?, p.get(1)?.as_f64()?))).filter(|p| p.0.is_finite() && p.1.is_finite()).collect())
        .unwrap_or_default()
}

/// An effect's mask, when it has one switched on.
pub struct Mask {
    pub p: Params,
    pub path: Vec<(f64, f64)>,
    /// Draw the mask over the picture (`view`).
    pub show: bool,
    /// What went wrong making it (no model, no such source), for the rack's line under the effect.
    pub note: std::cell::RefCell<Option<String>>,
}

pub fn of(values: &Obj) -> Option<Mask> {
    of_fx("", values)
}

/// The mask of an effect of this kind (the Mask effect's is on by default).
pub fn of_fx(kind: &str, values: &Obj) -> Option<Mask> {
    let p = settings(kind, values);
    if !p.bool("maskOn") {
        return None;
    }
    let view = values.get("maskView").and_then(Value::as_bool) == Some(true);
    Some(Mask { show: p.bool("maskShow") && view, p, path: points(values.get("maskPath")), note: std::cell::RefCell::new(None) })
}

/// Show mask is a view, not part of the picture: the mask is drawn only where a render asks for it with
/// `maskView` beside a ticked `maskShow`. The app's monitor asks (this, on the project it draws); exports, stills,
/// frozen tracks and the command line never do, so a ticked Show mask can't end up in a file.
pub fn view(v: &mut Value) {
    match v {
        Value::Object(o) => {
            if o.get("maskShow").and_then(Value::as_bool) == Some(true) {
                o.insert("maskView".into(), Value::Bool(true));
            }
            o.values_mut().for_each(view);
        }
        Value::Array(a) => a.iter_mut().for_each(view),
        _ => {}
    }
}

/// Does this effect's mask read one of the clip's sources as its matte?
pub fn reads_sources(values: &Obj) -> bool {
    values.get("maskOn").and_then(Value::as_bool) == Some(true) && values.get("maskFrom").and_then(Value::as_str) == Some("source")
}

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// 0 below e0, 1 from e1, eased between.
fn step(e0: f32, e1: f32, x: f32) -> f32 {
    if e1 <= e0 { (x >= e0) as u8 as f32 } else { smooth((x - e0) / (e1 - e0)) }
}

/// How a path's points (0–1 of the frame, as drawn) are placed: moved by X / Y (from the middle), scaled by
/// Width / Height (0.5 is as drawn) and turned, about the middle of their bounds. In frame pixels.
pub struct Placement {
    c: (f64, f64),
    d: (f64, f64),
    s: (f64, f64),
    sin: f64,
    cos: f64,
    size: (f64, f64),
}

impl Placement {
    pub fn of(p: &Params, path: &[(f64, f64)], w: f64, h: f64) -> Placement {
        let (mut x0, mut y0, mut x1, mut y1) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
        for &(x, y) in path {
            x0 = x0.min(x);
            y0 = y0.min(y);
            x1 = x1.max(x);
            y1 = y1.max(y);
        }
        if path.is_empty() {
            (x0, y0, x1, y1) = (0.5, 0.5, 0.5, 0.5);
        }
        let (sin, cos) = p.num("maskRot").to_radians().sin_cos();
        Placement {
            c: ((x0 + x1) / 2.0 * w, (y0 + y1) / 2.0 * h),
            d: ((p.num("maskX") - 0.5) * w, (p.num("maskY") - 0.5) * h),
            s: (p.num("maskW") / 0.5, p.num("maskH") / 0.5),
            sin,
            cos,
            size: (w, h),
        }
    }
    /// A drawn point, in frame pixels as placed.
    pub fn to(&self, (x, y): (f64, f64)) -> (f64, f64) {
        let (px, py) = ((x * self.size.0 - self.c.0) * self.s.0, (y * self.size.1 - self.c.1) * self.s.1);
        (self.c.0 + self.d.0 + px * self.cos - py * self.sin, self.c.1 + self.d.1 + px * self.sin + py * self.cos)
    }
    /// The drawn point that lands on a frame pixel (None while the path is scaled to nothing).
    pub fn back(&self, (x, y): (f64, f64)) -> Option<(f64, f64)> {
        if self.s.0.abs() < 1e-6 || self.s.1.abs() < 1e-6 {
            return None;
        }
        let (qx, qy) = (x - self.c.0 - self.d.0, y - self.c.1 - self.d.1);
        let (px, py) = (qx * self.cos + qy * self.sin, -qx * self.sin + qy * self.cos);
        Some(((self.c.0 + px / self.s.0) / self.size.0, (self.c.1 + py / self.s.1) / self.size.1))
    }
}

/// The path's outline in frame pixels, as placed; curved paths are a closed Catmull-Rom spline through the points.
pub fn placed_path(p: &Params, path: &[(f64, f64)], w: f64, h: f64) -> Vec<(f64, f64)> {
    if path.len() < 3 {
        return vec![];
    }
    let place = Placement::of(p, path, w, h);
    let pts: Vec<(f64, f64)> = path.iter().map(|&q| place.to(q)).collect();
    if !p.bool("maskSmooth") {
        return pts;
    }
    let n = pts.len();
    let mut out = Vec::with_capacity(n * 12);
    for i in 0..n {
        let (a, b, c, d) = (pts[(i + n - 1) % n], pts[i], pts[(i + 1) % n], pts[(i + 2) % n]);
        for s in 0..12 {
            let t = s as f64 / 12.0;
            let (t2, t3) = (t * t, t * t * t);
            let f = |a: f64, b: f64, c: f64, d: f64| 0.5 * (2.0 * b + (c - a) * t + (2.0 * a - 5.0 * b + 4.0 * c - d) * t2 + (3.0 * b - a - 3.0 * c + d) * t3);
            out.push((f(a.0, b.0, c.0, d.0), f(a.1, b.1, c.1, d.1)));
        }
    }
    out
}

/// A polygon's coverage (even-odd), four lines to a pixel row.
fn fill_polygon(pts: &[(f64, f64)], w: usize, h: usize) -> Vec<f32> {
    let mut m = vec![0f32; w * h];
    if pts.len() < 3 {
        return m;
    }
    m.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
        let mut xs: Vec<f64> = Vec::new();
        for s in 0..4 {
            let sy = y as f64 + (s as f64 + 0.5) / 4.0;
            xs.clear();
            for i in 0..pts.len() {
                let (a, b) = (pts[i], pts[(i + 1) % pts.len()]);
                if (a.1 <= sy) != (b.1 <= sy) {
                    xs.push(a.0 + (sy - a.1) / (b.1 - a.1) * (b.0 - a.0));
                }
            }
            xs.sort_by(|a, b| a.total_cmp(b));
            for pair in xs.chunks_exact(2) {
                let (l, r) = (pair[0].max(0.0), pair[1].min(w as f64));
                if r <= l {
                    continue;
                }
                let (first, last) = (l.floor() as usize, ((r.ceil() as usize).max(1) - 1).min(w - 1));
                for (x, v) in row.iter_mut().enumerate().take(last + 1).skip(first) {
                    let cover = (r.min(x as f64 + 1.0) - l.max(x as f64)).max(0.0);
                    *v += 0.25 * cover as f32;
                }
            }
        }
    });
    m
}

fn transpose(m: &[f32], w: usize, h: usize) -> Vec<f32> {
    let mut t = vec![0f32; w * h];
    t.par_chunks_mut(h).enumerate().for_each(|(x, col)| {
        for (y, v) in col.iter_mut().enumerate() {
            *v = m[y * w + x];
        }
    });
    t
}

/// A box blur along the rows (edges repeat).
fn blur_rows(m: &mut [f32], w: usize, r: usize) {
    if r == 0 || w == 0 {
        return;
    }
    let n = (2 * r + 1) as f32;
    m.par_chunks_mut(w).for_each(|row| {
        let src = row.to_vec();
        let at = |i: isize| src[i.clamp(0, w as isize - 1) as usize];
        let mut sum: f32 = (-(r as isize)..=r as isize).map(at).sum();
        for (x, v) in row.iter_mut().enumerate() {
            // (The running sum drifts by a hair: kept in range.)
            *v = (sum / n).clamp(0.0, 1.0);
            sum += at(x as isize + r as isize + 1) - at(x as isize - r as isize);
        }
    });
}

/// The largest (or smallest) value within `r` along the rows.
fn spread_rows(m: &mut [f32], w: usize, r: usize, largest: bool) {
    if r == 0 || w == 0 {
        return;
    }
    m.par_chunks_mut(w).for_each(|row| {
        let src: Vec<f32> = if largest { row.to_vec() } else { row.iter().map(|v| -v).collect() };
        // A queue of indices whose values fall: its front is the window's largest.
        let mut q: std::collections::VecDeque<usize> = std::collections::VecDeque::new();
        let mut next = 0;
        for (x, v) in row.iter_mut().enumerate() {
            while next < w && next <= x + r {
                while q.back().is_some_and(|&b| src[b] <= src[next]) {
                    q.pop_back();
                }
                q.push_back(next);
                next += 1;
            }
            while q.front().is_some_and(|&f| f + r < x) {
                q.pop_front();
            }
            let top = src[*q.front().unwrap()];
            *v = if largest { top } else { -top };
        }
    });
}

/// Both ways: along the rows, then along the columns.
fn both(m: Vec<f32>, w: usize, h: usize, f: impl Fn(&mut [f32], usize)) -> Vec<f32> {
    let mut m = m;
    f(&mut m, w);
    let mut t = transpose(&m, w, h);
    f(&mut t, h);
    transpose(&t, h, w)
}

impl Mask {
    /// The mask over a frame: 0 (the effect's input shows) to 1 (its output), before Amount.
    pub fn plane(&self, input: &Frame, k: f64) -> Vec<f32> {
        self.plane_with(input, k, &[])
    }

    /// The same, with the clip's sources (a mask can be made from one).
    pub fn plane_with(&self, input: &Frame, k: f64, sources: &[Source]) -> Vec<f32> {
        let (w, h) = (input.width, input.height);
        let p = &self.p;
        let grow = (p.num("maskGrow") * k) as f32;
        let feather = (p.num("maskFeather") * k) as f32;
        let from = p.str("maskFrom");
        let mut m = match from {
            "rectangle" | "ellipse" => {
                // A signed distance (pixels, negative inside): grow and feather are exact, with no blur.
                let (cx, cy) = (p.num("maskX") * w as f64, p.num("maskY") * h as f64);
                let (hw, hh) = ((p.num("maskW") * w as f64 / 2.0) as f32, (p.num("maskH") * h as f64 / 2.0) as f32);
                let (sin, cos) = p.num("maskRot").to_radians().sin_cos();
                let round = p.num("maskRound") as f32 * hw.min(hh);
                let ellipse = from == "ellipse";
                let mut m = vec![0f32; w * h];
                m.par_chunks_mut(w.max(1)).enumerate().for_each(|(y, row)| {
                    for (x, v) in row.iter_mut().enumerate() {
                        let (dx, dy) = (x as f64 + 0.5 - cx, y as f64 + 0.5 - cy);
                        let (px, py) = ((dx * cos + dy * sin) as f32, (-dx * sin + dy * cos) as f32);
                        let d = if hw <= 0.0 || hh <= 0.0 {
                            f32::MAX
                        } else if ellipse {
                            let k0 = ((px / hw).powi(2) + (py / hh).powi(2)).sqrt();
                            let k1 = ((px / (hw * hw)).powi(2) + (py / (hh * hh)).powi(2)).sqrt();
                            if k1 > 0.0 { k0 * (k0 - 1.0) / k1 } else { -hw.min(hh) }
                        } else {
                            let (qx, qy) = (px.abs() - (hw - round), py.abs() - (hh - round));
                            (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt() + qx.max(qy).min(0.0) - round
                        };
                        let d = d - grow;
                        *v = if feather > 0.5 { smooth(0.5 - d / (2.0 * feather)) } else { (0.5 - d).clamp(0.0, 1.0) };
                    }
                });
                return self.finish(m);
            }
            "path" => {
                let pts = placed_path(p, &self.path, w as f64, h as f64);
                // Fewer than three points is no shape yet: the whole frame, so the effect doesn't vanish mid-draw.
                if pts.is_empty() { vec![1f32; w * h] } else { fill_polygon(&pts, w, h) }
            }
            "brightness" => {
                let (lo, hi) = (p.num("maskLow").min(p.num("maskHigh")) as f32, p.num("maskLow").max(p.num("maskHigh")) as f32);
                let s = p.num("maskSoft") as f32 * 0.25;
                let mut m = vec![0f32; w * h];
                m.par_iter_mut().zip(input.data.par_chunks_exact(4)).for_each(|(v, q)| {
                    let l = (q[0] as f32 * 77.0 + q[1] as f32 * 150.0 + q[2] as f32 * 29.0) / (256.0 * 255.0);
                    *v = step(lo - s, lo, l) * (1.0 - step(hi, hi + s, l));
                    if lo <= 0.0 && l <= hi {
                        *v = 1.0;
                    }
                });
                m
            }
            "colour" => {
                let c = crate::util::hex2rgb(p.str("maskColor"));
                let range = p.num("maskRange") as f32;
                let s = p.num("maskSoft") as f32 * 0.5;
                let mut m = vec![0f32; w * h];
                m.par_iter_mut().zip(input.data.par_chunks_exact(4)).for_each(|(v, q)| {
                    let d = ((q[0] as f32 - c[0] as f32).powi(2) + (q[1] as f32 - c[1] as f32).powi(2) + (q[2] as f32 - c[2] as f32).powi(2)).sqrt() / 441.673;
                    *v = 1.0 - step(range, range + s, d);
                });
                m
            }
            "person" | "face" | "hair" | "clothes" => {
                // The segmentation model's classes: a person is anything but background.
                let class: Option<u8> = match from {
                    "face" => Some(3),
                    "hair" => Some(1),
                    "clothes" => Some(4),
                    _ => None,
                };
                match crate::vision::get().map(|v| v.segment(input)) {
                    Some(Ok(seg)) if seg.len() == w * h => seg.par_iter().map(|s| if class.map_or(*s != 0, |c| *s == c) { 1.0 } else { 0.0 }).collect(),
                    Some(Ok(_)) => self.whole(w * h, "the segmentation came back at another size"),
                    Some(Err(e)) => self.whole(w * h, &format!("segmentation unavailable: {e}")),
                    None => self.whole(w * h, "this mask needs the vision models (none here)"),
                }
            }
            "objects" => {
                // The detector's boxes, every class or the ones named ("person, dog").
                let only: Vec<String> = p.str("maskClass").split(',').map(|s| s.trim().to_lowercase()).filter(|s| !s.is_empty()).collect();
                match crate::vision::get().and_then(|v| v.objects(input)) {
                    Some(Ok(found)) => {
                        let boxes: Vec<[f64; 4]> = found
                            .iter()
                            .filter(|o| o.score >= 0.3 && (only.is_empty() || crate::vision::OBJECT_CLASSES.get(o.class).is_some_and(|c| only.iter().any(|n| n == c))))
                            .map(|o| o.bbox)
                            .collect();
                        let mut m = vec![0f32; w * h];
                        m.par_chunks_mut(w.max(1)).enumerate().for_each(|(y, row)| {
                            let yc = y as f64 + 0.5;
                            for b in boxes.iter().filter(|b| yc >= b[1] && yc < b[1] + b[3]) {
                                let (x0, x1) = ((b[0].max(0.0).round() as usize).min(w), ((b[0] + b[2]).max(0.0).round() as usize).min(w));
                                row[x0..x1.max(x0)].fill(1.0);
                            }
                        });
                        m
                    }
                    Some(Err(e)) => self.whole(w * h, &format!("object detection unavailable: {e}")),
                    None => self.whole(w * h, "this mask needs the vision models (none here)"),
                }
            }
            "source" => {
                // One of the clip's sources as a matte: its brightness, or what of it is opaque.
                match sources.get(p.num("maskSource").max(0.0) as usize).map(|s| &s.frame).filter(|f| f.width == w && f.height == h) {
                    Some(f) if p.is("maskUse", "alpha") => f.data.par_chunks_exact(4).map(|q| q[3] as f32 / 255.0).collect(),
                    Some(f) => f.data.par_chunks_exact(4).map(|q| (q[0] as f32 * 77.0 + q[1] as f32 * 150.0 + q[2] as f32 * 29.0) / (256.0 * 255.0) * (q[3] as f32 / 255.0)).collect(),
                    None => self.whole(w * h, "the mask's source isn't one of this clip's sources (track inserts and the final chain have none)"),
                }
            }
            _ => input.data.par_chunks_exact(4).map(|q| q[3] as f32 / 255.0).collect(),
        };
        let g = grow.abs().round() as usize;
        if g > 0 {
            m = both(m, w, h, |m, w| spread_rows(m, w, g, grow > 0.0));
        }
        // Two box blurs: a tent, close enough to a Gaussian of that reach.
        let f = (feather / 2.0).round() as usize;
        if f > 0 {
            m = both(m, w, h, |m, w| {
                blur_rows(m, w, f);
                blur_rows(m, w, f);
            });
        }
        self.finish(m)
    }

    /// Everywhere, with why: a mask that can't be made hides nothing, and says so under the effect.
    fn whole(&self, n: usize, why: &str) -> Vec<f32> {
        *self.note.borrow_mut() = Some(why.to_string());
        vec![1f32; n]
    }

    fn finish(&self, mut m: Vec<f32>) -> Vec<f32> {
        if self.p.bool("maskInvert") {
            m.par_iter_mut().for_each(|v| *v = 1.0 - *v);
        }
        m
    }

    /// The effect's output where the mask is, its input elsewhere. An effect that changes the frame's size isn't
    /// masked. Show mask tints what is outside red.
    pub fn apply(&self, before: &Frame, after: Frame, k: f64) -> Frame {
        self.apply_with(before, after, k, &[], false)
    }

    /// `cut`: the Mask effect, which makes what is outside the mask transparent instead of mixing anything.
    pub fn apply_with(&self, before: &Frame, after: Frame, k: f64, sources: &[Source], cut: bool) -> Frame {
        if before.width != after.width || before.height != after.height || before.width == 0 {
            return after;
        }
        let m = self.plane_with(before, k, sources);
        let amount = self.p.num("maskAmount") as f32;
        let show = self.show;
        if cut {
            let mut out = after;
            out.data.par_chunks_exact_mut(4).zip(m.par_iter()).for_each(|(o, &m)| {
                // Amount brings back what the mask cut.
                let keep = 1.0 - (1.0 - m.clamp(0.0, 1.0)) * amount;
                if show {
                    let r = 0.55 * (1.0 - keep);
                    o[0] = u8c((o[0] as f32 + (255.0 - o[0] as f32) * r) as f64);
                    o[1] = u8c((o[1] as f32 * (1.0 - r) + 30.0 * r) as f64);
                    o[2] = u8c((o[2] as f32 * (1.0 - r) + 40.0 * r) as f64);
                } else {
                    o[3] = u8c((o[3] as f32 * keep) as f64);
                }
            });
            return out;
        }
        let mut out = after;
        out.data.par_chunks_exact_mut(4).zip(before.data.par_chunks_exact(4)).zip(m.par_iter()).for_each(|((o, b), &m)| {
            let t = (m * amount).clamp(0.0, 1.0);
            if t < 1.0 {
                for c in 0..4 {
                    o[c] = u8c((b[c] as f32 + (o[c] as f32 - b[c] as f32) * t) as f64);
                }
            }
            if show {
                let r = 0.55 * (1.0 - m.clamp(0.0, 1.0));
                o[0] = u8c((o[0] as f32 + (255.0 - o[0] as f32) * r) as f64);
                o[1] = u8c((o[1] as f32 * (1.0 - r) + 30.0 * r) as f64);
                o[2] = u8c((o[2] as f32 * (1.0 - r) + 40.0 * r) as f64);
                o[3] = o[3].max((255.0 * r) as u8);
            }
        });
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn mask(v: Value) -> Mask {
        let mut o = v.as_object().unwrap().clone();
        o.insert("maskOn".into(), json!(true));
        of(&o).unwrap()
    }

    fn grey(w: usize, h: usize, f: impl Fn(usize, usize) -> [u8; 4]) -> Frame {
        let mut fr = Frame::new(w, h);
        for y in 0..h {
            for x in 0..w {
                fr.data[(y * w + x) * 4..(y * w + x) * 4 + 4].copy_from_slice(&f(x, y));
            }
        }
        fr
    }

    #[test]
    fn off_is_no_mask() {
        assert!(of(&Obj::new()).is_none());
        assert!(of(json!({ "maskOn": false, "maskFrom": "ellipse" }).as_object().unwrap()).is_none());
    }

    #[test]
    fn a_rectangle_covers_its_box_and_nothing_else() {
        let f = Frame::new(100, 50);
        let m = mask(json!({ "maskX": 0.5, "maskY": 0.5, "maskW": 0.5, "maskH": 0.5 })).plane(&f, 1.0);
        let at = |x: usize, y: usize| m[y * 100 + x];
        assert_eq!(at(50, 25), 1.0);
        assert_eq!(at(26, 14), 1.0);
        assert_eq!(at(23, 25), 0.0);
        assert_eq!(at(50, 10), 0.0);
        let sum: f32 = m.iter().sum();
        assert!((sum - 50.0 * 25.0).abs() < 1.0, "{sum}");
        // Inverted, grown and feathered.
        let inv = mask(json!({ "maskInvert": true })).plane(&f, 1.0);
        assert_eq!(inv[25 * 100 + 50], 0.0);
        let grown: f32 = mask(json!({ "maskGrow": 5 })).plane(&f, 1.0).iter().sum();
        // (Grown corners are round.)
        assert!((grown - (60.0 * 35.0 - (4.0 - std::f32::consts::PI) * 25.0)).abs() < 2.0, "{grown}");
        let soft = mask(json!({ "maskFeather": 10 })).plane(&f, 1.0);
        assert!((soft[25 * 100 + 25] - 0.5).abs() < 0.05 && soft[25 * 100 + 50] == 1.0 && soft[25 * 100 + 5] == 0.0);
        // Half the size, half the feather: the same look.
        let small = mask(json!({ "maskFeather": 10 })).plane(&Frame::new(50, 25), 0.5);
        assert!((small[12 * 50 + 15] - soft[25 * 100 + 30]).abs() < 0.08);
    }

    #[test]
    fn an_ellipse_and_a_path() {
        let f = Frame::new(100, 100);
        let e: f32 = mask(json!({ "maskFrom": "ellipse" })).plane(&f, 1.0).iter().sum();
        assert!((e - std::f32::consts::PI * 25.0 * 25.0).abs() < 12.0, "{e}");
        // No points yet: everywhere.
        assert!(mask(json!({ "maskFrom": "path" })).plane(&f, 1.0).iter().all(|v| *v == 1.0));
        let tri = json!({ "maskFrom": "path", "maskPath": [[0.1, 0.1], [0.9, 0.1], [0.1, 0.9]] });
        let t = mask(tri.clone()).plane(&f, 1.0);
        let sum: f32 = t.iter().sum();
        assert!((sum - 3200.0).abs() < 4.0, "{sum}");
        assert!(t[20 * 100 + 20] == 1.0 && t[80 * 100 + 80] == 0.0);
        // Moved right by a tenth of the frame.
        let mut moved = tri.clone();
        moved["maskX"] = json!(0.6);
        let t2 = mask(moved).plane(&f, 1.0);
        assert!(t2[20 * 100 + 12] == 0.0 && t2[20 * 100 + 30] == 1.0);
        // Placed and back again, scaled and turned.
        let pm = mask(json!({ "maskX": 0.6, "maskW": 0.8, "maskH": 0.3, "maskRot": 30 }));
        let pl = Placement::of(&pm.p, &[(0.1, 0.1), (0.9, 0.1), (0.1, 0.9)], 100.0, 60.0);
        let back = pl.back(pl.to((0.3, 0.7))).unwrap();
        assert!((back.0 - 0.3).abs() < 1e-9 && (back.1 - 0.7).abs() < 1e-9);
        // Curved, grown and feathered paths still fill.
        let mut c = tri;
        c["maskSmooth"] = json!(true);
        c["maskGrow"] = json!(-4);
        c["maskFeather"] = json!(8);
        let cm = mask(c).plane(&f, 1.0);
        assert!(cm[30 * 100 + 30] > 0.9 && cm[95 * 100 + 95] == 0.0, "{} {}", cm[30 * 100 + 30], cm[95 * 100 + 95]);
    }

    #[test]
    fn picture_masks_read_the_input() {
        let f = grey(64, 4, |x, _| if x < 32 { [20, 20, 20, 255] } else { [240, 60, 60, 128] });
        let b = mask(json!({ "maskFrom": "brightness", "maskLow": 0.3, "maskHigh": 1, "maskSoft": 0 })).plane(&f, 1.0);
        assert!(b[5] == 0.0 && b[40] == 1.0);
        let c = mask(json!({ "maskFrom": "colour", "maskColor": "#f03c3c", "maskRange": 0.1, "maskSoft": 0 })).plane(&f, 1.0);
        assert!(c[5] == 0.0 && c[40] == 1.0);
        let a = mask(json!({ "maskFrom": "alpha" })).plane(&f, 1.0);
        assert!(a[5] == 1.0 && (a[40] - 128.0 / 255.0).abs() < 1e-6);
        // Grown by 4: four more pixels of the dark side.
        let g = mask(json!({ "maskFrom": "brightness", "maskLow": 0.3, "maskSoft": 0, "maskGrow": 4 })).plane(&f, 1.0);
        assert!(g[28] == 1.0 && g[27] == 0.0);
        let s = mask(json!({ "maskFrom": "brightness", "maskLow": 0.3, "maskSoft": 0, "maskGrow": -4 })).plane(&f, 1.0);
        assert!(s[35] == 0.0 && s[36] == 1.0);
    }

    #[test]
    fn the_mix_keeps_the_input_outside() {
        let before = grey(100, 50, |_, _| [10, 20, 30, 255]);
        let after = grey(100, 50, |_, _| [200, 100, 50, 255]);
        let out = mask(json!({})).apply(&before, after.clone(), 1.0);
        assert_eq!(&out.data[(25 * 100 + 50) * 4..][..4], &[200, 100, 50, 255]);
        assert_eq!(&out.data[(5 * 100 + 5) * 4..][..4], &[10, 20, 30, 255]);
        let half = mask(json!({ "maskAmount": 0.5 })).apply(&before, after.clone(), 1.0);
        assert_eq!(&half.data[(25 * 100 + 50) * 4..][..4], &[105, 60, 40, 255]);
        // Another size: left alone.
        assert_eq!(mask(json!({})).apply(&Frame::new(10, 10), after.clone(), 1.0), after);
    }

    #[test]
    fn a_chain_masks_its_effect_and_a_loaded_project_keeps_the_mask() {
        use model::Resolver;
        let img = grey(100, 50, |_, _| [10, 20, 30, 255]);
        let stored = json!({ "invert": true, "maskOn": true, "maskFrom": "ellipse", "nope": 1 });
        let params = crate::Schemas.effect_params("color", stored.as_object().unwrap());
        assert!(params["maskOn"] == true && params["maskFrom"] == "ellipse" && !params.contains_key("nope"));
        let fx: model::EffectInstance = serde_json::from_value(json!({ "id": "fx1", "type": "color", "params": params })).unwrap();
        let out = crate::run_chain(img.clone(), &[fx.clone()], 1.0, 0.0, &[], &mut Default::default(), None);
        assert_eq!(&out.data[(25 * 100 + 50) * 4..][..4], &[245, 235, 225, 255], "inverted inside");
        assert_eq!(&out.data[(2 * 100 + 2) * 4..][..4], &[10, 20, 30, 255], "as it was outside");
        // The mask is part of the stage key: another mask is another stage.
        struct No;
        impl crate::pipeline::StageStore for No {
            fn get(&self, _: &str) -> Option<Frame> {
                None
            }
            fn set(&self, _: String, _: &Frame) {}
        }
        let cache = crate::pipeline::ChainCache { store: &No, key: "k".into(), temporal_sig: String::new() };
        let mut other = fx.clone();
        other.params.insert("maskFeather".into(), json!(20));
        assert_ne!(crate::pipeline::chain_keys(&cache, &[fx], 0.0), crate::pipeline::chain_keys(&cache, &[other], 0.0));
    }

    #[test]
    fn stored_keeps_only_mask_settings() {
        let v = json!({ "amount": 3, "maskOn": true, "maskFeather": 900, "maskPath": [[0, 0]], "maskNope": 1 });
        let s = stored(v.as_object().unwrap());
        assert_eq!(Value::Object(s), json!({ "maskOn": true, "maskFeather": 200, "maskPath": [[0, 0]] }));
    }

    #[test]
    fn show_mask_is_a_view() {
        let before = grey(8, 8, |_, _| [10, 200, 10, 255]);
        let after = grey(8, 8, |_, _| [200, 10, 10, 255]);
        let small = json!({ "maskW": 0.25, "maskH": 0.25, "maskShow": true });
        // Ticked alone (an export): the mask mixes, nothing is tinted.
        let plain = mask(json!({ "maskW": 0.25, "maskH": 0.25 })).apply(&before, after.clone(), 1.0);
        assert_eq!(mask(small.clone()).apply(&before, after.clone(), 1.0).data, plain.data);
        // The monitor's copy of the project asks for it.
        let mut seen = json!({ "chain": [{ "params": small }] });
        view(&mut seen);
        assert_eq!(seen["chain"][0]["params"]["maskView"], json!(true));
        let shown = mask(seen["chain"][0]["params"].clone()).apply(&before, after, 1.0);
        assert_ne!(shown.data, plain.data);
        let mut off = json!({ "params": { "maskShow": false } });
        view(&mut off);
        assert!(off["params"].get("maskView").is_none());
    }

    #[test]
    fn the_mask_effect_cuts_alpha() {
        let img = grey(40, 40, |_, _| [90, 90, 90, 255]);
        let m = of_fx(CUT, json!({ "maskFrom": "ellipse", "maskW": 0.5, "maskH": 0.5 }).as_object().unwrap()).expect("on by default");
        let out = m.apply_with(&img, img.clone(), 1.0, &[], true);
        assert_eq!(out.data[(20 * 40 + 20) * 4 + 3], 255);
        assert_eq!(out.data[3], 0);
        assert_eq!(&out.data[..3], &[90, 90, 90], "colour untouched");
        assert!(of_fx(CUT, json!({ "maskOn": false }).as_object().unwrap()).is_none());
        assert!(of_fx("color", &Obj::new()).is_none());
    }

    #[test]
    fn a_source_is_a_matte() {
        let img = grey(8, 4, |_, _| [0, 0, 0, 255]);
        let matte = Source::new(grey(8, 4, |x, _| if x < 4 { [255, 255, 255, 255] } else { [0, 0, 0, 255] }));
        let m = mask(json!({ "maskFrom": "source", "maskSource": 0 }));
        let pl = m.plane_with(&img, 1.0, std::slice::from_ref(&matte));
        assert!(pl[0] > 0.99 && pl[7] == 0.0);
        assert!(m.note.borrow().is_none());
        assert!(reads_sources(json!({ "maskOn": true, "maskFrom": "source" }).as_object().unwrap()));
        // No such source: everywhere, and it says why.
        assert!(m.plane_with(&img, 1.0, &[]).iter().all(|v| *v == 1.0));
        assert!(m.note.borrow().is_some());
        // Without the vision models a person mask hides nothing and says so.
        let person = mask(json!({ "maskFrom": "person" }));
        assert!(person.plane(&img, 1.0).iter().all(|v| *v == 1.0) && person.note.borrow().is_some());
    }

    #[test]
    fn path_points_are_settings() {
        assert_eq!(point_key("maskPath.3.y"), Some((3, 1)));
        assert_eq!(point_key("maskPath.x"), None);
        assert_eq!(point_key("maskPath.1.x.y"), None);
        let mut o = json!({ "maskPath": [[0.1, 0.2], [0.3, 0.4]] }).as_object().unwrap().clone();
        assert_eq!(get(&o, "maskPath.1.x"), Some(json!(0.3)));
        put(&mut o, "maskPath.1.x", json!(0.8));
        put(&mut o, "maskPath.5.x", json!(0.8));
        assert_eq!(o["maskPath"], json!([[0.1, 0.2], [0.8, 0.4]]));
        assert!(is_key("maskPath.0.x") && param_def("maskPath.0.x").is_some_and(|d| d.animatable));
    }
}

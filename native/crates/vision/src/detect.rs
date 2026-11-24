//! Objects and bodies: MediaPipe's object detector (EfficientDet-Lite0, 80 COCO classes) and its pose landmarks
//! model, on [`tflite`](crate::tflite). The detector's file has no post-processing operator, so its anchors, box
//! decoding and non-maximum suppression are here (as MediaPipe's SSD anchors and tensors-to-detections calculators
//! do them). Bodies come from the detector's people: each person box, grown to a square, is cropped and run through
//! the landmarks model (MediaPipe finds them with its own pose detector, a sparse model this interpreter can't run).

use crate::tflite::Model;
use engine::Frame;
use engine::vision::{Object, Pose};

const SIDE: usize = 320;
const CLASSES: usize = 90;

/// One file out of a `.task` bundle (a zip whose entries are stored, not compressed).
pub fn task_entry(zip: &[u8], name: &str) -> Result<Vec<u8>, String> {
    let u16_at = |i: usize| zip.get(i..i + 2).map(|b| u16::from_le_bytes([b[0], b[1]]) as usize);
    let u32_at = |i: usize| zip.get(i..i + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize);
    // The central directory, from the end record.
    let end = (0..zip.len().saturating_sub(21)).rev().find(|&i| zip[i..].starts_with(b"PK\x05\x06")).ok_or("not a zip")?;
    let (count, mut at) = (u16_at(end + 10).ok_or("bad zip")?, u32_at(end + 16).ok_or("bad zip")?);
    for _ in 0..count {
        if !zip.get(at..).is_some_and(|z| z.starts_with(b"PK\x01\x02")) {
            return Err("bad zip directory".into());
        }
        let (method, size) = (u16_at(at + 10).ok_or("bad zip")?, u32_at(at + 20).ok_or("bad zip")?);
        let (nl, xl, cl) = (u16_at(at + 28).ok_or("bad zip")?, u16_at(at + 30).ok_or("bad zip")?, u16_at(at + 32).ok_or("bad zip")?);
        let local = u32_at(at + 42).ok_or("bad zip")?;
        let entry = zip.get(at + 46..at + 46 + nl).ok_or("bad zip")?;
        if entry == name.as_bytes() {
            if method != 0 {
                return Err(format!("{name} is compressed"));
            }
            let (lnl, lxl) = (u16_at(local + 26).ok_or("bad zip")?, u16_at(local + 28).ok_or("bad zip")?);
            let start = local + 30 + lnl + lxl;
            return zip.get(start..start + size).map(<[u8]>::to_vec).ok_or_else(|| "bad zip entry".into());
        }
        at += 46 + nl + xl + cl;
    }
    Err(format!("{name} isn't in the bundle"))
}

/// EfficientDet's anchors (levels 3–7, three scales and three aspect ratios at each place), as (cx, cy, w, h) in
/// input pixels, in the model's output order: by level, then place (row by row), then scale, then aspect.
fn anchors() -> Vec<[f32; 4]> {
    let mut out = Vec::with_capacity(19206);
    for level in 3..=7 {
        let stride = (1usize << level) as f32;
        let n = SIDE.div_ceil(1 << level);
        for y in 0..n {
            for x in 0..n {
                for s in 0..3 {
                    for aspect in [1.0f32, 2.0, 0.5] {
                        let size = 3.0 * stride * 2f32.powf(s as f32 / 3.0);
                        let (ax, ay) = (aspect.sqrt(), 1.0 / aspect.sqrt());
                        out.push([(x as f32 + 0.5) * stride, (y as f32 + 0.5) * stride, size * ax, size * ay]);
                    }
                }
            }
        }
    }
    out
}

fn sigmoid(v: f32) -> f32 {
    1.0 / (1.0 + (-v).exp())
}

fn iou(a: &[f64; 4], b: &[f64; 4]) -> f64 {
    let (x0, y0) = (a[0].max(b[0]), a[1].max(b[1]));
    let (x1, y1) = ((a[0] + a[2]).min(b[0] + b[2]), (a[1] + a[3]).min(b[1] + b[3]));
    let i = (x1 - x0).max(0.0) * (y1 - y0).max(0.0);
    let u = a[2] * a[3] + b[2] * b[3] - i;
    if u > 0.0 { i / u } else { 0.0 }
}

/// A frame's RGB at a fractional position (bilinear, edges clamped), 0–255.
fn sample(f: &Frame, x: f64, y: f64) -> [f32; 3] {
    let (w, h) = (f.width as isize, f.height as isize);
    let (fx, fy) = (x - 0.5, y - 0.5);
    let (x0, y0) = (fx.floor(), fy.floor());
    let (dx, dy) = ((fx - x0) as f32, (fy - y0) as f32);
    let px = |xx: isize, yy: isize| {
        let i = ((yy.clamp(0, h - 1) * w + xx.clamp(0, w - 1)) * 4) as usize;
        [f.data[i] as f32, f.data[i + 1] as f32, f.data[i + 2] as f32]
    };
    let (x0, y0) = (x0 as isize, y0 as isize);
    let (a, b, c, d) = (px(x0, y0), px(x0 + 1, y0), px(x0, y0 + 1), px(x0 + 1, y0 + 1));
    std::array::from_fn(|k| (a[k] * (1.0 - dx) + b[k] * dx) * (1.0 - dy) + (c[k] * (1.0 - dx) + d[k] * dx) * dy)
}

/// A square crop of a frame (centre, side, in frame pixels) at n×n, RGB mapped by `norm`, black outside the frame.
fn crop(f: &Frame, cx: f64, cy: f64, side: f64, n: usize, norm: impl Fn(f32) -> f32) -> Vec<f32> {
    let mut x = vec![0f32; n * n * 3];
    let step = side / n as f64;
    let (x0, y0) = (cx - side / 2.0, cy - side / 2.0);
    let (fw, fh) = (f.width as f64, f.height as f64);
    for j in 0..n {
        for i in 0..n {
            let (sx, sy) = (x0 + (i as f64 + 0.5) * step, y0 + (j as f64 + 0.5) * step);
            let px = if sx < 0.0 || sy < 0.0 || sx >= fw || sy >= fh { [0.0; 3] } else { sample(f, sx, sy) };
            for k in 0..3 {
                x[(j * n + i) * 3 + k] = norm(px[k]);
            }
        }
    }
    x
}

pub struct Detector {
    model: Model,
    gpu: Option<crate::tflite::gpu::GpuModel>,
    anchors: Vec<[f32; 4]>,
}

impl Detector {
    pub fn new(model: Model, gpu: bool) -> Detector {
        let gpu = if gpu { crate::tflite::gpu::GpuModel::new(&model).ok() } else { None };
        Detector { model, gpu, anchors: anchors() }
    }

    fn run(&self, x: &[f32]) -> Result<Vec<Vec<f32>>, String> {
        if let Some(g) = &self.gpu {
            if let Ok(out) = g.run(x) {
                return Ok(out);
            }
        }
        self.model.run(&[x])
    }

    /// Objects in a frame, most confident first, down to `min`.
    pub fn objects(&self, f: &Frame, min: f32) -> Result<Vec<Object>, String> {
        // The frame stretched to the model's square (bilinear, sampled at pixel corners as MediaPipe's CPU
        // image-to-tensor does: its confidences then agree to three places), RGB −1…1.
        let (ux, uy) = (f.width as f64 / SIDE as f64, f.height as f64 / SIDE as f64);
        let mut x = vec![0f32; SIDE * SIDE * 3];
        for j in 0..SIDE {
            for i in 0..SIDE {
                let px = sample(f, i as f64 * ux + 0.5, j as f64 * uy + 0.5);
                for k in 0..3 {
                    x[(j * SIDE + i) * 3 + k] = px[k] / 127.5 - 1.0;
                }
            }
        }
        let out = self.run(&x)?;
        let n = self.anchors.len();
        let (scores, boxes) = match (out.iter().find(|o| o.len() == n * CLASSES), out.iter().find(|o| o.len() == n * 4)) {
            (Some(s), Some(b)) => (s, b),
            _ => return Err("object detector: unexpected outputs".into()),
        };
        // Each anchor's best class, past the cut-off (the model's scores are already 0–1).
        let mut found: Vec<Object> = vec![];
        for (a, anc) in self.anchors.iter().enumerate() {
            let row = &scores[a * CLASSES..(a + 1) * CLASSES];
            let (mut best, mut bv) = (0, f32::NEG_INFINITY);
            for (c, &v) in row.iter().enumerate() {
                if v > bv {
                    (best, bv) = (c, v);
                }
            }
            if bv < min {
                continue;
            }
            let t = &boxes[a * 4..a * 4 + 4];
            let (cy, cx) = (t[0] * anc[3] + anc[1], t[1] * anc[2] + anc[0]);
            let (h, w) = (t[2].exp() * anc[3], t[3].exp() * anc[2]);
            let (x0, y0) = ((cx - w / 2.0) as f64 * ux, (cy - h / 2.0) as f64 * uy);
            found.push(Object { class: best, score: bv as f64, bbox: [x0, y0, w as f64 * ux, h as f64 * uy] });
        }
        found.sort_by(|a, b| b.score.total_cmp(&a.score));
        // Non-maximum suppression: a box that overlaps a more confident one by half or more goes.
        let mut kept: Vec<Object> = vec![];
        for o in found {
            if kept.iter().all(|k| iou(&k.bbox, &o.bbox) < 0.5) {
                kept.push(o);
                if kept.len() == 25 {
                    break;
                }
            }
        }
        // Boxes clipped to the frame.
        let (fw, fh) = (f.width as f64, f.height as f64);
        for o in &mut kept {
            let (x0, y0) = (o.bbox[0].clamp(0.0, fw), o.bbox[1].clamp(0.0, fh));
            let (x1, y1) = ((o.bbox[0] + o.bbox[2]).clamp(0.0, fw), (o.bbox[1] + o.bbox[3]).clamp(0.0, fh));
            o.bbox = [x0, y0, x1 - x0, y1 - y0];
        }
        kept.retain(|o| o.bbox[2] >= 1.0 && o.bbox[3] >= 1.0);
        Ok(kept)
    }
}

pub struct Landmarks {
    model: Model,
}

impl Landmarks {
    /// From `pose_landmarker_*.task` (its landmarks model; the bundle's detector isn't used).
    pub fn from_task(task: &[u8]) -> Result<Landmarks, String> {
        Ok(Landmarks { model: Model::read(&task_entry(task, "pose_landmarks_detector.tflite")?)? })
    }

    /// The body inside a person's box (x, y, w, h), if the model is at least `need` sure one is there.
    pub fn pose(&self, f: &Frame, b: [f64; 4], need: f64) -> Result<Option<Pose>, String> {
        const N: usize = 256;
        let (cx, cy) = (b[0] + b[2] / 2.0, b[1] + b[3] / 2.0);
        let side = b[2].max(b[3]) * 1.25;
        let x = crop(f, cx, cy, side, N, |v| v / 255.0);
        let out = self.model.run(&[&x])?;
        let (Some(pts), Some(presence)) = (out.iter().find(|o| o.len() == 195), out.iter().find(|o| o.len() == 1)) else {
            return Err("pose model: unexpected outputs".into());
        };
        // How sure it is that a body is there (already 0–1).
        let score = presence[0] as f64;
        if score < need {
            return Ok(None);
        }
        let s = side / N as f64;
        let (x0, y0) = (cx - side / 2.0, cy - side / 2.0);
        let points: Vec<[f64; 3]> = (0..33).map(|i| [x0 + pts[i * 5] as f64 * s, y0 + pts[i * 5 + 1] as f64 * s, sigmoid(pts[i * 5 + 3]) as f64]).collect();
        let (mut bx0, mut by0, mut bx1, mut by1) = (f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
        for p in points.iter().filter(|p| p[2] >= 0.5) {
            (bx0, by0, bx1, by1) = (bx0.min(p[0]), by0.min(p[1]), bx1.max(p[0]), by1.max(p[1]));
        }
        if bx0 > bx1 {
            return Ok(None);
        }
        Ok(Some(Pose { points, score, bbox: [bx0, by0, bx1 - bx0, by1 - by0] }))
    }
}

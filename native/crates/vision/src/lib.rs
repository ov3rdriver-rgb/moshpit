//! Vision models for effects (N5): what the Electron app's host/vision.ts gets from MediaPipe Tasks, in pure Rust
//! with no ML runtime. Face meshes (478 points) and face boxes come from EffectCraft's MediaPipe Face Landmarker
//! (`effectcraft-segment`: BlazeFace short range and Face Mesh V2 from `face_landmarker.task`); the multiclass
//! selfie segmenter (`selfie_multiclass_256x256.tflite`) runs on [`tflite`], EffectCraft's interpreter extended with
//! the operators it needs. Models load once, from the app's models folder; `tests/oracle` holds MediaPipe's own
//! results on the sample portrait (packages/engine/oracle/vision.oracle.ts) for the tests to match.

pub mod tflite;
pub mod detect;

use effectcraft_segment::face::Roi;
use effectcraft_segment::mediapipe::FaceLandmarker;
use engine::Frame;
use std::path::{Path, PathBuf};
use rayon::prelude::*;
use std::sync::{Arc, Mutex, OnceLock};

mod mesh;
pub use mesh::{EDGES, OVAL};

/// Segmentation classes (MediaPipe's multiclass selfie model), as SEG_CLASSES in the engine.
pub const SEG_CLASSES: [&str; 6] = ["background", "hair", "body skin", "face skin", "clothes", "others"];

/// A face: 478 points in frame pixels, the outline (the face oval, in order) and the points' box (x, y, w, h).
pub use engine::vision::FaceMesh;

pub struct Models {
    landmarker: FaceLandmarker,
    segmenter: tflite::Model,
    /// The segmenter on the GPU, where there is one (about 12 ms a run on a laptop RTX 3060, against 100 on its CPU).
    seg_gpu: Option<tflite::gpu::GpuModel>,
    /// Objects and bodies, when their models are installed (`efficientdet_lite0.tflite`, `pose_landmarker_lite.task`).
    detector: Option<detect::Detector>,
    landmarks: Option<detect::Landmarks>,
}

/// Where the models are: MOSHPIT_MODELS, else `models` next to the executable (a packaged app; in a macOS bundle
/// its Resources, in a Linux package `lib/app`), else the Electron app's resources in the repository
/// (development).
pub fn models_dir() -> Option<PathBuf> {
    let has = |d: &Path| d.join("face_landmarker.task").is_file();
    if let Some(d) = std::env::var_os("MOSHPIT_MODELS").map(PathBuf::from) {
        return Some(d);
    }
    let exe = std::env::current_exe().ok()?;
    for up in exe.ancestors().skip(1).take(6) {
        for d in [up.join("models"), up.join("Resources/models"), up.join("lib/app/models"), up.join("apps/desktop/resources/models")] {
            if has(&d) {
                return Some(d);
            }
        }
    }
    None
}

impl Models {
    pub fn load(dir: &Path) -> Result<Models, String> {
        let read = |f: &str| std::fs::read(dir.join(f)).map_err(|e| format!("{f}: {e} (run pnpm models)"));
        let landmarker = FaceLandmarker::from_task(&read("face_landmarker.task")?)?;
        let segmenter = tflite::Model::read(&read("selfie_multiclass_256x256.tflite")?)?;
        // The GPU unless MOSHPIT_VISION_GPU=off (or there's none: the CPU interpreter then).
        let seg_gpu = if std::env::var("MOSHPIT_VISION_GPU").is_ok_and(|v| v == "off") { None } else { tflite::gpu::GpuModel::new(&segmenter).ok() };
        let gpu = !std::env::var("MOSHPIT_VISION_GPU").is_ok_and(|v| v == "off");
        let detector = std::fs::read(dir.join("efficientdet_lite0.tflite")).ok().map(|b| tflite::Model::read(&b)).transpose()?.map(|m| detect::Detector::new(m, gpu));
        let landmarks = std::fs::read(dir.join("pose_landmarker_lite.task")).ok().map(|b| detect::Landmarks::from_task(&b)).transpose()?;
        Ok(Models { landmarker, segmenter, seg_gpu, detector, landmarks })
    }

    /// Where the segmenter runs: the GPU adapter's name, or "CPU".
    pub fn segmenter_device(&self) -> String {
        self.seg_gpu.as_ref().map_or_else(|| "CPU".into(), |g| g.adapter.clone())
    }

    /// The segmenter's class confidences (256×256×6) for its input, on the GPU when there is one.
    fn run_segmenter(&self, x: &[f32]) -> Result<Vec<f32>, String> {
        if let Some(g) = &self.seg_gpu {
            if let Ok(mut out) = g.run(x) {
                return Ok(out.swap_remove(0));
            }
        }
        let mut out = self.segmenter.run(&[x])?;
        if out.is_empty() {
            return Err("segmenter: no output".into());
        }
        Ok(out.swap_remove(0))
    }

    /// Faces in a frame (up to four), as host/vision.ts: landmarks on the frame sampled to at most 640 px.
    pub fn faces(&self, f: &Frame) -> Result<Vec<FaceMesh>, String> {
        let (rgb, w, h, up) = shrink(f, 640);
        let whole = Roi { center: [w as f32 / 2.0, h as f32 / 2.0], size: w.max(h) as f32, angle: 0.0 };
        let mut out = vec![];
        for d in self.landmarker.detect(&rgb, w, h, &whole)?.into_iter().take(4) {
            let roi = roi_of(d.bbox, d.keypoints[0], d.keypoints[1]);
            let face = self.landmarker.mesh(&rgb, w, h, &roi)?;
            if face.score < 0.5 {
                continue;
            }
            // Normalised to the sampled frame, then the frame's own size (as MediaPipe's normalised landmarks).
            let (sx, sy) = (f.width as f64 / w as f64, f.height as f64 / h as f64);
            let _ = up;
            let points: Vec<[f64; 2]> = face.points.iter().map(|p| [p[0] as f64 * sx, p[1] as f64 * sy]).collect();
            out.push(mesh_of(points));
        }
        Ok(out)
    }

    /// Face boxes from the detector alone (x, y, w, h), on the frame sampled to at most 320 px.
    pub fn face_boxes(&self, f: &Frame) -> Result<Vec<[f64; 4]>, String> {
        let (rgb, w, h, up) = shrink(f, 320);
        let whole = Roi { center: [w as f32 / 2.0, h as f32 / 2.0], size: w.max(h) as f32, angle: 0.0 };
        let up = up as f64;
        Ok(self.landmarker.detect(&rgb, w, h, &whole)?.into_iter().map(|d| [d.bbox[0] as f64 * up, d.bbox[1] as f64 * up, (d.bbox[2] - d.bbox[0]) as f64 * up, (d.bbox[3] - d.bbox[1]) as f64 * up]).collect())
    }

    /// Objects (most confident first, down to 0.1), when the detector is installed.
    pub fn objects(&self, f: &Frame) -> Option<Result<Vec<engine::vision::Object>, String>> {
        self.detector.as_ref().map(|d| d.objects(f, 0.1))
    }

    /// Bodies (up to four) in people's boxes (x, y, w, h), where the pose model is at least `need` sure of one,
    /// when it is installed.
    pub fn poses(&self, f: &Frame, people: &[[f64; 4]], need: f64) -> Option<Result<Vec<engine::vision::Pose>, String>> {
        let lm = self.landmarks.as_ref()?;
        Some(people.iter().take(4).map(|b| lm.pose(f, *b, need)).filter_map(Result::transpose).collect())
    }

    /// The class of every pixel (an index into [`SEG_CLASSES`]), at the frame's size.
    pub fn segment(&self, f: &Frame) -> Result<Vec<u8>, String> {
        const N: usize = 256;
        // The frame stretched to 256×256 (bilinear, sampled at pixel corners as MediaPipe's CPU image-to-tensor does:
        // the half-pixel-centred version agrees on 98% of pixels, this one on 99.3%), RGB −1…1.
        let mut x = vec![0f32; N * N * 3];
        for y in 0..N {
            for xx in 0..N {
                let (fx, fy) = (xx as f64 * f.width as f64 / N as f64, y as f64 * f.height as f64 / N as f64);
                let px = sample(f, fx, fy);
                x[(y * N + xx) * 3..][..3].copy_from_slice(&[px[0] / 127.5 - 1.0, px[1] / 127.5 - 1.0, px[2] / 127.5 - 1.0]);
            }
        }
        let conf = &self.run_segmenter(&x)?;
        // Confidences resized to the frame (bilinear), then the most likely class: each output row interpolates its
        // two source rows once, then each pixel its two columns; rows across the threads.
        let (w, h) = (f.width, f.height);
        let tap = |i: usize, n: usize| {
            let p = ((i as f64 + 0.5) * N as f64 / n as f64 - 0.5).clamp(0.0, (N - 1) as f64);
            let i0 = p.floor() as usize;
            (i0, (i0 + 1).min(N - 1), (p - i0 as f64) as f32)
        };
        let cols: Vec<(usize, usize, f32)> = (0..w).map(|x| tap(x, w)).collect();
        let mut mask = vec![0u8; w * h];
        mask.par_chunks_mut(w.max(1)).enumerate().for_each(|(y, row)| {
            let (y0, y1, dy) = tap(y, h);
            let mut line = vec![0f32; N * 6];
            for (i, v) in line.iter_mut().enumerate() {
                *v = conf[y0 * N * 6 + i] * (1.0 - dy) + conf[y1 * N * 6 + i] * dy;
            }
            for (x, m) in row.iter_mut().enumerate() {
                let (x0, x1, dx) = cols[x];
                let (a, b) = (&line[x0 * 6..x0 * 6 + 6], &line[x1 * 6..x1 * 6 + 6]);
                let (mut best, mut bv) = (0u8, f32::NEG_INFINITY);
                for c in 0..6 {
                    let v = a[c] * (1.0 - dx) + b[c] * dx;
                    if v > bv {
                        (best, bv) = (c as u8, v);
                    }
                }
                *m = best;
            }
        });
        Ok(mask)
    }
}

/// A frame's RGB at a fractional position (bilinear, edges clamped), 0–255.
fn sample(f: &Frame, x: f64, y: f64) -> [f32; 3] {
    let (w, h) = (f.width as isize, f.height as isize);
    let (x0, y0) = (x.floor(), y.floor());
    let (dx, dy) = ((x - x0) as f32, (y - y0) as f32);
    let px = |xx: isize, yy: isize| {
        let i = ((yy.clamp(0, h - 1) * w + xx.clamp(0, w - 1)) * 4) as usize;
        [f.data[i] as f32, f.data[i + 1] as f32, f.data[i + 2] as f32]
    };
    let (x0, y0) = (x0 as isize, y0 as isize);
    let (a, b, c, d) = (px(x0, y0), px(x0 + 1, y0), px(x0, y0 + 1), px(x0 + 1, y0 + 1));
    std::array::from_fn(|k| (a[k] * (1.0 - dx) + b[k] * dx) * (1.0 - dy) + (c[k] * (1.0 - dx) + d[k] * dx) * dy)
}

/// The frame sampled down to at most `cap` px on the long side (nearest pixel, as host/vision.ts), as RGB 0–1, with
/// its size and the step.
fn shrink(f: &Frame, cap: usize) -> (Vec<[f32; 3]>, usize, usize, usize) {
    let step = f.width.max(f.height).div_ceil(cap).max(1);
    let (w, h) = ((f.width / step).max(1), (f.height / step).max(1));
    let mut out = Vec::with_capacity(w * h);
    for y in 0..h {
        for x in 0..w {
            let i = ((y * step) * f.width + x * step) * 4;
            out.push([f.data[i] as f32 / 255.0, f.data[i + 1] as f32 / 255.0, f.data[i + 2] as f32 / 255.0]);
        }
    }
    (out, w, h, step)
}

/// MediaPipe's crop for a face: the detector box grown to a square 1.5× its long side, turned so the eyes are level.
fn roi_of(bbox: [f32; 4], from: [f32; 2], to: [f32; 2]) -> Roi {
    Roi {
        center: [(bbox[0] + bbox[2]) / 2.0, (bbox[1] + bbox[3]) / 2.0],
        size: (bbox[2] - bbox[0]).max(bbox[3] - bbox[1]) * 1.5,
        angle: (to[1] - from[1]).atan2(to[0] - from[0]),
    }
}

fn mesh_of(points: Vec<[f64; 2]>) -> FaceMesh {
    let (mut x0, mut y0, mut x1, mut y1) = (f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
    for p in &points {
        (x0, y0, x1, y1) = (x0.min(p[0]), y0.min(p[1]), x1.max(p[0]), y1.max(p[1]));
    }
    let outline = OVAL.iter().filter_map(|&i| points.get(i).copied()).collect();
    FaceMesh { points, outline, bbox: [x0, y0, x1 - x0, y1 - y0] }
}

/// The box around everything the segmenter didn't call background, if that's at least 2% of the frame.
fn body_box(mask: &[u8], w: usize, h: usize) -> Option<[f64; 4]> {
    let (mut x0, mut y0, mut x1, mut y1, mut n) = (w, h, 0, 0, 0usize);
    for (i, &c) in mask.iter().enumerate() {
        if c != 0 {
            let (x, y) = (i % w, i / w);
            (x0, y0, x1, y1, n) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y), n + 1);
        }
    }
    (n * 50 >= w * h).then(|| [x0 as f64, y0 as f64, (x1 - x0 + 1) as f64, (y1 - y0 + 1) as f64])
}

/// A frame's fingerprint (util.ts ingerprint): its size and two hashes of up to 4096 sampled pixels.
pub fn fingerprint(f: &Frame) -> String {
    let n = f.width * f.height;
    let step = (n / 4096).max(1);
    let (mut h1, mut h2) = (2166136261u32, 5381u32);
    let mut i = 0;
    while i < n {
        let p = u32::from_le_bytes([f.data[i * 4], f.data[i * 4 + 1], f.data[i * 4 + 2], f.data[i * 4 + 3]]);
        h1 = (h1 ^ p).wrapping_mul(16777619);
        h2 = h2.wrapping_mul(33).wrapping_add(p);
        i += step;
    }
    format!("{}x{}:{h1:x}{h2:x}", f.width, f.height)
}

/// A small LRU of results by frame fingerprint.
struct Memo<T: Clone>(Mutex<std::collections::VecDeque<(String, T)>>);

impl<T: Clone> Memo<T> {
    fn new() -> Self {
        Memo(Mutex::new(Default::default()))
    }
    fn get(&self, key: &str, make: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
        {
            let mut m = self.0.lock().unwrap();
            if let Some(i) = m.iter().position(|(k, _)| k == key) {
                let e = m.remove(i).unwrap();
                let v = e.1.clone();
                m.push_back(e);
                return Ok(v);
            }
        }
        // Made outside the lock (a model run takes tens of milliseconds).
        let v = make()?;
        let mut m = self.0.lock().unwrap();
        m.push_back((key.to_string(), v.clone()));
        while m.len() > 32 {
            m.pop_front();
        }
        Ok(v)
    }
}

/// The engine's vision host over these models (host/vision.ts): results memoised by frame content.
pub struct Host {
    /// Loaded on first use (from the folder, for a lazy host).
    models: OnceLock<Result<Arc<Models>, String>>,
    dir: Option<PathBuf>,
    faces: Memo<Vec<FaceMesh>>,
    boxes: Memo<Vec<[f64; 4]>>,
    seg: Memo<Vec<u8>>,
    objects: Memo<Option<Vec<engine::vision::Object>>>,
    poses: Memo<Option<Vec<engine::vision::Pose>>>,
}

impl Host {
    pub fn new(models: Arc<Models>) -> Host {
        Host { models: OnceLock::from(Ok(models)), dir: None, faces: Memo::new(), boxes: Memo::new(), seg: Memo::new(), objects: Memo::new(), poses: Memo::new() }
    }
    /// A host that loads the models from dir the first time an effect asks.
    pub fn lazy(dir: PathBuf) -> Host {
        Host { models: OnceLock::new(), dir: Some(dir), faces: Memo::new(), boxes: Memo::new(), seg: Memo::new(), objects: Memo::new(), poses: Memo::new() }
    }
    fn models(&self) -> Result<&Models, String> {
        self.models
            .get_or_init(|| Models::load(self.dir.as_deref().ok_or("no models folder")?).map(Arc::new))
            .as_deref()
            .map_err(Clone::clone)
    }
}

impl engine::vision::Vision for Host {
    fn faces(&self, f: &Frame) -> Result<Vec<FaceMesh>, String> {
        self.faces.get(&fingerprint(f), || self.models()?.faces(f))
    }
    fn face_boxes(&self, f: &Frame) -> Option<Result<Vec<[f64; 4]>, String>> {
        Some(self.boxes.get(&fingerprint(f), || self.models()?.face_boxes(f)))
    }
    fn objects(&self, f: &Frame) -> Option<Result<Vec<engine::vision::Object>, String>> {
        self.objects.get(&fingerprint(f), || self.models()?.objects(f).transpose()).transpose()
    }
    fn poses(&self, f: &Frame) -> Option<Result<Vec<engine::vision::Pose>, String>> {
        // People: the detector's, else (a drawn figure, a silhouette) where the segmenter sees a body, else the whole
        // frame (a body that fills it). A guessed box needs the pose model to be much surer.
        let objects = match self.objects(f)? {
            Ok(o) => o,
            Err(e) => return Some(Err(e)),
        };
        self.poses
            .get(&fingerprint(f), || {
                let mut people: Vec<[f64; 4]> = objects.iter().filter(|o| o.class == 0 && o.score >= 0.3).map(|o| o.bbox).collect();
                let mut need = 0.5;
                if people.is_empty() {
                    people.push(body_box(&self.segment(f)?, f.width, f.height).unwrap_or([0.0, 0.0, f.width as f64, f.height as f64]));
                    need = 0.99;
                }
                self.models()?.poses(f, &people, need).transpose()
            })
            .transpose()
    }
    fn mesh_edges(&self) -> &[[usize; 2]] {
        &EDGES
    }
    fn segment(&self, f: &Frame) -> Result<Vec<u8>, String> {
        self.seg.get(&fingerprint(f), || self.models()?.segment(f))
    }
}

/// Install the models as the engine's vision when they're there (they load the first time an effect asks), unless
/// MOSHPIT_VISION=off. The error says why not: effects keep their classic finders.
pub fn install() -> Result<(), String> {
    // Off for renders that must match the TypeScript engine without vision (the CLI's parity tests).
    if std::env::var("MOSHPIT_VISION").is_ok_and(|v| v == "off") {
        return Err("vision is off (MOSHPIT_VISION=off)".into());
    }
    let dir = models_dir().ok_or("the vision models aren't installed (pnpm models, or set MOSHPIT_MODELS)")?;
    engine::vision::set(Some(Arc::new(Host::lazy(dir))));
    Ok(())
}

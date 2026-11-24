//! Vision models a host can run (types.ts `Vision`): face meshes, face boxes and segmentation. The process installs
//! one ([`set`]; the app and the CLI install `crates/vision`'s); without one, effects fall back to their classic
//! finders, as the TypeScript engine does without `raster.vision`. Tests never install one, so parity renders keep
//! the classic paths.

use crate::frame::Frame;
use std::sync::{Arc, OnceLock, RwLock};

/// Segmentation classes (MediaPipe's multiclass selfie model).
pub const SEG_CLASSES: [&str; 6] = ["background", "hair", "body skin", "face skin", "clothes", "others"];

/// A face: its mesh points (frame pixels), its outline in order, and the points' box (x, y, w, h).
#[derive(Clone, Debug, PartialEq)]
pub struct FaceMesh {
    pub points: Vec<[f64; 2]>,
    pub outline: Vec<[f64; 2]>,
    pub bbox: [f64; 4],
}

/// The object detector's classes (COCO, by the model's class index; "???" are unused slots).
pub const OBJECT_CLASSES: [&str; 90] = [
    "person", "bicycle", "car", "motorcycle", "airplane", "bus", "train", "truck", "boat", "traffic light", "fire hydrant", "???", "stop sign",
    "parking meter", "bench", "bird", "cat", "dog", "horse", "sheep", "cow", "elephant", "bear", "zebra", "giraffe", "???", "backpack", "umbrella",
    "???", "???", "handbag", "tie", "suitcase", "frisbee", "skis", "snowboard", "sports ball", "kite", "baseball bat", "baseball glove",
    "skateboard", "surfboard", "tennis racket", "bottle", "???", "wine glass", "cup", "fork", "knife", "spoon", "bowl", "banana", "apple",
    "sandwich", "orange", "broccoli", "carrot", "hot dog", "pizza", "donut", "cake", "chair", "couch", "potted plant", "bed", "???",
    "dining table", "???", "???", "toilet", "???", "tv", "laptop", "mouse", "remote", "keyboard", "cell phone", "microwave", "oven", "toaster",
    "sink", "refrigerator", "???", "book", "clock", "vase", "scissors", "teddy bear", "hair drier", "toothbrush",
];

/// An object: its class (an index into [`OBJECT_CLASSES`]), the detector's confidence (0–1) and its box (x, y, w, h).
#[derive(Clone, Debug, PartialEq)]
pub struct Object {
    pub class: usize,
    pub score: f64,
    pub bbox: [f64; 4],
}

/// A body: 33 points (MediaPipe's pose landmarks: x, y in frame pixels and how visible, 0–1), how sure the model
/// is that a body is there, and the visible points' box.
#[derive(Clone, Debug, PartialEq)]
pub struct Pose {
    pub points: Vec<[f64; 3]>,
    pub score: f64,
    pub bbox: [f64; 4],
}

/// The skeleton: which pose points join (MediaPipe's pose connections).
pub const POSE_EDGES: [[usize; 2]; 35] = [
    [0, 1], [1, 2], [2, 3], [3, 7], [0, 4], [4, 5], [5, 6], [6, 8], [9, 10], [11, 12], [11, 13], [13, 15], [15, 17], [15, 19], [15, 21], [17, 19],
    [12, 14], [14, 16], [16, 18], [16, 20], [16, 22], [18, 20], [11, 23], [12, 24], [23, 24], [23, 25], [24, 26], [25, 27], [26, 28], [27, 29],
    [28, 30], [29, 31], [30, 32], [27, 31], [28, 32],
];

pub trait Vision: Send + Sync {
    /// Objects (up to 25, most confident first, down to a confidence of 0.1), when the host has a detector.
    fn objects(&self, _f: &Frame) -> Option<Result<Vec<Object>, String>> {
        None
    }
    /// Bodies (up to four), when the host has a pose model.
    fn poses(&self, _f: &Frame) -> Option<Result<Vec<Pose>, String>> {
        None
    }
    fn faces(&self, f: &Frame) -> Result<Vec<FaceMesh>, String>;
    /// Face boxes from the (much cheaper) detector, when the host has one.
    fn face_boxes(&self, _f: &Frame) -> Option<Result<Vec<[f64; 4]>, String>> {
        None
    }
    /// The mesh's edges (pairs of point indices), the same for every face.
    fn mesh_edges(&self) -> &[[usize; 2]];
    /// One byte per pixel: the index into [`SEG_CLASSES`], at the frame's size.
    fn segment(&self, f: &Frame) -> Result<Vec<u8>, String>;
}

fn slot() -> &'static RwLock<Option<Arc<dyn Vision>>> {
    static V: OnceLock<RwLock<Option<Arc<dyn Vision>>>> = OnceLock::new();
    V.get_or_init(Default::default)
}

/// Install (or remove) the process's vision models.
pub fn set(v: Option<Arc<dyn Vision>>) {
    *slot().write().unwrap() = v;
}

/// The process's vision models, if any.
pub fn get() -> Option<Arc<dyn Vision>> {
    slot().read().unwrap().clone()
}

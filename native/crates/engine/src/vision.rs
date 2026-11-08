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

pub trait Vision: Send + Sync {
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

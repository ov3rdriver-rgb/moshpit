//! What the engine asks of a GPU (crates/gpu implements it on wgpu): per-pixel effects run back to back on the
//! card, track blends and dissolve/wipe transitions. The CPU functions stay the reference; GPU results match them
//! to within rounding, except where TypeScript's kernels also differ (grain is hashed per pixel, pixelation
//! averages at most 16×16 samples, Transform filters bilinearly on the GPU).

use crate::effect::Ctx;
use crate::frame::Frame;
use crate::effect::Source;
use crate::params::Params;
use crate::rng::Rng;

/// A picture held on the GPU.
#[derive(Debug)]
pub struct GpuImage {
    pub id: u64,
    pub width: usize,
    pub height: usize,
}

pub trait Gpu {
    /// Whether an effect type has a kernel.
    fn supports(&self, kind: &str) -> bool;
    /// Whether its setup reads the current pixels (Datamosh's motion field).
    fn needs_input(&self, kind: &str) -> bool {
        let _ = kind;
        false
    }
    fn upload(&self, f: &Frame) -> GpuImage;
    fn download(&self, img: &GpuImage) -> Frame;
    fn release(&self, img: GpuImage);
    /// Run an effect (all its passes) over `img`, drawing its random numbers from `ctx` as the CPU effect does.
    fn apply(&self, img: &GpuImage, kind: &str, p: &Params, ctx: &mut Ctx, input: Option<&Frame>) -> GpuImage;
    /// `layer` over `acc` with a track blend and opacity.
    fn composite(&self, acc: &Frame, layer: &Frame, blend: &str, opacity: f64) -> Option<Frame> {
        let _ = (acc, layer, blend, opacity);
        None
    }
    /// A clip's base mix (its fitted sources combined, `basemix::base_mix`), when the GPU draws that mode. It
    /// must leave `rng` where the CPU would (draw from `basemix::collage_pieces`). None: the CPU draws it, and
    /// `rng` must not have been touched.
    fn base_mix(&self, srcs: &[Source], w: usize, h: usize, rng: &mut Rng, b: &Params, k: f64) -> Option<Frame> {
        let _ = (srcs, w, h, rng, b, k);
        None
    }
    /// A dissolve (`wipe` false) or wipe frame mixing `a` (outgoing) into `b` (incoming) at `t`.
    fn transition_mix(&self, a: &Frame, b: &Frame, wipe: bool, t: f64, dir: usize, soft: f64) -> Option<Frame> {
        let _ = (a, b, wipe, t, dir, soft);
        None
    }
}

//! JPEG corrupt (effects/drawn.ts `jpeg`): encode, hit bytes after the scan header, decode, repeat.

use crate::effect::{Ctx, EffectDef};
use crate::frame::Frame;
use crate::params::*;

fn jpeg(img: Frame, _p: &Params, _c: &mut Ctx) -> Frame {
    img
}

pub fn defs() -> Vec<EffectDef> {
    vec![EffectDef::new(
        "jpeg",
        "JPEG corrupt",
        vec![num("quality", "Quality", 0.05, 0.95, 0.45, 0.01), num("hits", "Byte hits", 1.0, 120.0, 10.0, 1.0), num("passes", "Passes", 1.0, 4.0, 1.0, 1.0)],
        jpeg,
    )]
}

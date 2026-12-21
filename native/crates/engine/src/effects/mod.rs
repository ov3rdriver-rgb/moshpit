//! Every effect, in the TypeScript registry's order (registry.ts EFFECT_LIST): the prototype's fifteen, the
//! motion and time effects, then the glitch and look sets.

pub mod blobs;
pub mod crt;
pub mod drawn;
pub mod glitch;
pub mod glitchmap;
pub mod glyphs;
pub mod jpeg;
pub mod look;
pub mod modes;
pub mod motion;
pub mod pixel;
pub mod sort;
pub mod subject;
pub mod time;
pub mod track;

use crate::effect::EffectDef;
use std::sync::OnceLock;

pub fn effects() -> &'static [EffectDef] {
    static E: OnceLock<Vec<EffectDef>> = OnceLock::new();
    E.get_or_init(|| {
        let mut by: Vec<EffectDef> = Vec::new();
        by.extend(subject::defs());
        by.extend(drawn::defs_tracker_labels());
        by.extend(pixel::defs());
        by.extend(jpeg::defs());
        by.extend(drawn::defs_echo());
        by.extend(pixel::defs_tail());
        by.extend(motion::defs());
        by.extend(time::defs());
        by.extend(track::defs());
        by.extend(glitch::defs());
        by.extend(glyphs::defs());
        by.extend(sort::defs());
        by.extend(look::defs());
        by.extend(modes::defs());
        by.extend(blobs::defs());
        by.extend(glitchmap::defs());
        by.extend(crt::defs());
        by.push(crate::mask::def());
        let order = [
            "cutout", "quad", "drag", "tracker", "labels", "face", "datamosh", "jpeg", "pixelsort", "rgb", "slices", "mirror", "echo", "crush", "noise",
            "transform", "wave", "feedback", "bleed", "stutter", "slitscan", "flowsort", "vectors", "track", "lens", "splitter", "smear", "stretch", "melt",
            "shake", "glitch", "strobe", "ascii", "color", "glow", "blur", "solarize", "duotone", "dither", "edges",
            // Native only (modes.rs), after TypeScript's.
            "droste", "shatter", "halftone", "threshold", "vhs", "coral", "tiles", "twist", "flyeye", "wrap3d", "blobs", "glitchmap", "crt", "mask",
        ];
        let mut out = Vec::with_capacity(order.len());
        for k in order {
            let i = by.iter().position(|e| e.kind == k).unwrap_or_else(|| panic!("effect {k} missing"));
            out.push(by.swap_remove(i));
        }
        assert!(by.is_empty(), "effects not in the order list");
        out
    })
}

/// Effects changed on purpose since the native app took over (DECISIONS.md): the TypeScript references that use
/// them no longer apply (the Tracking overlay lost its blob mode to the Blob tracker; ASCII became Glyphs; Pixel
/// sort was rebuilt).
pub const CHANGED: [&str; 4] = ["tracker", "ascii", "pixelsort", "bleed"];

/// Whether stored JSON (a preset, a still, a project) uses an effect changed on purpose.
pub fn uses_changed(json: &str) -> bool {
    CHANGED.iter().any(|k| json.contains(&format!("\"{k}\"")))
}

/// The effects only the native engine has, in the order they follow TypeScript's.
pub const NATIVE: [&str; 14] = ["droste", "shatter", "halftone", "threshold", "vhs", "coral", "tiles", "twist", "flyeye", "wrap3d", "blobs", "glitchmap", "crt", "mask"];

/// The effects the TypeScript engine has too (the parity and schema oracles compare these).
pub fn typescript_effects() -> &'static [EffectDef] {
    let e = effects();
    &e[..e.len() - NATIVE.len()]
}

/// An effect only the native engine has.
pub fn native_only(kind: &str) -> bool {
    NATIVE.contains(&kind)
}

pub fn effect(kind: &str) -> Option<&'static EffectDef> {
    effects().iter().find(|e| e.kind == kind)
}

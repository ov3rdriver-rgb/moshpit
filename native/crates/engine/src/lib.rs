//! The engine (L1): frames, the 40 effects and the base mixes on the CPU, and the still pipeline. A port of
//! packages/engine, which stays the reference: the parity tests render its outputs again here.

pub mod basemix;
pub mod canvas;
pub mod compare;
pub mod timing;
pub mod effect;
pub mod effects;
pub mod fonts;
pub mod frame;
pub mod generators;
pub mod hud;
pub mod gpu;
pub mod io;
pub mod jpeg;
pub mod mask;
pub mod params;
pub mod pipeline;
pub mod rng;
pub mod still;
pub mod util;
pub mod vision;

pub use effect::{Ctx, EffectDef, Source};
pub use effects::{effect, effects};
pub use frame::Frame;
pub use pipeline::{flatten, frame_size, render_still, run_chain};
pub use still::{Still, apply_recipe, import_preset_v1};

/// What the model crate asks of the engine when loading a project: which effects exist, and their params.
pub struct Schemas;

impl model::Resolver for Schemas {
    fn knows(&self, t: &str) -> bool {
        effect(t).is_some()
    }
    fn effect_params(&self, t: &str, v: &model::Obj) -> model::Obj {
        // An effect's mask settings sit beside its own, and stay.
        effect(t)
            .map(|d| {
                let mut o = params::resolve(&d.params, v);
                o.extend(mask::stored(v));
                o
            })
            .unwrap_or_else(|| v.clone())
    }
    fn base_params(&self, v: &model::Obj) -> model::Obj {
        params::resolve(basemix::base_params(), v)
    }
    fn upgrade(&self, t: &str, v: &model::Obj) -> Option<(String, model::Obj)> {
        effects::blobs::upgrade(t, v).or_else(|| effects::glyphs::upgrade(t, v)).or_else(|| effects::sort::upgrade(t, v))
    }
}

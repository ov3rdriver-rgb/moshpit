//! Modulation (L2): the timeline model as the renderer reads it, and everything that changes a comp over time:
//! automation curves, audio followers, LFO animators, macros, musical and per-loop seed modes, and triggers.
//! A port of packages/engine's automation.ts, lfo.ts and triggers.ts.

pub mod automation;
pub mod lfo;
pub mod look;
pub mod sampler;
pub mod triggers;
pub mod types;

pub use automation::{SourceLib, apply_automation, generator_at, motion_at};
pub use sampler::{FeatureData, FeatureSampler, FileSampler, Hit};
pub use types::*;

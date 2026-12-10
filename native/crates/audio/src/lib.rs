//! Audio (L2): offline analysis of songs and stems for audio-driven automation, onset seeds and triggers, and
//! the clock playback follows. A port of packages/media's audio.ts analysis.

pub mod analysis;
pub mod cache;
pub mod click;
pub mod clock;
pub mod input;

pub use analysis::{Analysis, Transient, analyze, peaks};

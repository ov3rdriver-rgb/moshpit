//! What an effect is: a param schema and a pure function of (frame, params, context), as EffectDef in params.ts.

use crate::canvas::Canvas;
use crate::frame::Frame;
use crate::params::{Params, Schema};
use crate::rng::Rng;

/// A clip source, fitted to the frame: its pixels, and the same as a canvas for effects that draw it.
#[derive(Clone)]
pub struct Source {
    pub frame: Frame,
    pub canvas: Canvas,
}

impl Source {
    pub fn new(frame: Frame) -> Source {
        let canvas = Canvas::from_frame(&frame);
        Source { frame, canvas }
    }
}

/// Earlier frames for temporal effects: `n` frames back (1 is the previous frame), or None before the clip starts.
pub type FrameAt<'a> = &'a dyn Fn(usize) -> Option<Frame>;

pub struct Ctx<'a> {
    pub rng: Rng,
    /// longSide / 1024: the scale for size params.
    pub k: f64,
    pub sources: &'a [Source],
    /// The frame index seed modes count from.
    pub frame: f64,
    /// Temporal effects only: this effect's input `n` frames ago.
    pub history: Option<FrameAt<'a>>,
    /// Temporal effects only: this effect's own output `n` frames ago, when already rendered.
    pub previous: Option<FrameAt<'a>>,
    /// Short status text shown under the effect (e.g. "2 faces").
    pub note: Option<String>,
}

impl Ctx<'_> {
    pub fn rng(&mut self) -> f64 {
        self.rng.next()
    }
    pub fn note(&mut self, m: impl Into<String>) {
        self.note = Some(m.into());
    }
    pub fn history(&self, n: usize) -> Option<Frame> {
        self.history.and_then(|h| h(n))
    }
    pub fn previous(&self, n: usize) -> Option<Frame> {
        self.previous.and_then(|h| h(n))
    }
}

pub type RunFn = fn(Frame, &Params, &mut Ctx) -> Frame;

pub struct EffectDef {
    pub kind: &'static str,
    pub label: &'static str,
    pub params: Schema,
    /// Reads earlier frames (ctx.history).
    pub temporal: bool,
    /// Carries on from its own previous output (ctx.previous).
    pub carries: bool,
    /// The most frames back it ever reads.
    pub max_history: Option<u32>,
    pub run: RunFn,
}

impl EffectDef {
    pub fn new(kind: &'static str, label: &'static str, params: Schema, run: RunFn) -> EffectDef {
        EffectDef { kind, label, params, temporal: false, carries: false, max_history: None, run }
    }
    pub fn temporal(mut self, max_history: u32) -> EffectDef {
        self.temporal = true;
        self.max_history = Some(max_history);
        self
    }
    pub fn carries(mut self) -> EffectDef {
        self.carries = true;
        self
    }
}

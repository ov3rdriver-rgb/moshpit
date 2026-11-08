//! timing.ts: tempo maths, bar.beat labels, grid lines, snapping and tap tempo.

use crate::js::*;
use serde_json::Value;

/// Frames per beat at a tempo (`{bpm, offset, beatsPerBar}`).
pub fn frames_per_beat(tempo: &Value, fps: f64) -> f64 {
    fps * 60.0 / f(tempo, "bpm")
}

/// The beat number (fractional) at a frame; beat 0 is the first downbeat at `offset`.
pub fn beat_at(tempo: &Value, fps: f64, frame: f64) -> f64 {
    (frame - f(tempo, "offset") * fps) / frames_per_beat(tempo, fps)
}

/// The frame of a beat number.
pub fn frame_of_beat(tempo: &Value, fps: f64, beat: f64) -> f64 {
    f(tempo, "offset") * fps + beat * frames_per_beat(tempo, fps)
}

/// The bar.beat label (1-based) for a frame.
pub fn bar_beat(tempo: &Value, fps: f64, frame: f64) -> String {
    let b = (beat_at(tempo, fps, frame) + 1e-6).floor();
    let per = f(tempo, "beatsPerBar");
    let bar = (b / per).floor();
    format!("{}.{}", tn(bar + 1.0), tn(b - bar * per + 1.0))
}

/// Beat (or bar) line frames within [from, to), rounded to whole frames: (frame, beat).
pub fn grid_lines(tempo: &Value, fps: f64, from: f64, to: f64, bars: bool) -> Vec<(f64, f64)> {
    let step = if bars { f(tempo, "beatsPerBar") } else { 1.0 };
    let mut b = (beat_at(tempo, fps, from) / step).ceil() * step;
    let mut out = vec![];
    loop {
        let fr = round(frame_of_beat(tempo, fps, b));
        if !(fr < to) {
            break;
        }
        if fr >= from {
            out.push((fr, b));
        }
        if out.len() > 10000 {
            break;
        }
        b += step;
    }
    out
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum SnapMode {
    Off,
    Frames,
    Beats,
    Bars,
}

pub struct Snap<'a> {
    pub mode: SnapMode,
    pub fps: f64,
    pub frames: f64,
    pub tempo: &'a Value,
    pub markers: &'a [f64],
    pub playhead: f64,
    /// Clip edges to snap to.
    pub edges: &'a [f64],
    /// How far (frames) a snap reaches.
    pub tolerance: f64,
}

/// Snap a frame: markers, clip edges and the playhead attract within the tolerance; in beat or bar mode the
/// grid does too. The nearest target wins.
pub fn snap(frame: f64, o: &Snap) -> f64 {
    let fr = round(frame);
    if o.mode == SnapMode::Off {
        return fr;
    }
    let (mut best, mut dist) = (fr, f64::INFINITY);
    if matches!(o.mode, SnapMode::Beats | SnapMode::Bars) {
        let step = if o.mode == SnapMode::Bars { f(o.tempo, "beatsPerBar") } else { 1.0 };
        let b = beat_at(o.tempo, o.fps, frame) / step;
        for n in [b.floor(), b.ceil()] {
            let g = round(frame_of_beat(o.tempo, o.fps, n * step));
            let d = (g - frame).abs();
            if d < dist {
                best = g;
                dist = d;
            }
        }
    }
    let targets = o.edges.iter().chain(o.markers).copied().chain([o.playhead, 0.0, o.frames]);
    for t in targets {
        let d = (t - frame).abs();
        if d <= o.tolerance && d < dist {
            best = t;
            dist = d;
        }
    }
    best
}

/// Tap tempo: BPM from tap times (ms), using the last few intervals. None until there are enough taps.
pub fn tap_tempo(times: &[f64]) -> Option<f64> {
    let recent = &times[times.len().saturating_sub(8)..];
    if recent.len() < 3 {
        return None;
    }
    let gaps: Vec<f64> = recent.windows(2).map(|w| w[1] - w[0]).collect();
    let avg = gaps.iter().sum::<f64>() / gaps.len() as f64;
    (avg > 0.0).then(|| round(60000.0 / avg * 10.0) / 10.0)
}

//! LFO animators (lfo.ts): a per-setting oscillator sweeping between min and max (0–1 of the setting's range)
//! at cycles per clip, beat, bar or second. A pure function of the frame and the seed.

use crate::types::{Lfo, Tempo};
use engine::rng::{Rng, hash_str};
use model::jsnum::to_js_string;
use std::f64::consts::PI;

/// Where an LFO's timing comes from: the frame within its clip, the clip's length, and comp time.
pub struct LfoTime<'a> {
    pub local: f64,
    pub length: f64,
    pub fps: f64,
    /// Comp frame, for tempo-synced rates.
    pub frame: f64,
    pub tempo: &'a Tempo,
}

fn rand(key: &str, n: f64) -> f64 {
    Rng::new(hash_str(&format!("{key}:{}", to_js_string(n)))).next()
}

/// Most recent step at or before `n` where the value changed (step/random with chance below 1).
fn last_change(key: &str, n: f64, chance: f64) -> f64 {
    if chance >= 1.0 {
        return n;
    }
    let ck = format!("{key}:c");
    let mut j = n;
    while j > n - 256.0 {
        if rand(&ck, j) < chance {
            return j;
        }
        j -= 1.0;
    }
    n - 256.0
}

fn wave(l: &Lfo, x: f64, frame: f64, key: &str) -> f64 {
    let n = x.floor();
    let f = x - n;
    match l.shape.as_str() {
        "sine" => 0.5 - 0.5 * (2.0 * PI * f).cos(),
        "triangle" => {
            if f < 0.5 {
                2.0 * f
            } else {
                2.0 - 2.0 * f
            }
        }
        "saw" => f,
        "ramp down" => 1.0 - f,
        "square" => {
            if f < 0.5 {
                0.0
            } else {
                1.0
            }
        }
        "step" => rand(key, last_change(key, n, l.chance)),
        "noise" => {
            let (a, b) = (rand(key, n), rand(key, n + 1.0));
            let s = f * f * (3.0 - 2.0 * f);
            a + (b - a) * s
        }
        "random" => rand(key, last_change(key, frame, l.chance)),
        // An unknown shape gives undefined in JavaScript, which makes the value NaN.
        _ => f64::NAN,
    }
}

fn cycles(l: &Lfo, t: &LfoTime) -> f64 {
    let seconds = t.frame / t.fps;
    let units = match l.sync.as_str() {
        "clip" => t.local / t.length.max(1.0),
        "second" => t.local / t.fps,
        s => ((seconds - t.tempo.offset) * t.tempo.bpm) / 60.0 / (if s == "bar" { t.tempo.beats_per_bar } else { 1.0 }),
    };
    l.phase + l.rate * units
}

/// The value (0–1 of the setting's range) an LFO gives at a time, or None outside its window. `key` makes the
/// random shapes differ per setting: seed, effect and param.
pub fn lfo_value(l: &Lfo, t: &LfoTime, key: &str) -> Option<f64> {
    let u = t.local / t.length.max(1.0);
    if u < l.from || (l.to < 1.0 && u >= l.to) {
        return None;
    }
    Some(l.min + (l.max - l.min) * wave(l, cycles(l, t), t.frame, key))
}

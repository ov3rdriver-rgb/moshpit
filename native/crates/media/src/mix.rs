//! A comp's audio mixdown for export (the Electron exporter's `mixdown` and ffmpeg filter graph): every audible
//! audio clip in the range, placed at its time, at its gain and fades (crossing with a linked picture's
//! transition), tape-style speed and reverse, summed without normalising and cut to the range.

use crate::{Library, RATE};
use modulate::{AudioClip, Comp, Timeline, Track};

/// The stretch of a file an audio clip plays over clip seconds [from, to) (project audio.ts `audioSpan`).
pub struct Span {
    pub start: f64,
    pub duration: f64,
    pub speed: f64,
    pub reverse: bool,
}

pub fn audio_span(clip: &AudioClip, file_seconds: f64, from: f64, to: f64) -> Option<Span> {
    let speed = clip.speed.filter(|s| *s > 0.0).unwrap_or(1.0);
    let lo = clip.in_.min(file_seconds).max(0.0);
    let (a, b) = if clip.reverse {
        ((file_seconds - to * speed).max(lo), file_seconds.min(file_seconds - from * speed))
    } else {
        (file_seconds.min(clip.in_ + from * speed), file_seconds.min(clip.in_ + to * speed))
    };
    (b - a > 1e-6).then_some(Span { start: a, duration: b - a, speed, reverse: clip.reverse })
}

/// The fades an audio clip plays with, in seconds, and how far it plays on past its end (project `audioFades`):
/// across a transition on its linked picture clip the sound crosses with the picture.
pub fn audio_fades(tl: &Timeline, c: &Comp, clip: &AudioClip) -> (f64, f64, f64) {
    let fps = c.fps;
    let f = |n: Option<f64>| n.unwrap_or(0.0).max(0.0).min(clip.length) / fps;
    let (mut fade_in, mut fade_out, mut tail) = (f(clip.fade_in), f(clip.fade_out), 0.0);
    let Some(link) = &clip.link else { return (fade_in, fade_out, tail) };
    for k in tl.comps.iter().flat_map(|c| c.tracks.iter().flat_map(|t| &t.clips)).filter(|k| k.link.as_ref() == Some(link)) {
        let Some(track) = c.tracks.iter().find(|t| t.clips.iter().any(|x| x.id == k.id)) else { continue };
        if k.disabled {
            continue;
        }
        if let Some(t) = &k.transition {
            if transition_target(track, k) && clip.start + clip.length == k.start + k.length {
                tail = t.length / fps;
                fade_out = tail;
            }
        }
        if let Some((_, t)) = track.transition_into(k) {
            if clip.start == k.start {
                fade_in = t.length / fps;
            }
        }
    }
    (fade_in, fade_out, tail)
}

/// A fade's gain `u` of the way through it (0 silent, 1 full), bent by `curve` (-1 to 1; 0 is a straight line):
/// above 0 it rises early and eases in to full, below 0 it stays quiet and rises late. u to the power 4^-curve.
pub fn fade_gain(u: f64, curve: f64) -> f64 {
    let u = u.clamp(0.0, 1.0);
    if curve == 0.0 { u } else { u.powf(4f64.powf(-curve.clamp(-1.0, 1.0))) }
}

fn transition_target(track: &Track, k: &modulate::Clip) -> bool {
    track.clips.iter().any(|x| x.id != k.id && !x.disabled && x.start == k.start + k.length)
}

/// The comp's sound over frames [from, to) at 48 kHz stereo.
pub fn mixdown(lib: &Library, tl: &Timeline, comp: &Comp, from: f64, to: f64) -> [Vec<f32>; 2] {
    let fps = comp.fps;
    let (r0, r1) = (from / fps, to / fps);
    let len = ((r1 - r0) * RATE as f64).round().max(0.0) as usize;
    let mut out = [vec![0f32; len], vec![0f32; len]];
    let solo = comp.audio.iter().any(|t| t.solo);
    for track in comp.audio.iter().filter(|t| !t.mute && (!solo || t.solo)) {
        for clip in &track.clips {
            let gain = track.gain * clip.gain;
            let Some(m) = tl.media(&clip.media) else { continue };
            let Some(path) = &m.path else { continue };
            let (fade_in, fade_out, tail) = audio_fades(tl, comp, clip);
            let (curve_in, curve_out) = (clip.fade_in_curve.unwrap_or(0.0), clip.fade_out_curve.unwrap_or(0.0));
            let (s0, s1) = (clip.start / fps, (clip.start + clip.length) / fps + tail);
            let (a, b) = (r0.max(s0), r1.min(s1));
            if b <= a {
                continue;
            }
            let file = m
                .audio
                .as_ref()
                .and_then(|x| x.get("duration"))
                .and_then(|d| d.as_f64())
                .or(m.video.as_ref().map(|v| v.duration))
                .unwrap_or(f64::INFINITY);
            let file = if file.is_finite() { file } else { lib.audio_duration(path) };
            let Some(span) = audio_span(clip, file, a - s0, b - s0) else { continue };
            let Ok(mut src) = lib.audio(path, span.start, span.duration) else { continue };
            if span.reverse {
                src.iter_mut().for_each(|c| c.reverse());
            }
            let n = (src[0].len() as f64 / span.speed).round() as usize;
            let at = js_round((a - r0) * 1000.0) as usize * (RATE as usize / 1000);
            let (offset, length) = (a - s0, s1 - s0);
            for j in 0..n {
                let o = at + j;
                if o >= len {
                    break;
                }
                let t = j as f64 / RATE as f64;
                let mut v = gain;
                if fade_in > 0.0 {
                    v *= fade_gain((t + offset) / fade_in, curve_in);
                }
                if fade_out > 0.0 {
                    v *= fade_gain((length - offset - t) / fade_out, curve_out);
                }
                // Tape-style speed: read the source at j·speed, linearly between samples.
                let p = j as f64 * span.speed;
                let (i0, fr) = (p.floor() as usize, (p - p.floor()) as f32);
                for ch in 0..2 {
                    let s = &src[ch];
                    let x0 = s.get(i0).copied().unwrap_or(0.0);
                    let x1 = s.get(i0 + 1).copied().unwrap_or(x0);
                    out[ch][o] += (x0 + (x1 - x0) * fr) * v as f32;
                }
            }
        }
    }
    out
}

fn js_round(v: f64) -> f64 {
    let r = v.floor();
    if v - r >= 0.5 { r + 1.0 } else { r }
}

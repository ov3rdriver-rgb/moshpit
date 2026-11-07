//! Media (L2): decoding through FilmCraft's codecs (MP4/MOV, Matroska and the rest, H.264, HEVC, ProRes, VP9,
//! AV1; AAC, MP3, FLAC, WAV…), the audio mixdown of a comp, and export: H.264 + AAC in MP4, ProRes 4444 with
//! alpha + PCM in MOV, PNG sequences. No ffmpeg.

pub mod export;
pub mod mix;
pub mod yuv;

use engine::Frame;
use engine::canvas::Canvas;
use filmcraft_media::{FrameRequest, SharedSource};
use filmcraft_time::Tick;
use std::collections::HashMap;
use std::path::Path;
use std::sync::Mutex;

/// Open media files by path, each opened once.
#[derive(Default)]
pub struct Library {
    sources: Mutex<HashMap<String, Result<SharedSource, String>>>,
}

impl Library {
    pub fn new() -> Library {
        Library::default()
    }

    pub fn open(&self, path: &str) -> Result<SharedSource, String> {
        if let Some(s) = self.sources.lock().unwrap().get(path) {
            return s.clone();
        }
        let s = filmcraft_media::open_path(Path::new(path), &filmcraft_codecs::openers()).map_err(|e| format!("{path}: {e}"));
        self.sources.lock().unwrap().insert(path.to_string(), s.clone());
        s
    }

    /// The video frame shown at `seconds` (the nearest frame, as ffmpeg's fps filter picks), as straight RGBA8
    /// scaled to w×h.
    pub fn video_frame(&self, path: &str, seconds: f64, w: usize, h: usize) -> Result<Frame, String> {
        let src = self.open(path)?;
        let info = src.info();
        let rate = info.video.as_ref().map(|v| v.frame_rate.num as f64 / v.frame_rate.den.max(1) as f64).filter(|r| *r > 0.0).unwrap_or(25.0);
        let t = (seconds + 0.5 / rate).max(0.0);
        let vf = src.video_frame(FrameRequest::full(Tick::from_seconds_f64(t))).map_err(|e| format!("{path}: {e}"))?;
        let f = Frame::from_data(vf.width as usize, vf.height as usize, vf.to_rgba8());
        Ok(if f.width == w && f.height == h { f } else { scale(&f, w, h) })
    }

    /// `seconds` of a file's sound from `start`, as 48 kHz stereo (mono doubled; silence past the end).
    pub fn audio(&self, path: &str, start: f64, seconds: f64) -> Result<[Vec<f32>; 2], String> {
        let src = self.open(path)?;
        let n = (seconds * RATE as f64).round().max(0.0) as usize;
        let from = (start * RATE as f64).round() as i64;
        let b = src.audio(from, n, RATE).map_err(|e| format!("{path}: {e}"))?;
        let mut l = b.channels.first().cloned().unwrap_or_default();
        let mut r = b.channels.get(1).cloned().unwrap_or_else(|| l.clone());
        l.resize(n, 0.0);
        r.resize(n, 0.0);
        Ok([l, r])
    }

    /// Seconds of sound a file has (0 when it has none).
    pub fn audio_duration(&self, path: &str) -> f64 {
        self.open(path).map(|s| if s.info().has_audio() { s.info().duration.seconds() } else { 0.0 }).unwrap_or(0.0)
    }
}

/// The mix and export sample rate.
pub const RATE: u32 = 48000;

/// Scale a frame to w×h (bilinear, as the canvas draws images).
pub fn scale(f: &Frame, w: usize, h: usize) -> Frame {
    let src = Canvas::from_frame(f);
    let mut c = Canvas::new(w, h);
    c.ctx().draw_image_sized(&src.pix, 0.0, 0.0, w as f64, h as f64);
    c.to_frame()
}

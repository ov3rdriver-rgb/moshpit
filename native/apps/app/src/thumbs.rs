//! Pictures of media for the bin and the timeline: a thumbnail of each item (an image, a generator, or a
//! video's frame at a time) and a waveform of each sound (peaks a hundred times a second). Made on a background
//! thread and kept by media hash, so the UI never waits on decoding.

use eframe::egui::{self, ColorImage, TextureHandle, TextureOptions};
use media::Library;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

/// The long side of a thumbnail, in pixels.
const SIZE: usize = 128;
/// Waveform peaks per second.
pub const PEAKS: f64 = 100.0;

enum Job {
    Picture { key: String, item: Value, seconds: f64 },
    Wave { key: String, path: String },
    Analysis { hash: String, path: String },
}

enum Made {
    Picture(String, Result<engine::Frame, String>),
    Wave(String, Result<Vec<f32>, String>),
    Analysis(String, Result<audio::Analysis, String>),
}

pub struct Thumbs {
    tx: Sender<Job>,
    rx: Receiver<Made>,
    pictures: HashMap<String, Option<TextureHandle>>,
    waves: HashMap<String, Option<Arc<Vec<f32>>>>,
    /// Analyses of sounds (tempo, key, beats, downbeats, transients) by media hash: made in the background the
    /// first time a sound is shown, as the Electron app analysed on import, and kept on disk.
    analyses: HashMap<String, Option<Arc<audio::Analysis>>>,
    asked: HashSet<String>,
}

pub(crate) fn picture(lib: &Library, m: &Value, seconds: f64) -> Result<engine::Frame, String> {
    let (w, h) = (m["width"].as_f64().unwrap_or(1.0).max(1.0), m["height"].as_f64().unwrap_or(1.0).max(1.0));
    let k = SIZE as f64 / w.max(h);
    let (tw, th) = (((w * k).round() as usize).max(1), ((h * k).round() as usize).max(1));
    if let Some(g) = m.get("generator").filter(|g| g.is_object()) {
        let params: model::Obj = serde_json::from_value(g["params"].clone()).unwrap_or_default();
        return Ok(engine::generators::draw_generator(g["type"].as_str().unwrap_or(""), &params, tw, th));
    }
    let path = m["path"].as_str().ok_or("no file")?;
    if m.get("video").is_some_and(|v| v.is_object()) {
        return lib.video_frame(path, seconds, tw, th);
    }
    let img = session::files::load_image(path)?;
    Ok(media::scale(&img, tw, th))
}

fn peaks(lib: &Library, path: &str) -> Result<Vec<f32>, String> {
    let rate = 8000u32;
    let pcm = lib.mono(path, rate)?;
    let per = (rate as f64 / PEAKS) as usize;
    Ok(pcm.chunks(per.max(1)).map(|c| c.iter().fold(0f32, |a, x| a.max(x.abs()))).collect())
}

/// Draw a waveform's peaks from `from` to `to` seconds across `r` (centred, mirrored).
pub fn draw_wave(p: &egui::Painter, r: egui::Rect, peaks: &[f32], from: f64, to: f64, color: egui::Color32) {
    let n = r.width().max(1.0) as usize;
    let mid = r.center().y;
    let half = r.height() * 0.45;
    for i in 0..n {
        let a = from + (to - from) * i as f64 / n as f64;
        let b = from + (to - from) * (i + 1) as f64 / n as f64;
        let (ia, ib) = ((a * PEAKS) as usize, ((b * PEAKS) as usize).max((a * PEAKS) as usize + 1));
        let v = peaks.get(ia..ib.min(peaks.len())).map_or(0.0, |s| s.iter().fold(0f32, |m, x| m.max(*x)));
        if v > 0.0 {
            let x = r.left() + i as f32 + 0.5;
            p.line_segment([egui::pos2(x, mid - v * half), egui::pos2(x, mid + v * half)], egui::Stroke::new(1.0, color));
        }
    }
}

impl Thumbs {
    pub fn new(lib: Arc<Library>, ctx: egui::Context) -> Thumbs {
        let (tx, jobs) = channel::<Job>();
        let (done, rx) = channel::<Made>();
        std::thread::spawn(move || {
            while let Ok(j) = jobs.recv() {
                let made = match j {
                    Job::Picture { key, item, seconds } => Made::Picture(key, picture(&lib, &item, seconds)),
                    Job::Wave { key, path } => Made::Wave(key, peaks(&lib, &path)),
                    Job::Analysis { hash, path } => Made::Analysis(hash.clone(), audio::cache::analysis_for(&lib, &path, &hash)),
                };
                if done.send(made).is_err() {
                    return;
                }
                ctx.request_repaint();
            }
        });
        Thumbs { tx, rx, pictures: HashMap::new(), waves: HashMap::new(), analyses: HashMap::new(), asked: HashSet::new() }
    }

    fn take(&mut self, ctx: &egui::Context) {
        while let Ok(m) = self.rx.try_recv() {
            match m {
                Made::Picture(key, r) => {
                    let tex = r.ok().map(|f| ctx.load_texture(format!("thumb:{key}"), ColorImage::from_rgba_unmultiplied([f.width, f.height], &f.data), TextureOptions::LINEAR));
                    self.pictures.insert(key, tex);
                }
                Made::Wave(key, r) => {
                    self.waves.insert(key, r.ok().map(Arc::new));
                }
                Made::Analysis(hash, r) => {
                    self.analyses.insert(hash, r.ok().map(Arc::new));
                }
            }
        }
    }

    /// A picture of a media item (`seconds` into a video; 0 for others), when it's ready.
    pub fn picture(&mut self, ctx: &egui::Context, m: &Value, seconds: f64) -> Option<TextureHandle> {
        self.take(ctx);
        let is_video = m.get("video").is_some_and(|v| v.is_object());
        let at = if is_video { (seconds * 2.0).round() / 2.0 } else { 0.0 };
        let key = format!("{}:{}:{at}", m["id"].as_str().unwrap_or(""), m["hash"].as_str().unwrap_or(""));
        if let Some(t) = self.pictures.get(&key) {
            return t.clone();
        }
        if m.get("audio").is_some_and(|a| a.is_object()) && !is_video {
            return None;
        }
        if self.asked.insert(key.clone()) {
            let _ = self.tx.send(Job::Picture { key, item: m.clone(), seconds: at });
        }
        None
    }

    /// A sound's analysis (an item with audio, or a video with sound), once it's made: kept on disk from before, or
    /// made now in the background.
    pub fn analysis(&mut self, ctx: &egui::Context, m: &Value) -> Option<Arc<audio::Analysis>> {
        self.take(ctx);
        let has_sound = m.get("audio").is_some_and(|a| a.is_object()) || m["video"]["hasAudio"] == true;
        let (hash, path) = (m["hash"].as_str()?.to_string(), m["path"].as_str()?);
        if !has_sound {
            return None;
        }
        if let Some(a) = self.analyses.get(&hash) {
            return a.clone();
        }
        if let Some(a) = audio::cache::cached(&hash) {
            let a = Arc::new(a);
            self.analyses.insert(hash, Some(a.clone()));
            return Some(a);
        }
        if self.asked.insert(format!("analysis:{hash}")) {
            let _ = self.tx.send(Job::Analysis { hash, path: path.to_string() });
        }
        None
    }

    /// "128 BPM · F minor" for an item with sound ("analysing…" while that runs).
    pub fn tempo(&mut self, ctx: &egui::Context, m: &Value) -> Option<String> {
        if m.get("audio").is_none_or(|a| !a.is_object()) && m["video"]["hasAudio"] != true {
            return None;
        }
        Some(match self.analysis(ctx, m) {
            Some(a) => {
                let mut t = format!("{:.0} BPM", a.tempo.bpm);
                if let Some(k) = a.key.as_ref().filter(|k| k.confidence >= 0.05) {
                    t += &format!(" · {}", k.name);
                }
                t
            }
            None => "analysing…".into(),
        })
    }

    /// Forget the analyses read (after a detection made new ones).
    pub fn forget_tempos(&mut self) {
        self.analyses.clear();
        self.asked.retain(|k| !k.starts_with("analysis:"));
    }
    /// The waveform of a media item with sound (peaks at PEAKS a second, 0-1), when it's ready.
    pub fn wave(&mut self, ctx: &egui::Context, m: &Value) -> Option<Arc<Vec<f32>>> {
        self.take(ctx);
        let path = m["path"].as_str()?;
        let key = format!("{}:{}", m["id"].as_str().unwrap_or(""), m["hash"].as_str().unwrap_or(""));
        if let Some(w) = self.waves.get(&key) {
            return w.clone();
        }
        if self.asked.insert(format!("wave:{key}")) {
            let _ = self.tx.send(Job::Wave { key, path: path.to_string() });
        }
        None
    }
}

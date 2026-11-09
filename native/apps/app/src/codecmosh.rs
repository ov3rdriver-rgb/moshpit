//! Codec mosh as a clip operation (moshes.ts): render a broken-codec version of a clip (its keyframes dropped) or
//! of the clip with the next one spliced into it (`media::mosh`), on a thread; when it's done the video goes in the
//! bin (origin "mosh", its pieces recorded) and into the clip, one undo step.

use crate::Snap;
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, channel};

pub struct Job {
    pub comp: String,
    pub clip: String,
    /// The clip spliced in (removed when it lands; the moshed clip covers both).
    pub next: Option<String>,
    pub name: String,
    pub out: String,
    /// What made it, for the media item: `[{media, in, duration}]`.
    pub pieces: Value,
    pub end: f64,
    done: Receiver<Result<(), String>>,
    progress: Arc<AtomicU32>,
}

/// A picture clip's first source when it's a video file: (media, in seconds).
fn video<'a>(s: &'a Snap, k: &Value) -> Option<(&'a Value, f64)> {
    let src = k["sources"].get(0)?;
    let m = s.media(src["media"].as_str()?)?;
    (m["video"].is_object() && m["path"].is_string()).then(|| (m, src["in"].as_f64().unwrap_or(0.0)))
}

/// The clip right after `clip` on its track, touching it, if its source is a video.
pub fn next_of(s: &Snap, clip: &str) -> Option<Value> {
    for t in s.comp["tracks"].as_array()? {
        let clips = t["clips"].as_array()?;
        if let Some(a) = clips.iter().find(|k| k["id"] == clip) {
            let end = a["start"].as_f64()? + a["length"].as_f64()?;
            return clips.iter().find(|k| k["start"].as_f64() == Some(end) && video(s, k).is_some()).cloned();
        }
    }
    None
}

/// Whether a clip can be codec moshed (its first source is a video).
pub fn can(s: &Snap, k: &Value) -> bool {
    video(s, k).is_some()
}

impl Job {
    pub fn start(s: &Snap, clip: &str, splice: bool, ctx: &eframe::egui::Context) -> Result<Job, String> {
        let a = s.comp["tracks"].as_array().into_iter().flatten().flat_map(|t| t["clips"].as_array().into_iter().flatten()).find(|k| k["id"] == clip).cloned().ok_or("That clip is gone.")?;
        let (ma, ina) = video(s, &a).ok_or("Codec mosh needs a clip whose source is a video.")?;
        let fps = s.comp["fps"].as_f64().unwrap_or(30.0);
        let b = if splice { Some(next_of(s, clip).ok_or("Codec mosh into next needs a video clip right after this one on the track.")?) } else { None };
        let len = |k: &Value| k["length"].as_f64().unwrap_or(1.0) / fps;
        let mut pieces = vec![(ma.clone(), ina, len(&a))];
        if let Some(b) = &b {
            let (mb, inb) = video(s, b).unwrap();
            pieces.push((mb.clone(), inb, len(b)));
        }
        let name = ma["name"].as_str().unwrap_or("clip").to_string();
        let dir = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir).join("moshpit-native").join("resamples");
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let safe: String = name.chars().map(|c| if c.is_alphanumeric() || c == '-' { c } else { '_' }).collect();
        let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis());
        let out = dir.join(format!("mosh-{safe}-{stamp:x}.mp4")).to_string_lossy().into_owned();
        let run: Vec<media::mosh::Piece> = pieces.iter().map(|(m, i, d)| media::mosh::Piece { path: m["path"].as_str().unwrap_or("").to_string(), start: *i, seconds: *d }).collect();
        let (tx, done) = channel();
        let progress = Arc::new(AtomicU32::new(0));
        let (p, o, c) = (progress.clone(), out.clone(), ctx.clone());
        std::thread::spawn(move || {
            let r = media::mosh::render(&run, fps, 1920, &o, &|f| {
                p.store((f * 1000.0) as u32, Ordering::Relaxed);
                c.request_repaint();
            });
            let _ = tx.send(r.map(|_| ()));
            c.request_repaint();
        });
        let end = a["start"].as_f64().unwrap_or(0.0) + a["length"].as_f64().unwrap_or(0.0) + b.as_ref().map_or(0.0, |b| b["length"].as_f64().unwrap_or(0.0));
        Ok(Job {
            comp: s.comp["id"].as_str().unwrap_or("").to_string(),
            clip: clip.to_string(),
            next: b.as_ref().and_then(|b| b["id"].as_str()).map(str::to_string),
            name,
            out,
            pieces: json!(pieces.iter().map(|(m, i, d)| json!({ "media": m["id"], "in": i, "duration": d })).collect::<Vec<_>>()),
            end,
            done,
            progress,
        })
    }

    /// The share done (0–1).
    pub fn progress(&self) -> f64 {
        self.progress.load(Ordering::Relaxed) as f64 / 1000.0
    }

    /// The render's outcome, once it has one.
    pub fn poll(&self) -> Option<Result<(), String>> {
        self.done.try_recv().ok()
    }
}

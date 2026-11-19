//! Media for a session: pixels for the timeline (images by path, video frames through FilmCraft's decoders), and
//! probing a file into a media item when it's imported.

use engine::Frame;
use engine::io::decode_png;
use media::Library;
use modulate::Media;
use serde_json::{Value, json};
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use timeline::Provider;

/// Read an image file into a frame: PNG and baseline JPEG through the engine's codecs (the renders the parity tests
/// pin), anything else the `image` crate reads (progressive JPEG, WebP, BMP, TIFF, a GIF's first frame).
pub fn load_image(path: &str) -> Result<Frame, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("reading {path}: {e}"))?;
    if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
        return decode_png(&bytes).map_err(|e| format!("{path}: {e}"));
    }
    if bytes.starts_with(&[0xff, 0xd8])
        && let Some(d) = engine::jpeg::decode(&bytes)
    {
        return Ok(Frame::from_data(d.width, d.height, d.rgba));
    }
    let img = image::load_from_memory(&bytes).map_err(|e| format!("{path}: {e}"))?.to_rgba8();
    Ok(Frame::from_data(img.width() as usize, img.height() as usize, img.into_raw()))
}

/// Pixels for the timeline.
pub struct Files {
    pub lib: Arc<Library>,
    pub images: RefCell<HashMap<String, Option<Frame>>>,
    pub errors: RefCell<Vec<String>>,
}

impl Files {
    pub fn new(lib: Arc<Library>) -> Files {
        Files { lib, images: RefCell::new(HashMap::new()), errors: RefCell::new(vec![]) }
    }
    /// Keep a problem to report (once).
    pub fn note(&self, e: String) {
        let mut v = self.errors.borrow_mut();
        if !v.contains(&e) {
            v.push(e);
        }
    }
}

impl Provider for Files {
    fn image(&self, m: &Media) -> Option<Frame> {
        let path = m.path.clone()?;
        if let Some(f) = self.images.borrow().get(&path) {
            return f.clone();
        }
        let f = load_image(&path).map_err(|e| self.note(e)).ok();
        self.images.borrow_mut().insert(path, f.clone());
        f
    }
    fn video(&self, m: &Media, index: i64, fps: f64, w: usize, h: usize) -> Option<Frame> {
        // A live camera: whatever it shows now, cover-fitted.
        if m.origin == "live" {
            // Its hash is "live:" and the camera's name (perform.ts addCamera).
            let label = m.hash.strip_prefix("live:").unwrap_or(&m.name);
            return match media::camera::frame(label) {
                Some(f) => Some(media::camera::cover(&f, w, h)),
                None => {
                    self.note(format!("{label} isn't connected."));
                    None
                }
            };
        }
        let path = m.path.as_deref()?;
        #[cfg(feature = "motion")]
        if motion::is_motion(path) {
            let m = MotionMedia(&self.lib);
            return match motion::frame_with(path, index as f64 / fps, w, h, &m) {
                Ok((f, problems)) => {
                    for e in problems {
                        self.note(e);
                    }
                    Some(f)
                }
                Err(e) => {
                    self.note(e);
                    None
                }
            };
        }
        self.lib.video_frame_ahead(path, index as f64 / fps, w, h).map_err(|e| self.note(e)).ok()
    }
}

/// Footage layers inside a motion-graphics project read through the same decoders as the timeline.
#[cfg(feature = "motion")]
pub struct MotionMedia<'a>(pub &'a Library);

#[cfg(feature = "motion")]
impl motion::Media for MotionMedia<'_> {
    fn video(&self, path: &str, seconds: f64, w: usize, h: usize) -> Result<Frame, String> {
        self.0.video_frame(path, seconds, w, h)
    }
    fn image(&self, path: &str) -> Result<Frame, String> {
        load_image(path)
    }
}

/// A file's hash for caches: its path, size and modification time (cheap, and changes when the file does).
fn file_hash(path: &str) -> String {
    let meta = std::fs::metadata(path).ok();
    let stamp = meta.as_ref().and_then(|m| m.modified().ok()).and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
    let size = meta.map_or(0, |m| m.len());
    format!("{:08x}{:08x}", engine::rng::hash_str(path), engine::rng::hash_str(&format!("{size}:{stamp}")))
}

const IMAGES: [&str; 8] = ["png", "jpg", "jpeg", "webp", "bmp", "tif", "tiff", "gif"];

/// Probe a file into a media item (an image, a video with or without sound, or audio), as the app imports it.
pub fn probe(lib: &Library, path: &str) -> Result<Value, String> {
    let abs = std::fs::canonicalize(path).map(|p| p.to_string_lossy().trim_start_matches(r"\\?\").to_string()).unwrap_or_else(|_| path.to_string());
    let name = Path::new(&abs).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let ext = Path::new(&abs).extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    let id = model::ids::uid("media");
    let hash = file_hash(&abs);
    // A GIF plays as a video when it can (through the ffmpeg proxy, as the Electron app reads GIFs); without an
    // ffmpeg it comes in as its first frame.
    if ext == "gif"
        && let Ok(src) = lib.open(&abs)
        && let Some(v) = &src.info().video
    {
        let duration = src.info().duration.seconds();
        let fps = v.frame_rate.num as f64 / v.frame_rate.den.max(1) as f64;
        let video = json!({ "fps": engine::params::num_value(fps), "duration": duration, "frames": (duration * fps).round() as i64, "hasAudio": false });
        return Ok(json!({ "id": id, "name": name, "hash": hash, "width": v.width, "height": v.height, "origin": "file", "path": abs, "video": video }));
    }
    if IMAGES.contains(&ext.as_str()) {
        let img = load_image(&abs)?;
        return Ok(json!({ "id": id, "name": name, "hash": hash, "width": img.width, "height": img.height, "origin": "file", "path": abs }));
    }
    // A motion-graphics project: a silent video of its main composition.
    #[cfg(feature = "motion")]
    if motion::is_motion(&abs) {
        let i = motion::info(&abs)?;
        let video = json!({ "fps": engine::params::num_value(i.fps), "duration": i.duration, "frames": i.frames, "hasAudio": false });
        return Ok(json!({ "id": id, "name": name, "hash": hash, "width": i.width, "height": i.height, "origin": "file", "path": abs, "video": video }));
    }
    let src = lib.open(&abs)?;
    let info = src.info();
    let duration = info.duration.seconds();
    let mut item = json!({ "id": id, "name": name, "hash": hash, "width": 0, "height": 0, "origin": "file", "path": abs });
    if let Some(v) = &info.video {
        let fps = v.frame_rate.num as f64 / v.frame_rate.den.max(1) as f64;
        item["width"] = json!(v.width);
        item["height"] = json!(v.height);
        item["video"] = json!({ "fps": engine::params::num_value(fps), "duration": duration, "frames": (duration * fps).round() as i64, "hasAudio": info.has_audio() });
    } else if let Some(a) = info.audio() {
        item["audio"] = json!({ "duration": duration, "sampleRate": a.sample_rate, "channels": a.channels });
    } else {
        return Err(format!("{name}: no picture or sound in it"));
    }
    Ok(item)
}

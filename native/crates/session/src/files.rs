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

/// The GPU video pictures are placed on, made once (None without an adapter, or with `MOSHPIT_GPU=off`).
pub fn shared_gpu() -> Option<Arc<gpu::video::VideoGpu>> {
    static G: std::sync::OnceLock<Option<Arc<gpu::video::VideoGpu>>> = std::sync::OnceLock::new();
    G.get_or_init(gpu::video::VideoGpu::new).clone()
}

/// Pixels for the timeline.
pub struct Files {
    pub lib: Arc<Library>,
    pub images: RefCell<HashMap<String, Option<Frame>>>,
    pub errors: RefCell<Vec<String>>,
    /// Converts, scales and places video pictures (`Provider::video_fitted`); None: the CPU does.
    pub gpu: Option<Arc<gpu::video::VideoGpu>>,
    /// The same GPU as the engine's (the collage base mix), for renders through this provider.
    pub mixer: Option<gpu::video::Mixer>,
    /// How the clip being fetched plays its video: seconds of it for each comp frame (`Provider::playing`).
    step: std::cell::Cell<Option<f64>>,
}

impl Files {
    pub fn new(lib: Arc<Library>) -> Files {
        Files { lib, images: RefCell::new(HashMap::new()), errors: RefCell::new(vec![]), gpu: None, mixer: None, step: std::cell::Cell::new(None) }
    }
    /// Video pictures placed on this GPU.
    pub fn with_gpu(mut self, gpu: Option<Arc<gpu::video::VideoGpu>>) -> Files {
        self.mixer = gpu.clone().map(gpu::video::Mixer);
        self.gpu = gpu;
        self
    }
    /// Keep a problem to report (once).
    pub fn note(&self, e: String) {
        let mut v = self.errors.borrow_mut();
        if !v.contains(&e) {
            v.push(e);
        }
    }
}

impl Files {
    /// A video's decoded picture (read ahead) and where the clip's Fit puts it in a `w`×`h` frame: centred and
    /// covering it by default.
    fn placed(&self, m: &Media, index: i64, fps: f64, w: usize, h: usize, fit: &engine::params::Params) -> Option<(Arc<media::VideoFrame>, gpu::video::Place)> {
        let path = m.path.as_deref().filter(|_| m.origin != "live")?;
        #[cfg(feature = "motion")]
        if motion::is_motion(path) {
            return None;
        }
        self.step.get().map(media::playing);
        let t0 = std::time::Instant::now();
        let raw = self.lib.video_raw_ahead(path, index as f64 / fps).map_err(|e| self.note(e)).ok()?;
        gpu::video::note("video picture", t0);
        let (fw, fh, wf, hf) = (raw.width as f64, raw.height as f64, w as f64, h as f64);
        let at = if engine::basemix::fit_is_cover(fit) {
            let sc = (wf / fw).max(hf / fh);
            gpu::video::Place { cx: wf / 2.0, cy: hf / 2.0, rw: fw * sc, rh: fh * sc, rot: 0.0 }
        } else {
            let (cx, cy, rw, rh, rot) = engine::pipeline::fit_rect(fw, fh, wf, hf, fit);
            gpu::video::Place { cx, cy, rw, rh, rot }
        };
        Some((raw, at))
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
        // A motion comp kept in the project: drawn from its document (cached by its hash, which follows edits).
        #[cfg(feature = "motion")]
        if m.origin == "motion" {
            let doc = m.motion.as_ref()?;
            let drives: Vec<(String, Option<f64>, f64)> = m.motion_drive.iter().map(|d| (d.key.clone(), d.set, d.add)).collect();
            return match motion::doc_frame_driven(&m.hash, doc, &drives, index as f64 / fps, w, h, &MotionMedia(&self.lib)) {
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
        self.step.get().map(media::playing);
        self.lib.video_frame_ahead(path, index as f64 / fps, w, h).map_err(|e| self.note(e)).ok()
    }
    fn playing(&self, step: f64, fps: f64) {
        self.step.set((fps > 0.0).then(|| step / fps));
    }
    fn gpu(&self) -> Option<&dyn engine::gpu::Gpu> {
        self.mixer.as_ref().map(|m| m as &dyn engine::gpu::Gpu)
    }
    fn video_fitted(&self, m: &Media, index: i64, fps: f64, w: usize, h: usize, fit: &engine::params::Params) -> Option<Frame> {
        let g = self.gpu.as_ref()?;
        let (raw, at) = self.placed(m, index, fps, w, h, fit)?;
        let rgba;
        let pic = match media::yuv_planes(&raw) {
            Some(p) => gpu::video::Picture::Yuv { width: raw.width as usize, height: raw.height as usize, y: p.y, u: p.u, v: p.v, cw: p.cw, ch: p.ch, coeffs: p.coeffs },
            None => {
                rgba = raw.to_rgba8();
                gpu::video::Picture::Rgba { width: raw.width as usize, height: raw.height as usize, data: &rgba }
            }
        };
        Some(g.place(&pic, w, h, &at))
    }
    fn videos_mixed(&self, videos: &[(&Media, i64)], fps: f64, w: usize, h: usize, fit: &engine::params::Params, plan: &engine::basemix::MixPlan) -> Option<Frame> {
        let g = self.gpu.as_ref()?;
        let placed: Vec<(Arc<media::VideoFrame>, gpu::video::Place)> = videos.iter().map(|(m, i)| self.placed(m, *i, fps, w, h, fit)).collect::<Option<_>>()?;
        // Pictures FilmCraft can't hand over as plain 8-bit Y'CbCr are converted here first.
        let rgba: Vec<Option<Vec<u8>>> = placed.iter().map(|(raw, _)| media::yuv_planes(raw).is_none().then(|| raw.to_rgba8())).collect();
        let pics: Vec<(gpu::video::Picture, gpu::video::Place)> = placed
            .iter()
            .zip(&rgba)
            .map(|((raw, at), rgba)| {
                let (width, height) = (raw.width as usize, raw.height as usize);
                let pic = match (media::yuv_planes(raw), rgba) {
                    (Some(p), _) => gpu::video::Picture::Yuv { width, height, y: p.y, u: p.u, v: p.v, cw: p.cw, ch: p.ch, coeffs: p.coeffs },
                    (None, Some(d)) => gpu::video::Picture::Rgba { width, height, data: d },
                    (None, None) => unreachable!("converted above"),
                };
                (pic, *at)
            })
            .collect();
        Some(g.place_and_mix(&pics, w, h, plan))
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

#[cfg(feature = "motion")]
fn effectcraft_project_of(text: &str) -> Result<motion::Project, String> {
    motion::project_of(&json!({ "project": serde_json::from_str::<Value>(text).map_err(|e| e.to_string())? }))
}

/// A motion comp as a media item: its document kept in the project, a silent video of its main composition (the
/// same as media.motion writes after an edit).
#[cfg(feature = "motion")]
pub fn motion_item(name: &str, doc: &Value) -> Result<Value, String> {
    let i = motion::info_of(&motion::project_of(doc)?)?;
    Ok(json!({
        "id": model::ids::uid("media"), "name": name, "hash": motion_hash(doc),
        "width": i.width, "height": i.height, "origin": "motion", "motion": doc,
        "video": { "fps": engine::params::num_value(i.fps), "duration": i.duration, "frames": i.frames, "hasAudio": false },
    }))
}

/// What media.motion takes for a motion comp's edited document: { media, motion, width, height, video }.
/// Let the command layer read motion comps' properties as automation targets (their labels and values now).
#[cfg(feature = "motion")]
pub fn install_motion() {
    commands::set_motion_target(|m, key| {
        let p = motion::project_of(&m["motion"]).ok()?;
        motion::edit::target_info(&p, key, 0.0).map(|(label, _, _, now)| (format!("{} > {label}", m["name"].as_str().unwrap_or("Motion")), now))
    });
}

/// A motion comp's hash: it follows the document (media.motion sets it the same way).
#[cfg(feature = "motion")]
pub fn motion_hash(doc: &Value) -> String {
    let text = doc.to_string();
    format!("motion:{:08x}{:08x}", engine::rng::hash_str(&text), text.len())
}

#[cfg(feature = "motion")]
pub fn motion_update(media: &str, doc: &Value) -> Result<Value, String> {
    let i = motion::info_of(&motion::project_of(doc)?)?;
    Ok(json!({ "media": media, "motion": doc, "width": i.width, "height": i.height, "video": { "fps": engine::params::num_value(i.fps), "duration": i.duration, "frames": i.frames } }))
}

/// [MotionMedia] that owns its library (the Motion window's editor keeps it).
#[cfg(feature = "motion")]
pub struct LibMedia(pub Arc<Library>);

#[cfg(feature = "motion")]
impl motion::Media for LibMedia {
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
    // A motion-graphics project: copied into the project as a motion comp (footage paths still read from its
    // folder), a silent video of its main composition.
    #[cfg(feature = "motion")]
    if motion::is_motion(&abs) {
        let text = std::fs::read_to_string(&abs).map_err(|e| format!("{name}: {e}"))?;
        let project = effectcraft_project_of(&text).map_err(|e| format!("{name}: {e}"))?;
        let dir = Path::new(&abs).parent().map(|d| d.to_string_lossy().into_owned());
        let stem = Path::new(&abs).file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or(name);
        return motion_item(&stem, &motion::doc_of(&project, dir.as_deref()));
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

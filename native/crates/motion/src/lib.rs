//! Motion graphics (the EffectCraft spike): an EffectCraft project (`.ecproj`) opens as a video in the bin, and its
//! main composition renders through EffectCraft's own compositor (text with animators, shape layers, masks, mattes,
//! precomps, 3D layers, layer styles and its effects; AE expressions with the `expressions` feature). On the
//! timeline it is one more clip, so Moshpit's glitch chain, tracks and automation sit on top of it.
//!
//! Footage layers inside the project (videos, stills, image sequences) draw through Moshpit's own decoders, handed
//! in as [`Media`]; a path that isn't absolute is read from the project's folder. The main composition is the
//! first one no other composition uses.

use effectcraft_project::{AlphaMode, Footage, FootageKind, ItemId, ItemKind, LayerSource};
use effectcraft_raster::Image;
use effectcraft_render::{FootageSource, RenderOpts, Renderer};
use effectcraft_time::{FrameRate, TICKS_PER_SECOND, Tick};
use engine::Frame;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

pub mod demo;
pub mod edit;
pub use effectcraft_project::Project;
/// EffectCraft's value and project types, for the rack.
pub use effectcraft_keyframe as keyframe;
pub use effectcraft_project as ec;

/// Decoded media for footage layers, implemented over Moshpit's media library by the session.
pub trait Media: Send + Sync {
    /// A video file's frame shown at `seconds`, as straight RGBA8 at w×h.
    fn video(&self, path: &str, seconds: f64, w: usize, h: usize) -> Result<Frame, String>;
    /// An image file, as straight RGBA8.
    fn image(&self, path: &str) -> Result<Frame, String>;
}

/// No media: footage layers draw nothing.
pub struct NoMedia;

impl Media for NoMedia {
    fn video(&self, path: &str, _: f64, _: usize, _: usize) -> Result<Frame, String> {
        Err(format!("{path}: no media to read footage with"))
    }
    fn image(&self, path: &str) -> Result<Frame, String> {
        Err(format!("{path}: no media to read footage with"))
    }
}

/// EffectCraft's footage requests answered from [`Media`]: frames picked as EffectCraft's own media pool picks
/// them (looping, clamped, sequences holding the last file at a gap), alpha as the footage is interpreted. Stills
/// are kept for as long as the project stays open; problems are collected for the caller to report.
struct Source<'a> {
    media: &'a dyn Media,
    dir: PathBuf,
    stills: &'a Mutex<HashMap<String, Option<Arc<Image>>>>,
    problems: Mutex<Vec<String>>,
}

impl Source<'_> {
    fn path(&self, p: &str) -> String {
        let q = Path::new(p);
        if q.is_absolute() { p.to_string() } else { self.dir.join(q).to_string_lossy().into_owned() }
    }
    fn note(&self, e: String) {
        let mut v = self.problems.lock().unwrap();
        if !v.contains(&e) {
            v.push(e);
        }
    }
    fn image(&self, frame: Frame, footage: &Footage) -> Arc<Image> {
        let mut img = Image::from_rgba8(frame.width as u32, frame.height as u32, &frame.data);
        if footage.alpha == AlphaMode::Ignore {
            for (p, s) in img.data.iter_mut().zip(frame.data.chunks_exact(4)) {
                *p = [s[0] as f32 / 255.0, s[1] as f32 / 255.0, s[2] as f32 / 255.0, 1.0];
            }
        }
        Arc::new(img)
    }
    fn still(&self, path: &str, footage: &Footage, keep: bool) -> Option<Arc<Image>> {
        let path = self.path(path);
        if let Some(i) = self.stills.lock().unwrap().get(&path) {
            return i.clone();
        }
        let img = self.media.image(&path).map_err(|e| self.note(e)).ok().map(|f| self.image(f, footage));
        if keep {
            self.stills.lock().unwrap().insert(path, img.clone());
        }
        img
    }
    fn at(&self, footage: &Footage, t: Tick, size: Option<(u32, u32)>) -> Option<Arc<Image>> {
        match footage.kind {
            FootageKind::Sequence if !footage.sequence.is_empty() => {
                let i = frame_index(footage.frame_rate, t, footage.sequence_frames(), footage.loop_count);
                let p = footage.sequence_file_held(i)?.to_string();
                self.still(&p, footage, false)
            }
            FootageKind::Still | FootageKind::Sequence => self.still(&footage.path, footage, true),
            FootageKind::Video if footage.has_video => {
                let rate = footage.frame_rate;
                let den = TICKS_PER_SECOND as i128 * rate.den as i128;
                let n = ((footage.duration.0 as i128 * rate.num as i128 + den / 2) / den) as i64;
                let i = frame_index(rate, t, n, footage.loop_count);
                let native = footage.native_rate.unwrap_or(rate);
                let (w, h) = size.unwrap_or((footage.width, footage.height));
                let f = self.media.video(&self.path(&footage.path), native.tick_of(i).seconds(), w.max(1) as usize, h.max(1) as usize);
                f.map_err(|e| self.note(e)).ok().map(|f| self.image(f, footage))
            }
            _ => None,
        }
    }
}

/// The frame of a footage item shown at `t`: looped `loops` times, then held on its last frame.
fn frame_index(rate: FrameRate, t: Tick, n: i64, loops: u32) -> i64 {
    let n = n.max(1);
    rate.frame_at(t).clamp(0, n.saturating_mul(loops.max(1) as i64) - 1) % n
}

impl FootageSource for Source<'_> {
    fn frame(&self, _: ItemId, footage: &Footage, t: Tick) -> Option<Arc<Image>> {
        self.at(footage, t, None)
    }
    fn frame_at_size(&self, _: ItemId, footage: &Footage, t: Tick, w: u32, h: u32) -> Option<Arc<Image>> {
        // Videos decode straight to the size shown; stills are kept whole and resampled by the renderer.
        self.at(footage, t, Some((w, h)))
    }
}

/// Footage for a long-lived renderer (the Motion window's editor session): footage layers read through `media`,
/// relative paths from `dir`, stills kept while it lives.
pub struct EditorFootage {
    media: Arc<dyn Media>,
    dir: PathBuf,
    stills: Mutex<HashMap<String, Option<Arc<Image>>>>,
}

impl EditorFootage {
    pub fn new(media: Arc<dyn Media>, dir: Option<&str>) -> EditorFootage {
        EditorFootage { media, dir: dir.map(PathBuf::from).unwrap_or_default(), stills: Mutex::new(HashMap::new()) }
    }
    fn source(&self) -> Source<'_> {
        Source { media: &*self.media, dir: self.dir.clone(), stills: &self.stills, problems: Mutex::new(vec![]) }
    }
}

impl FootageSource for EditorFootage {
    fn frame(&self, _: ItemId, footage: &effectcraft_project::Footage, t: Tick) -> Option<Arc<Image>> {
        self.source().at(footage, t, None)
    }
    fn frame_at_size(&self, _: ItemId, footage: &effectcraft_project::Footage, t: Tick, w: u32, h: u32) -> Option<Arc<Image>> {
        self.source().at(footage, t, Some((w, h)))
    }
}

/// AE expressions, for an editor session (None without the `expressions` feature), and their syntax check.
pub fn expressions() -> (Option<Arc<dyn effectcraft_render::ExprHost>>, Option<fn(&str) -> Result<(), String>>) {
    #[cfg(feature = "expressions")]
    return (Some(Arc::new(effectcraft_expr::Expressions)), Some(effectcraft_expr::check_syntax));
    #[cfg(not(feature = "expressions"))]
    (None, None)
}

/// Whether a path is a motion-graphics project this crate opens.
pub fn is_motion(path: &str) -> bool {
    Path::new(path).extension().is_some_and(|e| e.eq_ignore_ascii_case("ecproj"))
}

/// What the bin needs to know about a project's main composition.
#[derive(Clone, Debug, PartialEq)]
pub struct Info {
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    pub duration: f64,
    pub frames: i64,
    pub comp: String,
}

struct Open {
    stamp: (u64, u64),
    project: Arc<Project>,
    comp: ItemId,
    stills: Mutex<HashMap<String, Option<Arc<Image>>>>,
}

fn cache() -> &'static Mutex<HashMap<String, Arc<Open>>> {
    static C: OnceLock<Mutex<HashMap<String, Arc<Open>>>> = OnceLock::new();
    C.get_or_init(Default::default)
}

fn stamp(path: &str) -> (u64, u64) {
    let m = std::fs::metadata(path).ok();
    let t = m.as_ref().and_then(|m| m.modified().ok()).and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos() as u64);
    (m.map_or(0, |m| m.len()), t)
}

/// The main composition: the first (by id) that no other composition uses as a layer.
pub fn main_comp(p: &Project) -> Option<ItemId> {
    let mut comps: Vec<ItemId> = p.items.values().filter(|i| matches!(i.kind, ItemKind::Comp(_))).map(|i| i.id).collect();
    comps.sort();
    let used: Vec<ItemId> = comps
        .iter()
        .filter_map(|c| p.comp(*c))
        .flat_map(|c| c.layers.iter().filter_map(|l| if let LayerSource::Comp { item } = &l.source { Some(*item) } else { None }).collect::<Vec<_>>())
        .collect();
    comps.iter().copied().find(|c| !used.contains(c)).or_else(|| comps.first().copied())
}

/// Open a project (kept, and opened again when the file changes).
fn open(path: &str) -> Result<Arc<Open>, String> {
    let st = stamp(path);
    if let Some(o) = cache().lock().unwrap().get(path).filter(|o| o.stamp == st) {
        return Ok(o.clone());
    }
    let text = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
    let project = Project::from_json(&text).map_err(|e| format!("{path}: {e}"))?;
    let comp = main_comp(&project).ok_or_else(|| format!("{path}: no composition in it"))?;
    let o = Arc::new(Open { stamp: st, project: Arc::new(project), comp, stills: Mutex::new(HashMap::new()) });
    cache().lock().unwrap().insert(path.to_string(), o.clone());
    Ok(o)
}

/// A motion comp kept inside a Moshpit project: its document ({ project, dir? }) parsed once per key (the media
/// item's hash, which follows the document).
fn open_doc(key: &str, doc: &serde_json::Value) -> Result<(Arc<Open>, PathBuf), String> {
    let dir = doc.get("dir").and_then(|d| d.as_str()).map(PathBuf::from).unwrap_or_default();
    let k = format!("doc:{key}");
    if let Some(o) = cache().lock().unwrap().get(&k) {
        return Ok((o.clone(), dir));
    }
    let project = project_of(doc)?;
    let comp = main_comp(&project).ok_or("the motion comp has no composition")?;
    let o = Arc::new(Open { stamp: (0, 0), project: Arc::new(project), comp, stills: Mutex::new(HashMap::new()) });
    let mut c = cache().lock().unwrap();
    // Earlier versions of edited documents go (only the newest of each is drawn).
    if c.len() > 64 {
        c.retain(|k, _| !k.starts_with("doc:"));
    }
    c.insert(k, o.clone());
    Ok((o, dir))
}

/// The EffectCraft project in a motion document.
pub fn project_of(doc: &serde_json::Value) -> Result<Project, String> {
    let p = doc.get("project").ok_or("the motion document has no project")?;
    Project::from_json(&p.to_string()).map_err(|e| format!("motion comp: {e}"))
}

/// A motion document holding `project`, with footage paths read from `dir`.
pub fn doc_of(project: &Project, dir: Option<&str>) -> serde_json::Value {
    let p: serde_json::Value = serde_json::from_str(&project.to_json()).unwrap_or_default();
    match dir {
        Some(d) => serde_json::json!({ "project": p, "dir": d }),
        None => serde_json::json!({ "project": p }),
    }
}

/// A new motion comp: one empty composition (`name`, w×h, `fps`, `seconds` long).
pub fn new_project(name: &str, w: u32, h: u32, fps: f64, seconds: f64) -> Project {
    let mut p = Project::default();
    let comp = effectcraft_project::Comp::new(w, h, FrameRate::from_f64(fps), Tick::from_seconds_f64(seconds));
    p.add_item(name, effectcraft_color::Label::default(), None, ItemKind::Comp(comp.into()));
    p
}

/// The main composition's size, rate and length, for a project in memory.
pub fn info_of(p: &Project) -> Result<Info, String> {
    let comp = main_comp(p).ok_or("no composition in it")?;
    let c = p.comp(comp).ok_or("the main composition went missing")?;
    let fps = c.frame_rate.as_f64();
    let duration = c.duration.seconds();
    let name = p.items.get(&comp).map(|i| i.name.clone()).unwrap_or_default();
    Ok(Info { width: c.width, height: c.height, fps, duration, frames: (duration * fps).round() as i64, comp: name })
}

/// [`doc_frame`] with automation applied for the frame: each (key, set, add) drives a property's component
/// (`edit::drive`).
pub fn doc_frame_driven(key: &str, doc: &serde_json::Value, drives: &[(String, Option<f64>, f64)], seconds: f64, w: usize, h: usize, media: &dyn Media) -> Result<(Frame, Vec<String>), String> {
    let (o, dir) = open_doc(key, doc)?;
    if drives.is_empty() {
        return render(&o, dir, seconds, w, h, media);
    }
    let mut p = (*o.project).clone();
    for (k, set, add) in drives {
        edit::drive(&mut p, k, *set, *add, seconds);
    }
    let driven = Open { stamp: o.stamp, project: Arc::new(p), comp: o.comp, stills: Mutex::new(o.stills.lock().unwrap().clone()) };
    render(&driven, dir, seconds, w, h, media)
}

/// [`frame_with`] for a motion comp kept in the project (`key`: its hash).
pub fn doc_frame(key: &str, doc: &serde_json::Value, seconds: f64, w: usize, h: usize, media: &dyn Media) -> Result<(Frame, Vec<String>), String> {
    let (o, dir) = open_doc(key, doc)?;
    render(&o, dir, seconds, w, h, media)
}

/// The main composition's size, rate and length.
pub fn info(path: &str) -> Result<Info, String> {
    let o = open(path)?;
    let c = o.project.comp(o.comp).ok_or("the main composition went missing")?;
    let fps = c.frame_rate.as_f64();
    let duration = c.duration.seconds();
    let name = o.project.items.get(&o.comp).map(|i| i.name.clone()).unwrap_or_default();
    Ok(Info { width: c.width, height: c.height, fps, duration, frames: (duration * fps).round() as i64, comp: name })
}

/// The main composition at `seconds`, as straight RGBA8 at w×h (rendered at that size, not scaled after), with
/// footage layers drawing nothing.
pub fn frame(path: &str, seconds: f64, w: usize, h: usize) -> Result<Frame, String> {
    frame_with(path, seconds, w, h, &NoMedia).map(|(f, _)| f)
}

/// [`frame`] with footage layers read through `media`; also the footage problems (missing files, undecodable
/// ones), each once. A layer whose footage can't be read draws nothing.
pub fn frame_with(path: &str, seconds: f64, w: usize, h: usize, media: &dyn Media) -> Result<(Frame, Vec<String>), String> {
    let o = open(path)?;
    let dir = Path::new(path).parent().map(Path::to_path_buf).unwrap_or_default();
    render(&o, dir, seconds, w, h, media)
}

/// Start finding the system's fonts in the background (EffectCraft's text knows only its bundled faces until
/// then), so the first text drawn or the first font list doesn't wait. Call it at startup.
pub fn warm_fonts() {
    effectcraft_text::fonts::scan_system_in_background();
}

/// The fonts text can use: (family, its styles), bundled and installed, by name (the list is made once).
pub fn fonts() -> &'static [(String, Vec<String>)] {
    static F: OnceLock<Vec<(String, Vec<String>)>> = OnceLock::new();
    F.get_or_init(effectcraft_text::fonts::families)
}

fn render(o: &Open, dir: PathBuf, seconds: f64, w: usize, h: usize, media: &dyn Media) -> Result<(Frame, Vec<String>), String> {
    // The system's fonts, before any text is laid out (without them every family falls back to Inter). Waits
    // only the first time, if the background scan hasn't finished.
    effectcraft_text::fonts::scan_system();
    let c = o.project.comp(o.comp).ok_or("the main composition went missing")?;
    let scale = (w as f64 / c.width.max(1) as f64).max(h as f64 / c.height.max(1) as f64);
    let source = Source { media, dir, stills: &o.stills, problems: Mutex::new(vec![]) };
    #[cfg_attr(not(feature = "expressions"), allow(unused_mut))]
    let mut r = Renderer::new(&o.project, &source, RenderOpts { scale, ..Default::default() });
    #[cfg(feature = "expressions")]
    let host = effectcraft_expr::Expressions;
    #[cfg(feature = "expressions")]
    {
        r.expr = Some(&host);
    }
    let t = Tick::from_seconds_f64(seconds.clamp(0.0, c.duration.seconds()));
    let img = r.comp_frame(o.comp, t);
    let (iw, ih) = (img.width as usize, img.height as usize);
    let mut data = vec![0u8; iw * ih * 4];
    for (px, out) in img.data.iter().zip(data.chunks_exact_mut(4)) {
        let a = px[3].clamp(0.0, 1.0);
        if a <= 0.0 {
            continue;
        }
        for k in 0..3 {
            out[k] = ((px[k] / a).clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
        }
        out[3] = (a * 255.0 + 0.5) as u8;
    }
    let f = Frame::from_data(iw, ih, data);
    drop(r);
    let problems = source.problems.into_inner().unwrap();
    Ok((if iw == w && ih == h { f } else { fit(&f, w, h) }, problems))
}

/// Scale a frame to w×h (bilinear, as the canvas draws images).
fn fit(f: &Frame, w: usize, h: usize) -> Frame {
    let src = engine::canvas::Canvas::from_frame(f);
    let mut c = engine::canvas::Canvas::new(w, h);
    c.ctx().draw_image_sized(&src.pix, 0.0, 0.0, w as f64, h as f64);
    c.to_frame()
}

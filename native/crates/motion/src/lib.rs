//! Motion graphics (the EffectCraft spike): an EffectCraft project (`.ecproj`) opens as a video in the bin, and its
//! main composition renders through EffectCraft's own compositor (text with animators, shape layers, masks, mattes,
//! precomps, 3D layers, layer styles and its effects; AE expressions with the `expressions` feature). On the
//! timeline it is one more clip, so Moshpit's glitch chain, tracks and automation sit on top of it.
//!
//! Spike limits: footage layers inside the project draw nothing (no footage source is wired up), and the main
//! composition is the first one no other composition uses.

use effectcraft_project::{ItemId, ItemKind, LayerSource, Project};
use effectcraft_render::{NoFootage, RenderOpts, Renderer};
use effectcraft_time::Tick;
use engine::Frame;
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};

pub mod demo;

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
    let o = Arc::new(Open { stamp: st, project: Arc::new(project), comp });
    cache().lock().unwrap().insert(path.to_string(), o.clone());
    Ok(o)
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

/// The main composition at `seconds`, as straight RGBA8 at w×h (rendered at that size, not scaled after).
pub fn frame(path: &str, seconds: f64, w: usize, h: usize) -> Result<Frame, String> {
    let o = open(path)?;
    let c = o.project.comp(o.comp).ok_or("the main composition went missing")?;
    let scale = (w as f64 / c.width.max(1) as f64).max(h as f64 / c.height.max(1) as f64);
    #[cfg_attr(not(feature = "expressions"), allow(unused_mut))]
    let mut r = Renderer::new(&o.project, &NoFootage, RenderOpts { scale, ..Default::default() });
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
    Ok(if iw == w && ih == h { f } else { fit(&f, w, h) })
}

/// Scale a frame to w×h (bilinear, as the canvas draws images).
fn fit(f: &Frame, w: usize, h: usize) -> Frame {
    let src = engine::canvas::Canvas::from_frame(f);
    let mut c = engine::canvas::Canvas::new(w, h);
    c.ctx().draw_image_sized(&src.pix, 0.0, 0.0, w as f64, h as f64);
    c.to_frame()
}

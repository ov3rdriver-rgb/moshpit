//! One frame of a comp, the N1 subset of timeline.ts `renderComp`: each live track's clip (base mix and chain,
//! seeded by its clip-local frame) through the track's insert, composited bottom-up with the track's blend and
//! opacity, then the comp's final chain. Image sources, nested comps and "tracks below" work; video, automation,
//! transitions, graphs beyond their linked nodes, returns and frozen tracks arrive with crates/timeline (N2).

use anyhow::{Result, anyhow, bail};
use engine::basemix::base_params;
use engine::canvas::Canvas;
use engine::params::{Params, resolve};
use engine::pipeline::{fit_sources, frame_size, render_still, run_chain};
use engine::still::{Still, StillClip};
use engine::{Frame, Source};
use model::{Clip, Comp, Obj, Project, Track};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};

pub struct Renderer<'a> {
    pub project: &'a Project,
    images: HashMap<String, Frame>,
    pub warnings: Vec<String>,
}

fn warn_once(w: &mut Vec<String>, m: String) {
    if !w.contains(&m) {
        w.push(m);
    }
}

impl<'a> Renderer<'a> {
    pub fn new(project: &'a Project) -> Self {
        Renderer { project, images: HashMap::new(), warnings: Vec::new() }
    }

    fn image(&mut self, id: &str) -> Result<Option<Frame>> {
        if let Some(f) = self.images.get(id) {
            return Ok(Some(f.clone()));
        }
        let Some(m) = self.project.media(id) else { return Ok(None) };
        if m.video.is_some() {
            bail!("{} is a video: video sources render from N2 (the timeline crate)", m.name);
        }
        if m.extra.contains_key("generator") {
            bail!("{} is a generator: generators render from N2", m.name);
        }
        let path = m.path.as_ref().ok_or_else(|| anyhow!("{} has no file", m.name))?;
        let f = crate::load_image(path)?;
        self.images.insert(id.to_string(), f.clone());
        Ok(Some(f))
    }

    /// A comp's output size at a long side ("first image" reads the earliest clip's first source).
    pub fn comp_size(&self, comp: &Comp, long_side: f64, depth: usize) -> (usize, usize) {
        let mut first = None;
        if comp.aspect == "first image" {
            let mut clips: Vec<&Clip> = comp.tracks.iter().flat_map(|t| &t.clips).collect();
            clips.sort_by(|a, b| a.start.partial_cmp(&b.start).unwrap());
            for c in clips {
                let Some(s) = c.sources.iter().find(|s| s.below != Some(true)) else { continue };
                let size = if let Some(m) = s.media.as_ref().and_then(|id| self.project.media(id)) {
                    (m.width > 0.0).then_some((m.width as usize, m.height as usize))
                } else if let Some(n) = s.comp.as_ref().and_then(|id| self.project.comp(id)).filter(|_| depth < 8) {
                    Some(self.comp_size(n, n.long_side, depth + 1))
                } else {
                    None
                };
                if size.is_some() {
                    first = size;
                    break;
                }
            }
        }
        frame_size(long_side, &comp.aspect, first)
    }

    /// The comp at `frame`, at a long side (default: the comp's).
    pub fn render(&mut self, comp_id: &str, frame: f64, long_side: Option<f64>, depth: usize) -> Result<Frame> {
        let comp = self.project.comp(comp_id).ok_or_else(|| anyhow!("No comp {comp_id}."))?.clone();
        let (w, h) = self.comp_size(&comp, long_side.unwrap_or(comp.long_side), depth);
        if !comp.automation.iter().all(|t| t["clips"].as_array().is_none_or(|c| c.is_empty())) || comp.extra.get("macros").is_some_and(|m| m.as_array().is_some_and(|a| !a.is_empty())) {
            warn_once(&mut self.warnings, format!("{}: automation and macros are not applied yet (N2); settings render as stored", comp.name));
        }
        let solo = comp.tracks.iter().any(|t| t.solo);
        let live: Vec<&Track> = comp.tracks.iter().filter(|t| !t.mute && (!solo || t.solo)).collect();
        let mut acc: Option<Frame> = None;
        for track in live.iter().rev() {
            if depth > 8 {
                continue;
            }
            if track.extra.contains_key("frozen") {
                bail!("track {} is frozen: frozen tracks play a video, which renders from N2", track.name);
            }
            if track.extra.get("return") == Some(&json!(true)) {
                warn_once(&mut self.warnings, format!("track {}: returns and sends render from N2 (skipped)", track.name));
                continue;
            }
            let Some(clip) = track.clips.iter().find(|c| c.disabled != Some(true) && frame >= c.start && frame < c.start + c.length) else { continue };
            if clip.extra.contains_key("transition") || track.clips.iter().any(|k| k.extra.contains_key("transition")) {
                warn_once(&mut self.warnings, format!("track {}: transitions render from N2 (cut instead)", track.name));
            }
            let Some(mut img) = self.clip_image(&comp, clip, frame, w, h, acc.as_ref(), depth)? else { continue };
            // The track's insert: the clip's picture as its one source, seeded on comp time.
            if let Some(chain) = track.chain.as_ref().filter(|c| c.iter().any(|f| f.on)) {
                let sources = fit_sources(std::slice::from_ref(&img), w, h, &Params(resolve(base_params(), &Obj::new())));
                img = run_chain(img, chain, comp.seed, frame, &sources, &mut BTreeMap::new(), None);
            }
            acc = Some(composite(acc, img, track));
        }
        let mut out = acc.unwrap_or_else(|| Frame::new(w, h));
        if comp.extra.contains_key("finalGraph") {
            warn_once(&mut self.warnings, format!("{}: the final graph renders as the final chain until N2", comp.name));
        }
        if comp.final_chain.iter().any(|f| f.on) {
            let sources: Vec<Source> = fit_sources(std::slice::from_ref(&out), w, h, &Params(resolve(base_params(), &Obj::new())));
            out = run_chain(out, &comp.final_chain, comp.seed, frame, &sources, &mut BTreeMap::new(), None);
        }
        Ok(out)
    }

    #[allow(clippy::too_many_arguments)]
    fn clip_image(&mut self, comp: &Comp, clip: &Clip, f: f64, w: usize, h: usize, below: Option<&Frame>, depth: usize) -> Result<Option<Frame>> {
        let local = f - clip.start;
        if let Some(g) = clip.extra.get("graph") {
            let plain = g["nodes"].as_array().is_some_and(|n| n.iter().all(|n| n["linked"] == json!(true) || n["kind"] == json!("output")));
            if !plain {
                warn_once(&mut self.warnings, format!("clip {}: node graphs render as the clip's own stack until N2", clip.id));
            }
        }
        let mut frames = Vec::new();
        let sources: Vec<_> = if clip.kind == "media" { clip.sources.iter().take(1).collect() } else { clip.sources.iter().collect() };
        for s in sources {
            if s.below == Some(true) {
                frames.push(below.cloned().unwrap_or_else(|| Frame::new(w, h)));
            } else if let Some(id) = &s.media {
                if let Some(img) = self.image(id)? {
                    frames.push(img);
                }
            } else if let Some(cid) = &s.comp {
                let Some(n) = self.project.comp(cid) else { continue };
                // Nested at the parent's scale; held on its last frame past its end.
                let scale = w.max(h) as f64 / comp.long_side;
                let (nw, nh) = self.comp_size(n, model::types::js_round(n.long_side * scale).max(8.0), depth + 1);
                let nf = (s.in_.unwrap_or(0.0).round() + local).min(n.frames - 1.0).max(0.0);
                frames.push(self.render(cid, nf, Some(nw.max(nh) as f64), depth + 1)?);
            }
        }
        let base = if clip.kind == "media" {
            let own = resolve(base_params(), &clip.base);
            let mut b = resolve(base_params(), &serde_json::from_value(json!({ "mode": "single", "a": 0 })).unwrap());
            for k in ["fit", "px", "py", "scale", "turn"] {
                b.insert(k.into(), own.get(k).cloned().unwrap_or(Value::Null));
            }
            b
        } else {
            clip.base.clone()
        };
        let still = Still {
            version: 1,
            seed: clip.seed.unwrap_or(comp.seed),
            long_side: w.max(h) as f64,
            aspect: format!("{w}:{h}"),
            background: comp.background.clone(),
            clip: StillClip { base, chain: clip.chain.clone() },
        };
        Ok(Some(render_still(&still, &frames, w.max(h) as f64, local, None).frame))
    }
}

/// Draw a layer over the composite with its track's blend and opacity (timeline.ts `composite`).
fn composite(acc: Option<Frame>, layer: Frame, track: &Track) -> Frame {
    let normal = track.blend == "normal";
    let Some(acc) = acc else {
        if track.opacity >= 1.0 && normal {
            return layer;
        }
        let mut c = Canvas::new(layer.width, layer.height);
        draw(&mut c, &layer, track);
        return c.to_frame();
    };
    let mut c = Canvas::from_frame(&acc);
    draw(&mut c, &layer, track);
    c.to_frame()
}

fn draw(c: &mut Canvas, layer: &Frame, track: &Track) {
    let l = Canvas::from_frame(layer);
    let mut x = c.ctx();
    x.set_alpha(track.opacity.clamp(0.0, 1.0));
    x.set_composite(if track.blend == "normal" { "source-over" } else { &track.blend });
    x.draw_image(&l.pix, 0.0, 0.0);
}

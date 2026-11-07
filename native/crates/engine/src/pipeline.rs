//! Rendering one frame of a still (pipeline.ts): fit the sources, base mix, then the effect chain.

use crate::basemix::{base_mix, base_params, fit_is_cover};
use crate::canvas::Canvas;
use crate::effect::{Ctx, Source};
use crate::effects::effect;
use crate::frame::Frame;
use crate::params::{Params, resolve};
use crate::rng::{base_mix_rng, instance_rng};
use crate::still::Still;
use crate::util::{js_round, wrap};
use model::EffectInstance;
use std::collections::BTreeMap;
use std::f64::consts::PI;

/// The frame size for a long side and an aspect ("first image" or "a:b").
pub fn frame_size(long_side: f64, aspect: &str, first: Option<(usize, usize)>) -> (usize, usize) {
    let ar = if aspect == "first image" {
        first.map(|(w, h)| w as f64 / h as f64).unwrap_or(4.0 / 3.0)
    } else {
        let mut it = aspect.split(':').map(|v| v.trim().parse::<f64>().unwrap_or(f64::NAN));
        let (a, b) = (it.next().unwrap_or(f64::NAN), it.next().unwrap_or(f64::NAN));
        a / b
    };
    let ls = long_side;
    if ar >= 1.0 {
        (ls as usize, js_round(ls / ar).max(8.0) as usize)
    } else {
        (js_round(ls * ar).max(8.0) as usize, ls as usize)
    }
}

/// The placed rectangle of a sw×sh source in a W×H frame: centre, size and rotation (radians).
pub fn fit_rect(sw: f64, sh: f64, w: f64, h: f64, f: &Params) -> (f64, f64, f64, f64, f64) {
    let sc = match f.str("fit") {
        "cover" => (w / sw).max(h / sh),
        "contain" => (w / sw).min(h / sh),
        _ => 0.0,
    };
    let rw = (if sc != 0.0 { sw * sc } else { w }) * f.num("scale");
    let rh = (if sc != 0.0 { sh * sc } else { h }) * f.num("scale");
    (w / 2.0 + f.num("px") * w, h / 2.0 + f.num("py") * h, rw, rh, f.num("turn") * PI / 180.0)
}

/// Fit each source to W×H: a centre-crop "cover" by default, or placed by the clip's fit params.
pub fn fit_sources(frames: &[Frame], w: usize, h: usize, fit: &Params) -> Vec<Source> {
    let plain = fit_is_cover(fit);
    frames
        .iter()
        .map(|f| {
            if plain && f.width == w && f.height == h {
                return Source::new(f.clone());
            }
            let src = Canvas::from_frame(f);
            let mut c = Canvas::new(w, h);
            {
                let mut x = c.ctx();
                let (fw, fh, wf, hf) = (f.width as f64, f.height as f64, w as f64, h as f64);
                if plain {
                    let sc = (wf / fw).max(hf / fh);
                    let (cw, ch) = (wf / sc, hf / sc);
                    x.draw_image_sub(&src.pix, (fw - cw) / 2.0, (fh - ch) / 2.0, cw, ch, 0.0, 0.0, wf, hf);
                } else {
                    let (cx, cy, rw, rh, rot) = fit_rect(fw, fh, wf, hf, fit);
                    x.translate(cx, cy);
                    x.rotate(rot);
                    x.draw_image_sized(&src.pix, -rw / 2.0, -rh / 2.0, rw, rh);
                }
            }
            let frame = c.to_frame();
            Source { frame, canvas: c }
        })
        .collect()
}

/// Where temporal effects get earlier frames: the input of chain step `index`, `n` frames back.
pub type ChainHistory<'a> = &'a dyn Fn(usize, usize) -> Option<Frame>;

pub struct RenderResult {
    pub frame: Frame,
    /// Notes by effect instance id.
    pub notes: BTreeMap<String, String>,
}

/// Render one frame of a still. `frame` is the comp frame index; it only matters to instances whose seed mode
/// re-rolls over time and to time effects (a still is frame 0).
pub fn render_still(still: &Still, source_frames: &[Frame], long_side: f64, frame: f64, history: Option<ChainHistory>) -> RenderResult {
    let (w, h) = frame_size(long_side, &still.aspect, source_frames.first().map(|f| (f.width, f.height)));
    let k = w.max(h) as f64 / 1024.0;
    let base = Params(resolve(base_params(), &still.clip.base));
    let sources = fit_sources(source_frames, w, h, &base);
    let img = if sources.is_empty() {
        Frame::new(w, h)
    } else if base.is("mode", "single") {
        let n = sources.len() as i64;
        sources[wrap(js_round(base.num("a")) as i64, n) as usize].frame.clone()
    } else {
        base_mix(&sources, w, h, &mut base_mix_rng(still.seed), &base, k)
    };
    let mut notes = BTreeMap::new();
    let out = run_chain(img, &still.clip.chain, still.seed, frame, &sources, &mut notes, history);
    RenderResult { frame: out, notes }
}

/// Run an effect chain over a frame. `frame` is the frame index seed modes count from.
pub fn run_chain(
    mut img: Frame,
    chain: &[EffectInstance],
    seed: f64,
    frame: f64,
    sources: &[Source],
    notes: &mut BTreeMap<String, String>,
    history: Option<ChainHistory>,
) -> Frame {
    let k = img.width.max(img.height) as f64 / 1024.0;
    for (i, fx) in chain.iter().enumerate() {
        let Some(def) = effect(&fx.kind) else { continue };
        if !fx.on {
            continue;
        }
        let params = Params(resolve(&def.params, &fx.params));
        let hist = history.map(|h| move |n: usize| h(i, n));
        let hist_ref: Option<&dyn Fn(usize) -> Option<Frame>> = match (&hist, def.temporal) {
            (Some(h), true) => Some(h),
            _ => None,
        };
        let mut ctx = Ctx {
            rng: instance_rng(seed, fx.rng_key(), fx.seed_mode.seed_index(frame)),
            k,
            sources,
            frame,
            history: hist_ref,
            previous: None,
            note: None,
        };
        img = (def.run)(img, &params, &mut ctx);
        if let Some(n) = ctx.note {
            notes.insert(fx.id.clone(), n);
        }
    }
    img
}

/// Composite over the background colour (the prototype's export "flatten").
pub fn flatten(f: &Frame, bg: &str) -> Frame {
    if bg == "transparent" {
        return f.clone();
    }
    let v = if bg == "white" { 255.0 } else { 0.0 };
    let mut o = f.clone();
    for p in o.data.chunks_exact_mut(4) {
        let a = p[3] as f64 / 255.0;
        for c in &mut p[..3] {
            *c = crate::frame::u8c(*c as f64 * a + v * (1.0 - a));
        }
        p[3] = 255;
    }
    o
}

//! Rendering one frame of a still (pipeline.ts): fit the sources, base mix, then the effect chain.

use crate::basemix::{base_mix, base_params, fit_is_cover};
use crate::canvas::Canvas;
use crate::effect::{Ctx, Source};
use crate::effects::effect;
use crate::frame::Frame;
use crate::gpu::{Gpu, GpuImage};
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
    render_still_with(still, source_frames, long_side, frame, history, None, None, None)
}

/// render_still with a stage cache (each step's output kept under a key of everything upstream of it) and
/// `previous`, a step's own earlier output when the cache has it (carrying effects continue from it).
pub fn render_still_with(
    still: &Still,
    source_frames: &[Frame],
    long_side: f64,
    frame: f64,
    history: Option<ChainHistory>,
    previous: Option<ChainHistory>,
    cache: Option<&ChainCache>,
    gpu: Option<&dyn Gpu>,
) -> RenderResult {
    let (w, h) = frame_size(long_side, &still.aspect, source_frames.first().map(|f| (f.width, f.height)));
    let base = Params(resolve(base_params(), &still.clip.base));
    let sources = fit_sources(source_frames, w, h, &base);
    render_fitted(still, sources, w, h, frame, history, previous, cache, gpu)
}

/// render_still_with over sources already fitted to w×h (a host that caches fitted stills).
#[allow(clippy::too_many_arguments)]
pub fn render_fitted(
    still: &Still,
    sources: Vec<Source>,
    w: usize,
    h: usize,
    frame: f64,
    history: Option<ChainHistory>,
    previous: Option<ChainHistory>,
    cache: Option<&ChainCache>,
    gpu: Option<&dyn Gpu>,
) -> RenderResult {
    let k = w.max(h) as f64 / 1024.0;
    let base = Params(resolve(base_params(), &still.clip.base));
    let img = if sources.is_empty() {
        Frame::new(w, h)
    } else if base.is("mode", "single") {
        let n = sources.len() as i64;
        sources[wrap(js_round(base.num("a")) as i64, n) as usize].frame.clone()
    } else {
        let mut rng = base_mix_rng(still.seed);
        match gpu.and_then(|g| g.base_mix(&sources, w, h, &mut rng, &base, k)) {
            Some(f) => f,
            None => base_mix(&sources, w, h, &mut rng, &base, k),
        }
    };
    render_mixed(still, img, &sources, w, h, frame, history, previous, cache, gpu)
}

/// The rest of a render from the base mix on: the chain over `img`, with the stage cache keyed as `render_fitted`
/// keys it. A host that mixed the sources itself (on the GPU) starts here; `sources` may then be empty when no
/// effect in the chain reads them.
#[allow(clippy::too_many_arguments)]
pub fn render_mixed(
    still: &Still,
    img: Frame,
    sources: &[Source],
    w: usize,
    h: usize,
    frame: f64,
    history: Option<ChainHistory>,
    previous: Option<ChainHistory>,
    cache: Option<&ChainCache>,
    gpu: Option<&dyn Gpu>,
) -> RenderResult {
    let mut notes = BTreeMap::new();
    let chain_cache = cache.map(|c| ChainCache { store: c.store, key: mix_key(c, w, h, still), temporal_sig: c.temporal_sig.clone() });
    let out = run_chain_with(img, &still.clip.chain, still.seed, frame, sources, &mut notes, history, previous, chain_cache.as_ref(), gpu);
    RenderResult { frame: out, notes }
}

/// Effects that read a clip's sources themselves (face swap, Datamosh's motion source, Track's pin, and any source
/// picker set to a source: a pixel sort's trigger, a glitch map's map): a clip with one of these needs its sources
/// as pictures.
pub fn reads_sources(fx: &EffectInstance) -> bool {
    // Any source picker pointing at a source (-1 is "this picture").
    let picks = effect(&fx.kind).is_some_and(|d| {
        d.params.iter().any(|p| matches!(p.kind, crate::params::Kind::Source { .. }) && fx.params.get(p.key).and_then(|v| v.as_f64()).is_none_or(|v| v >= 0.0))
    });
    matches!(fx.kind.as_str(), "face" | "datamosh" | "track") || picks || crate::mask::reads_sources(&fx.params)
}

/// Where a chain keeps its stages: any key-value store of frames (a host keeps one per render session).
pub trait StageStore {
    fn get(&self, key: &str) -> Option<Frame>;
    fn set(&self, key: String, frame: &Frame);
}

/// Stage caching for a chain: the store, the key of the chain's input, and (for temporal effects, whose output
/// depends on earlier frames) a signature of everything those earlier frames depend on.
pub struct ChainCache<'a> {
    pub store: &'a dyn StageStore,
    pub key: String,
    pub temporal_sig: String,
}

/// Chain a key with more inputs (cache.ts `stageKey`): two 32-bit hashes of the key and the parts' JSON.
pub fn stage_key(prev: &str, parts: &serde_json::Value) -> String {
    let s = format!("{prev}|{parts}");
    format!("{:x}.{:x}", crate::rng::hash_str(&s), crate::rng::hash_str(&format!("~{s}")))
}

fn mix_key(c: &ChainCache, w: usize, h: usize, still: &Still) -> String {
    let base = resolve(base_params(), &still.clip.base);
    stage_key(&c.key, &serde_json::json!([w, h, still.seed, base]))
}

/// The stage key after each step of a chain (an off or unknown step keeps its input's key).
pub fn chain_keys(cache: &ChainCache, chain: &[EffectInstance], frame: f64) -> Vec<String> {
    let mut key = cache.key.clone();
    chain
        .iter()
        .map(|fx| {
            if let Some(def) = effect(&fx.kind).filter(|_| fx.on) {
                let t = if def.temporal { serde_json::json!([frame, cache.temporal_sig]) } else { serde_json::Value::Null };
                key = stage_key(&key, &serde_json::json!([fx.kind, fx.rng_key(), fx.params, fx.seed_mode.seed_index(frame), t]));
            }
            key.clone()
        })
        .collect()
}

/// The stage key of a still's chain output (the mix when the chain is empty).
pub fn still_key(still: &Still, source_frames: &[Frame], long_side: f64, frame: f64, cache: &ChainCache) -> String {
    let (w, h) = frame_size(long_side, &still.aspect, source_frames.first().map(|f| (f.width, f.height)));
    let mk = ChainCache { store: cache.store, key: mix_key(cache, w, h, still), temporal_sig: cache.temporal_sig.clone() };
    chain_keys(&mk, &still.clip.chain, frame).pop().unwrap_or(mk.key)
}

/// Run an effect chain over a frame. `frame` is the frame index seed modes count from.
pub fn run_chain(
    img: Frame,
    chain: &[EffectInstance],
    seed: f64,
    frame: f64,
    sources: &[Source],
    notes: &mut BTreeMap<String, String>,
    history: Option<ChainHistory>,
) -> Frame {
    run_chain_with(img, chain, seed, frame, sources, notes, history, None, None, None)
}

/// run_chain with `previous` (step `i`'s own output `n` frames back, when cached), a stage cache (the chain
/// starts after the last step already cached, and keeps each step's output) and a GPU: effects with kernels run
/// back to back on it, the image coming back only for a CPU effect, one whose setup reads pixels, or the end.
#[allow(clippy::too_many_arguments)]
pub fn run_chain_with(
    mut img: Frame,
    chain: &[EffectInstance],
    seed: f64,
    frame: f64,
    sources: &[Source],
    notes: &mut BTreeMap<String, String>,
    history: Option<ChainHistory>,
    previous: Option<ChainHistory>,
    cache: Option<&ChainCache>,
    gpu: Option<&dyn Gpu>,
) -> Frame {
    let k = img.width.max(img.height) as f64 / 1024.0;
    // The texture holding the current image on the GPU, and whether `img` still has its pixels.
    let mut tex: Option<GpuImage> = None;
    let mut img_current = true;
    let last = chain.iter().rposition(|fx| fx.on && effect(&fx.kind).is_some());
    let keys = cache.map(|c| chain_keys(c, chain, frame)).unwrap_or_default();
    let mut start = 0;
    if let Some(c) = cache {
        for i in (0..chain.len()).rev() {
            if let Some(hit) = c.store.get(&keys[i]) {
                img = hit;
                start = i + 1;
                break;
            }
        }
    }
    for (i, fx) in chain.iter().enumerate().skip(start) {
        let Some(def) = effect(&fx.kind) else { continue };
        if !fx.on {
            continue;
        }
        let params = Params(resolve(&def.params, &fx.params));
        let hist = history.map(|h| move |n: usize| h(i, n));
        let prev = previous.map(|h| move |n: usize| h(i, n));
        let hist_ref: Option<&dyn Fn(usize) -> Option<Frame>> = match (&hist, def.temporal) {
            (Some(h), true) => Some(h),
            _ => None,
        };
        let prev_ref: Option<&dyn Fn(usize) -> Option<Frame>> = match (&prev, def.temporal) {
            (Some(h), true) => Some(h),
            _ => None,
        };
        let mut ctx = Ctx {
            rng: instance_rng(seed, fx.rng_key(), fx.seed_mode.seed_index(frame)),
            k,
            sources,
            frame,
            history: hist_ref,
            previous: prev_ref,
            note: None,
        };
        // A masked effect: its input is kept, and its output mixed with it through the mask.
        let mask = crate::mask::of_fx(&fx.kind, &fx.params);
        let cut = fx.kind == crate::mask::CUT;
        let before = mask.as_ref().map(|_| {
            if let Some(g) = gpu {
                settle(g, &mut tex, &mut img, &mut img_current);
            }
            img.clone()
        });
        if let Some(g) = gpu.filter(|g| g.supports(&fx.kind) && !def.temporal) {
            let t = match tex.take() {
                Some(t) => t,
                None => {
                    img_current = true;
                    g.upload(&img)
                }
            };
            let needs = g.needs_input(&fx.kind);
            if needs && !img_current {
                img = g.download(&t);
            }
            let t0 = crate::timing::start();
            let next = g.apply(&t, &fx.kind, &params, &mut ctx, needs.then_some(&img));
            crate::timing::record(&fx.id, t0);
            g.release(t);
            tex = Some(next);
            img_current = false;
            if let (Some(m), Some(b)) = (&mask, &before) {
                settle(g, &mut tex, &mut img, &mut img_current);
                img = m.apply_with(b, std::mem::replace(&mut img, Frame::new(0, 0)), k, sources, cut);
                if let Some(n) = m.note.take() {
                    notes.insert(fx.id.clone(), n);
                }
            }
            // Cache the end of a GPU run (intermediate GPU steps aren't read back just to be cached).
            if let (Some(c), true) = (cache, Some(i) == last) {
                settle(g, &mut tex, &mut img, &mut img_current);
                c.store.set(keys[i].clone(), &img);
            }
            continue;
        }
        if let Some(g) = gpu {
            settle(g, &mut tex, &mut img, &mut img_current);
        }
        let t0 = crate::timing::start();
        img = (def.run)(img, &params, &mut ctx);
        if let (Some(m), Some(b)) = (&mask, &before) {
            img = m.apply_with(b, img, k, sources, cut);
            if let (Some(n), None) = (m.note.take(), &ctx.note) {
                ctx.note = Some(n);
            }
        }
        crate::timing::record(&fx.id, t0);
        if let Some(n) = ctx.note {
            notes.insert(fx.id.clone(), n);
        }
        if let Some(c) = cache {
            c.store.set(keys[i].clone(), &img);
        }
    }
    if let Some(g) = gpu {
        settle(g, &mut tex, &mut img, &mut img_current);
    }
    img
}

/// Bring the GPU's image back (if a GPU step ran since it was uploaded) and free the texture.
fn settle(g: &dyn Gpu, tex: &mut Option<GpuImage>, img: &mut Frame, current: &mut bool) {
    if let Some(t) = tex.take() {
        if !*current {
            *img = g.download(&t);
        }
        g.release(t);
        *current = true;
    }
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

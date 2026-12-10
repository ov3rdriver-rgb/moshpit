//! Comp evaluation (L2), a port of timeline.ts `renderComp`: each live track's clip (base mix and chain, seeded by
//! its clip-local frame, or its node graph) or the transition into it, through the track's insert, composited
//! bottom-up with the track's blend and opacity; returns summing their senders; frozen tracks playing their
//! proxy; then the comp's final chain or graph. Automation resolves the comp at each frame first (modulate).
//! Temporal effects read earlier frames by re-rendering them (cold), or from a session's stage cache when frames
//! play in order; carrying effects continue from their own cached output.

pub mod graph;
pub mod parallel;
pub mod transitions;

use engine::basemix::base_params;
use engine::canvas::Canvas;
use engine::generators::draw_generator;
use engine::params::{Params, resolve};
use engine::gpu::Gpu;
use engine::pipeline::{ChainCache, StageStore, chain_keys, fit_sources, frame_size, render_fitted, render_mixed, run_chain_with, stage_key, still_key};
use engine::Source;
use engine::rng::hash_str;
use engine::still::{Still, StillClip};
use engine::util::js_round;
use engine::Frame;
use graph::{GraphEnv, Linked, run_graph};
use model::jsnum::to_js_string;
use model::{EffectInstance, Obj};
use modulate::triggers::RESAMPLE_DEPTH;
use modulate::{Clip, Comp, FeatureSampler, Graph, Media, NodeSource, SourceLib, Timeline, Track, apply_automation, generator_at};
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;
use transitions::{render_transition, transition_memory};

/// Rendered pictures by key, shared within one render (and with the renders of its history).
pub type Memo = RefCell<HashMap<String, Option<Rc<Frame>>>>;

/// Where a host gets pixels.
pub trait Provider {
    /// A still image's pixels, at its own size.
    fn image(&self, m: &Media) -> Option<Frame>;
    /// Frame `index` of a video, counted at `fps` (the comp's rate) from the start of the file, scaled to `w`×`h`.
    fn video(&self, m: &Media, index: i64, fps: f64, w: usize, h: usize) -> Option<Frame>;
    /// The same video frame already placed in a `w`×`h` frame by a clip's Fit (`fit`: the resolved base mix), when
    /// the host can do that faster than scaling it to cover the frame and fitting it after (on the GPU). None: the
    /// timeline scales and fits it itself.
    fn video_fitted(&self, m: &Media, index: i64, fps: f64, w: usize, h: usize, fit: &Params) -> Option<Frame> {
        let _ = (m, index, fps, w, h, fit);
        None
    }
    /// Videos placed by a clip's Fit and combined by its mix plan, all at once (on the GPU, reading back only the
    /// result). None: the timeline fetches, fits and mixes them itself.
    fn videos_mixed(&self, videos: &[(&Media, i64)], fps: f64, w: usize, h: usize, fit: &Params, plan: &engine::basemix::MixPlan) -> Option<Frame> {
        let _ = (videos, fps, w, h, fit, plan);
        None
    }
    /// A GPU the host renders with (a session not given one by `with_gpu` uses this).
    fn gpu(&self) -> Option<&dyn Gpu> {
        None
    }
    /// The clip about to ask for video frames on this thread plays `step` frames of its source (counted at the
    /// comp's `fps`) for each comp frame: negative backwards. A host that reads video ahead follows it.
    fn playing(&self, step: f64, fps: f64) {
        let _ = (step, fps);
    }
}

// ---------- the stage cache ----------

/// A size-capped LRU of render stages (cache.ts), kept for a session: the frame after each step of a chain,
/// keyed by everything upstream of it.
pub struct StageCache {
    map: RefCell<HashMap<String, (Rc<Frame>, u64)>>,
    used: Cell<usize>,
    tick: Cell<u64>,
    pub max_bytes: usize,
    /// Stages shared with other sessions rendering the same timeline (`SharedStages`): this cache is then only
    /// a way in to them.
    shared: Option<std::sync::Arc<SharedStages>>,
}

/// Render stages shared by the sessions of several threads rendering one timeline (a player's, an export's): a
/// size-capped LRU like `StageCache`, behind a lock. An effect that reads earlier frames (Slit-scan, Stutter)
/// needs its input at each of them; with a cache a thread, a thread that jumped ahead to the next run of frames
/// had none of them and rendered them all again, every run (a 27-frame slit-scan after pixel sort played at
/// 1.5 fps). Shared, each is rendered once, by whichever thread wants it first.
pub struct SharedStages {
    inner: std::sync::Mutex<SharedInner>,
    max_bytes: usize,
    /// A stage being made is waited for, not made again beside it (`once`): on for a timeline with an effect
    /// that reads earlier frames, where every thread wants the same few dozen frames at the same moment.
    pub wait: bool,
    /// The frames playback left out (`skip`): an effect that reads one as an earlier frame takes the nearest
    /// frame that was not left out (`Render::earlier`).
    skipped: std::sync::Mutex<std::collections::BTreeSet<i64>>,
    done: std::sync::Condvar,
}

#[derive(Default)]
struct SharedInner {
    map: HashMap<String, (std::sync::Arc<Frame>, u64)>,
    used: usize,
    tick: u64,
    making: std::collections::HashSet<String>,
}

impl SharedStages {
    pub fn new(max_bytes: usize) -> std::sync::Arc<SharedStages> {
        SharedStages::waiting(max_bytes, false)
    }
    pub fn waiting(max_bytes: usize, wait: bool) -> std::sync::Arc<SharedStages> {
        std::sync::Arc::new(SharedStages { inner: Default::default(), max_bytes, wait, skipped: Default::default(), done: std::sync::Condvar::new() })
    }
    /// Playback left the main comp's frames `from..to` out.
    pub fn skip(&self, from: usize, to: usize) {
        let mut g = self.skipped.lock().unwrap_or_else(|e| e.into_inner());
        g.extend(from as i64..to as i64);
        while g.len() > 4096 {
            g.pop_first();
        }
    }
    fn skipped(&self, frame: f64) -> bool {
        self.skipped.lock().unwrap_or_else(|e| e.into_inner()).contains(&(frame as i64))
    }
    /// Whether `key` is being made by a thread now (and so would be waited for), and whether it is neither made
    /// nor being made.
    fn busy(&self, key: &str) -> (bool, bool) {
        let g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let (made, making) = (g.map.contains_key(key), g.making.contains(key));
        (making && !made, !making && !made)
    }
    /// The stage `key`: from the cache, or made by `make` and kept; while another thread is making it, this one
    /// waits for that. What a stage is made from is always earlier or lower than it (earlier frames, tracks
    /// below, steps before), so two threads never wait on each other.
    fn once(&self, key: &str, make: impl FnOnce() -> Option<Frame>) -> Option<Frame> {
        {
            let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            loop {
                if let Some(e) = g.map.get(key) {
                    let hit = e.0.clone();
                    drop(g);
                    return Some((*hit).clone());
                }
                if !g.making.contains(key) {
                    break;
                }
                g = self.done.wait(g).unwrap_or_else(|e| e.into_inner());
            }
            g.making.insert(key.to_string());
        }
        // Let go of the claim however `make` ends (a panic too), or the threads waiting would wait for ever.
        struct Claim<'a>(&'a SharedStages, &'a str);
        impl Drop for Claim<'_> {
            fn drop(&mut self) {
                self.0.inner.lock().unwrap_or_else(|e| e.into_inner()).making.remove(self.1);
                self.0.done.notify_all();
            }
        }
        let claim = Claim(self, key);
        let made = make();
        if let Some(f) = &made {
            self.set(key.to_string(), f);
        }
        drop(claim);
        made
    }
    pub fn len(&self) -> usize {
        self.inner.lock().unwrap_or_else(|e| e.into_inner()).map.len()
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    fn get(&self, key: &str) -> Option<Frame> {
        let hit = {
            let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            g.tick += 1;
            let t = g.tick;
            let e = g.map.get_mut(key)?;
            e.1 = t;
            e.0.clone()
        };
        // Copied outside the lock.
        Some((*hit).clone())
    }
    fn set(&self, key: String, frame: &Frame) {
        let bytes = frame.data.len();
        if bytes > self.max_bytes {
            return;
        }
        let made = std::sync::Arc::new(frame.clone());
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        g.tick += 1;
        let t = g.tick;
        if let Some(old) = g.map.insert(key, (made, t)) {
            g.used -= old.0.data.len();
        }
        g.used += bytes;
        while g.used > self.max_bytes {
            let Some(k) = g.map.iter().min_by_key(|e| e.1.1).map(|e| e.0.clone()) else { break };
            let e = g.map.remove(&k).unwrap();
            g.used -= e.0.data.len();
        }
    }
}

impl StageCache {
    pub fn new(max_bytes: usize) -> StageCache {
        StageCache { map: RefCell::new(HashMap::new()), used: Cell::new(0), tick: Cell::new(0), max_bytes, shared: None }
    }
    /// A way in to stages shared between threads.
    pub fn shared(stages: std::sync::Arc<SharedStages>) -> StageCache {
        StageCache { max_bytes: stages.max_bytes, shared: Some(stages), ..StageCache::new(0) }
    }
    fn touch(&self) -> u64 {
        self.tick.set(self.tick.get() + 1);
        self.tick.get()
    }
    pub fn len(&self) -> usize {
        self.shared.as_ref().map_or_else(|| self.map.borrow().len(), |s| s.len())
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

impl StageStore for StageCache {
    fn get(&self, key: &str) -> Option<Frame> {
        if let Some(s) = &self.shared {
            return s.get(key);
        }
        let t = self.touch();
        let mut m = self.map.borrow_mut();
        let e = m.get_mut(key)?;
        e.1 = t;
        Some((*e.0).clone())
    }
    fn set(&self, key: String, frame: &Frame) {
        if let Some(s) = &self.shared {
            return s.set(key, frame);
        }
        let bytes = frame.data.len();
        let t = self.touch();
        let mut m = self.map.borrow_mut();
        if let Some(old) = m.remove(&key) {
            self.used.set(self.used.get() - old.0.data.len());
        }
        if bytes > self.max_bytes {
            return;
        }
        m.insert(key, (Rc::new(frame.clone()), t));
        self.used.set(self.used.get() + bytes);
        while self.used.get() > self.max_bytes {
            let Some(k) = m.iter().min_by_key(|e| e.1.1).map(|e| e.0.clone()) else { break };
            let e = m.remove(&k).unwrap();
            self.used.set(self.used.get() - e.0.data.len());
        }
    }
}

/// Counts of frames made once among threads (`MOSHPIT_STAGE_STATS`): per kind, made / found or waited for, and
/// the milliseconds each took.
static STAGE_STATS: std::sync::Mutex<BTreeMap<String, [f64; 4]>> = std::sync::Mutex::new(BTreeMap::new());

fn stage_note(what: &str, made: bool, ms: f64) {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if *ON.get_or_init(|| std::env::var_os("MOSHPIT_STAGE_STATS").is_some()) {
        let mut g = STAGE_STATS.lock().unwrap_or_else(|e| e.into_inner());
        let e = g.entry(what.to_string()).or_insert([0.0; 4]);
        let i = if made { 0 } else { 2 };
        e[i] += 1.0;
        e[i + 1] += ms;
    }
}

/// The counts `MOSHPIT_STAGE_STATS` keeps, as a line.
pub fn stage_stats() -> String {
    let g = STAGE_STATS.lock().unwrap_or_else(|e| e.into_inner());
    g.iter().map(|(k, e)| format!("{k}: {} made ({:.0} ms each), {} found or waited for ({:.0} ms each)", e[0], e[1] / e[0].max(1.0), e[2], e[3] / e[2].max(1.0))).collect::<Vec<_>>().join("; ")
}

// ---------- clip timing ----------

/// How a clip plays its source: speed, direction, and what happens past the source's end.
#[derive(Clone, Debug, Default)]
pub struct ClipTime {
    pub speed: Option<f64>,
    pub reverse: bool,
    pub end: Option<String>,
}

impl ClipTime {
    pub fn of(c: &Clip) -> ClipTime {
        ClipTime { speed: c.speed, reverse: c.reverse, end: c.end.clone() }
    }
}

/// The source-local frame a clip-local frame plays, for a source of `n` frames from the in-point (frame-exact).
pub fn source_local(clip: Option<&ClipTime>, local: f64, n: f64) -> f64 {
    if n <= 0.0 {
        return 0.0;
    }
    let mut f = js_round(local * clip.and_then(|c| c.speed).unwrap_or(1.0));
    if clip.is_some_and(|c| c.reverse) {
        f = n - 1.0 - f;
    }
    match clip.and_then(|c| c.end.as_deref()).unwrap_or("hold") {
        "loop" => ((f % n) + n) % n,
        "ping-pong" => {
            let p = (2.0 * n - 2.0).max(1.0);
            f = ((f % p) + p) % p;
            if f >= n { p - f } else { f }
        }
        _ => f.max(0.0).min(n - 1.0),
    }
}

/// A video frame index at the comp's rate: the in-point plus the clip's playing of the rest of the video.
pub fn video_frame_index(m: &Media, in_seconds: f64, local: f64, fps: f64, clip: Option<&ClipTime>) -> f64 {
    let total = (m.video.as_ref().map(|v| v.duration).unwrap_or(0.0) * fps).floor().max(1.0);
    let from = (total - 1.0).min(js_round(in_seconds * fps).max(0.0));
    from + source_local(clip, local, total - from)
}

/// The frame of a nested comp a clip-local frame plays (the in-point is in frames).
pub fn nested_frame_of(c: &Comp, in_frames: f64, local: f64, clip: Option<&ClipTime>) -> f64 {
    let from = (c.frames - 1.0).max(0.0).min(in_frames.max(0.0));
    from + source_local(clip, local, c.frames - from)
}

/// Cover size for a source of natural size sw×sh in a W×H frame, rounded to even pixels.
pub fn cover_size(sw: f64, sh: f64, w: usize, h: usize) -> (usize, usize) {
    let sc = (w as f64 / sw).max(h as f64 / sh);
    let even = |v: f64| (js_round(v / 2.0) * 2.0).max(2.0) as usize;
    (even(sw * sc), even(sh * sc))
}

pub(crate) fn empty(w: usize, h: usize) -> Frame {
    Frame::new(w, h)
}

/// Draw a layer over a composite with a blend and an opacity (timeline.ts `composite`). An opaque normal layer on
/// nothing is the result as-is.
pub(crate) fn composite_over(acc: Option<&Frame>, layer: &Frame, blend: &str, opacity: f64, w: usize, h: usize, gpu: Option<&dyn Gpu>) -> Frame {
    if acc.is_none() && opacity >= 1.0 && blend == "normal" {
        return layer.clone();
    }
    if let (Some(a), Some(g)) = (acc, gpu) {
        if let Some(f) = g.composite(a, layer, blend, opacity) {
            return f;
        }
    }
    let mut c = match acc {
        Some(a) => Canvas::from_frame(a),
        None => Canvas::new(w, h),
    };
    let l = Canvas::from_frame(layer);
    {
        let mut x = c.ctx();
        x.set_alpha(opacity.clamp(0.0, 1.0));
        x.set_composite(if blend == "normal" { "source-over" } else { blend });
        x.draw_image(&l.pix, 0.0, 0.0);
    }
    c.to_frame()
}

/// A media clip's "base mix": its single source, placed by the clip's own fit params.
fn base_of(k: &Clip) -> Obj {
    if k.kind != "media" {
        return k.base.clone();
    }
    let own = resolve(base_params(), &k.base);
    let mut b = resolve(base_params(), json!({ "mode": "single", "a": 0 }).as_object().unwrap());
    for f in ["fit", "px", "py", "scale", "turn"] {
        b.insert(f.into(), own.get(f).cloned().unwrap_or(Value::Null));
    }
    b
}

fn key_of(f: f64) -> String {
    to_js_string(f)
}

// ---------- the session ----------

/// Options for one render: run the final chain only up to a step, share a memo, or return one track's picture.
#[derive(Default, Clone)]
pub struct RenderOpts {
    pub final_cut: Option<usize>,
    pub memo: Option<Rc<Memo>>,
    /// One track's picture (after its insert, before its blend): what freeze renders.
    pub only_track: Option<String>,
}

/// A render session over a timeline: the provider, audio features, and (when frames play in order) a stage cache.
pub struct Session<'a> {
    pub tl: &'a Timeline,
    pub provider: &'a dyn Provider,
    pub sampler: Option<&'a dyn FeatureSampler>,
    /// Effects with kernels, track blends and dissolves run here when set.
    pub gpu: Option<&'a dyn Gpu>,
    pub cache: Option<StageCache>,
    /// Render only this track's picture (freeze), not the comp.
    pub only_track: Option<String>,
    images: RefCell<HashMap<String, Option<Rc<Frame>>>>,
    /// Stills fitted to a frame size, by their key, the size and the fit.
    fits: RefCell<HashMap<String, Source>>,
}

enum Fetched {
    /// The source is gone: skip it.
    Gone,
    Got(Frame, Option<String>),
    /// Already placed by the clip's Fit (`Provider::video_fitted`).
    Fitted(Frame, Option<String>),
    /// Only the key was asked for.
    Key(Option<String>),
}

impl<'a> Session<'a> {
    pub fn new(tl: &'a Timeline, provider: &'a dyn Provider) -> Session<'a> {
        Session { tl, provider, sampler: None, gpu: provider.gpu(), cache: None, only_track: None, images: RefCell::new(HashMap::new()), fits: RefCell::new(HashMap::new()) }
    }
    /// Keep a stage cache of up to `max_bytes` across renders (frames played in order continue from it).
    pub fn with_cache(mut self, max_bytes: usize) -> Self {
        self.cache = Some(StageCache::new(max_bytes));
        self
    }
    /// Keep stages in a cache shared with other threads' sessions of this timeline.
    pub fn with_shared_cache(mut self, stages: std::sync::Arc<SharedStages>) -> Self {
        self.cache = Some(StageCache::shared(stages));
        self
    }
    pub fn with_gpu(mut self, g: Option<&'a dyn Gpu>) -> Self {
        self.gpu = g;
        self
    }
    pub fn with_sampler(mut self, s: &'a dyn FeatureSampler) -> Self {
        self.sampler = Some(s);
        self
    }
    /// Renders return one track's picture (after its insert, before its blend), as freeze renders it.
    pub fn with_only_track(mut self, track: Option<String>) -> Self {
        self.only_track = track;
        self
    }

    /// A comp at a frame, at a long side (default: the comp's).
    pub fn render(&self, comp_id: &str, frame: f64, long_side: Option<f64>) -> Result<Frame, String> {
        self.render_comp(comp_id, frame, long_side, 0, RenderOpts { only_track: self.only_track.clone(), ..RenderOpts::default() })
    }

    /// A comp's output size at a long side. "first image" takes the first source of the earliest clip.
    pub fn comp_size(&self, comp: &Comp, long_side: f64, depth: usize) -> (usize, usize) {
        let mut first = None;
        if comp.aspect == "first image" {
            let mut clips: Vec<&Clip> = comp.tracks.iter().flat_map(|t| &t.clips).collect();
            clips.sort_by(|a, b| a.start.partial_cmp(&b.start).unwrap_or(std::cmp::Ordering::Equal));
            for c in clips {
                let Some(s) = c.all_sources().into_iter().find(|s| s.below != Some(true)) else { continue };
                let size = if let Some(id) = &s.media {
                    self.tl.media(id).filter(|m| m.width > 0.0).map(|m| (m.width as usize, m.height as usize))
                } else if let Some(n) = s.comp.as_ref().and_then(|id| self.tl.comp(id)).filter(|_| depth < 8) {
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

    /// A nested comp renders at its own aspect, scaled like its parent.
    fn nested_size(&self, n: &Comp, parent: &Comp, w: usize, h: usize) -> (usize, usize) {
        let scale = w.max(h) as f64 / parent.long_side;
        self.comp_size(n, js_round(n.long_side * scale).max(8.0), 0)
    }

    /// Fit a clip's source frames to w×h under its base's fit; stills (keyed) are fitted once per session.
    fn fitted(&self, frames: &[Frame], keys: &[Option<String>], w: usize, h: usize, base: &Obj) -> Vec<Source> {
        let b = Params(resolve(base_params(), base));
        let fit = ["fit", "px", "py", "scale", "turn"].map(|k| b.0.get(k).map(|v| v.to_string()).unwrap_or_default()).join(",");
        frames
            .iter()
            .enumerate()
            .map(|(i, f)| {
                let Some(key) = keys.get(i).cloned().flatten() else { return fit_sources(std::slice::from_ref(f), w, h, &b).remove(0) };
                let k = format!("{key}|{w}x{h}|{fit}");
                if let Some(s) = self.fits.borrow().get(&k) {
                    return s.clone();
                }
                let s = fit_sources(std::slice::from_ref(f), w, h, &b).remove(0);
                let mut fits = self.fits.borrow_mut();
                if fits.len() >= 64 {
                    fits.clear();
                }
                fits.insert(k, s.clone());
                s
            })
            .collect()
    }

    fn image(&self, m: &Media) -> Option<Frame> {
        if let Some(f) = self.images.borrow().get(&m.hash) {
            return f.as_ref().map(|f| (**f).clone());
        }
        let f = match &m.generator {
            Some(g) => Some(draw_generator(&g.kind, &g.params, (m.width as usize).max(1), (m.height as usize).max(1))),
            None => self.provider.image(m),
        };
        let f = f.map(Rc::new);
        self.images.borrow_mut().insert(m.hash.clone(), f.clone());
        f.map(|f| (*f).clone())
    }

    pub fn render_comp(&self, comp_id: &str, frame: f64, long_side: Option<f64>, depth: usize, opts: RenderOpts) -> Result<Frame, String> {
        let found = self.tl.comp(comp_id).ok_or_else(|| format!("No comp {comp_id}."))?;
        let r = Render::new(self, found, frame, long_side, depth, opts.memo.clone());
        Ok(r.run(&opts))
    }
}

/// One renderComp call.
struct Render<'s, 'a> {
    s: &'s Session<'a>,
    found: &'a Comp,
    frame: f64,
    long_side: Option<f64>,
    depth: usize,
    comp: Rc<Comp>,
    w: usize,
    h: usize,
    sig: String,
    memo: Rc<Memo>,
    graph_memo: Memo,
    ats: RefCell<HashMap<String, Rc<Comp>>>,
}

impl<'s, 'a> Render<'s, 'a> {
    fn new(s: &'s Session<'a>, found: &'a Comp, frame: f64, long_side: Option<f64>, depth: usize, memo: Option<Rc<Memo>>) -> Self {
        let mut r = Render {
            s,
            found,
            frame,
            long_side,
            depth,
            comp: Rc::new(found.clone()),
            w: 0,
            h: 0,
            sig: format!("{}:{depth}", found.id),
            memo: memo.unwrap_or_default(),
            graph_memo: Memo::default(),
            ats: RefCell::new(HashMap::new()),
        };
        r.comp = r.at(frame);
        let (w, h) = s.comp_size(&r.comp, long_side.unwrap_or(r.comp.long_side), 0);
        r.w = w;
        r.h = h;
        r
    }

    /// The comp as its automation makes it at a frame.
    fn at(&self, f: f64) -> Rc<Comp> {
        let k = key_of(f);
        if let Some(c) = self.ats.borrow().get(&k) {
            return c.clone();
        }
        let tl = self.s.tl;
        let c = Rc::new(apply_automation(self.found, f, &tl.patterns, &tl.tempo, self.s.sampler, &tl.markers, SourceLib { media: &tl.media, comps: &tl.comps }));
        self.ats.borrow_mut().insert(k, c.clone());
        c
    }

    fn memo(&self, key: String, make: impl FnOnce() -> Option<Frame>) -> Option<Frame> {
        if let Some(v) = self.memo.borrow().get(&key) {
            return v.as_ref().map(|f| (**f).clone());
        }
        let v = make().map(Rc::new);
        self.memo.borrow_mut().insert(key, v.clone());
        v.map(|f| (*f).clone())
    }

    fn cache(&self) -> Option<&StageCache> {
        self.s.cache.as_ref()
    }

    /// A source's raw frame at comp frame `f` (clip-local `local`), with a stage-cache key when it has one.
    #[allow(clippy::too_many_arguments)]
    fn fetch_source(&self, s: &NodeSource, c: &Comp, local: f64, f: f64, below: Option<&Frame>, time: Option<&ClipTime>, pixels: bool, fit: Option<&Params>) -> Fetched {
        let (w, h) = (self.w, self.h);
        if s.is_composite() {
            return Fetched::Gone;
        }
        if s.is_below() {
            return if pixels { Fetched::Got(below.cloned().unwrap_or_else(|| empty(w, h)), None) } else { Fetched::Key(None) };
        }
        if let Some(mid) = &s.media {
            let Some(m) = self.s.tl.media(mid) else { return Fetched::Gone };
            let m = if m.generator.is_some() {
                generator_at(c, f, &self.s.tl.patterns, &self.s.tl.tempo, m, self.s.sampler)
            } else if m.motion.is_some() {
                modulate::motion_at(c, f, &self.s.tl.patterns, m, self.s.sampler)
            } else {
                m.clone()
            };
            if m.video.is_none() {
                let key = Some(format!(":{}", m.hash));
                if !pixels {
                    return Fetched::Key(key);
                }
                return match self.s.image(&m) {
                    Some(img) => Fetched::Got(img, key),
                    None => Fetched::Gone,
                };
            }
            let (vw, vh) = cover_size(m.width, m.height, w, h);
            let index = video_frame_index(&m, s.in_.unwrap_or(0.0), local, c.fps, time);
            self.s.provider.playing(video_frame_index(&m, s.in_.unwrap_or(0.0), local + 1.0, c.fps, time) - index, c.fps);
            // A live camera has no stage key: it shows something new every time.
            // A motion comp's automation at this frame belongs in the key too.
            let drive = if m.motion_drive.is_empty() { String::new() } else { format!(":{}", m.motion_drive.iter().map(|d| format!("{}={:?}+{:.6}", d.key, d.set, d.add)).collect::<Vec<_>>().join(",")) };
            let key = (m.origin != "live").then(|| format!("{}{drive}:{}@{}@{vw}x{vh}", m.hash, m.id, to_js_string(index)));
            if !pixels {
                return Fetched::Key(key);
            }
            if let Some(fp) = fit {
                if let Some(v) = self.s.provider.video_fitted(&m, index as i64, c.fps, w, h, fp) {
                    return Fetched::Fitted(v, key);
                }
            }
            return match self.s.provider.video(&m, index as i64, c.fps, vw, vh) {
                Some(v) => Fetched::Got(v, key),
                None => Fetched::Gone,
            };
        }
        let Some(cid) = &s.comp else { return Fetched::Gone };
        let Some(n) = self.s.tl.comp(cid) else { return Fetched::Gone };
        if !pixels {
            return Fetched::Key(None);
        }
        let (nw, nh) = self.s.nested_size(n, c, w, h);
        let nf = nested_frame_of(n, js_round(s.in_.unwrap_or(0.0)), local, time);
        match self.s.render_comp(cid, nf, Some(nw.max(nh) as f64), self.depth + 1, RenderOpts::default()) {
            Ok(f) => Fetched::Got(f, None),
            Err(_) => Fetched::Gone,
        }
    }

    /// One clip at comp frame `f`, its chain run up to step `cut`. `beyond` lets it play on past its end (under a
    /// transition). `cached_only` answers only from the stage cache.
    #[allow(clippy::too_many_arguments)]
    fn clip_image(&self, clip_id: &str, f: f64, cut: Option<usize>, below: Option<&Frame>, rdepth: usize, cached_only: bool, beyond: bool) -> Option<Frame> {
        let c = if f == self.frame { self.comp.clone() } else { self.at(f) };
        let clip = c.clip(clip_id)?;
        // At another frame (an effect's history, a time range): the tracks below as they were then.
        let under = self.under_clip(&c, clip, f, below);
        let below = if f == self.frame { below } else { under.as_ref() };
        if f < clip.start || (!beyond && f >= clip.start + clip.length) {
            return None;
        }
        let local = f - clip.start;
        let time = ClipTime::of(clip);
        let (w, h) = (self.w, self.h);
        if clip.graph.is_some() {
            if cached_only {
                return None;
            }
            let env = ClipGraph { r: self, clip_id, start: clip.start, seed: clip.seed.unwrap_or(c.seed), below, time: time.clone(), scope: format!("{}:{clip_id}", self.depth) };
            return run_graph(&env, f);
        }
        let mut frames = Vec::new();
        // Each frame's own key, so fitted stills can be kept (videos change every frame: not kept).
        let mut fkeys: Vec<Option<String>> = Vec::new();
        let mut ids: Vec<Value> = vec![json!(""), json!(clip.kind), json!(w), json!(h)];
        let mut cacheable = self.cache().is_some();
        // Sources the provider placed by the clip's Fit already (videos, on the GPU).
        let mut prefit: Vec<bool> = Vec::new();
        let fit = Params(resolve(base_params(), &base_of(clip)));
        // When every source is a video the provider can place and mix itself (on the GPU) and no effect reads the
        // sources, the mix comes back whole: the sources are only keyed here.
        let premixed = if cached_only { None } else { self.premix(clip, &c, local, &time, &fit) };
        // The tracks below as a source have a key of their own in this session (the frame, as `under_clip` keeps
        // them), so the clip's stages are cached like any clip's and effects with a memory find their earlier
        // frames when playing in order. Not with a live camera in the project: its picture at a frame changes.
        let live = self.s.tl.media.iter().any(|m| m.origin == "live");
        let under_key = (!live).then(|| c.tracks.iter().find(|t| t.clips.iter().any(|k| k.id == clip.id)).map(|t| format!("under:{}:{}:{}", self.sig, t.id, key_of(f)))).flatten();
        for s in &clip.sources {
            let fetched = match self.fetch_source(&NodeSource::of(s), &c, local, f, below, Some(&time), !cached_only && premixed.is_none(), Some(&fit)) {
                Fetched::Got(img, None) if s.below == Some(true) => Fetched::Got(img, under_key.clone()),
                Fetched::Key(None) if s.below == Some(true) => Fetched::Key(under_key.clone()),
                other => other,
            };
            match fetched {
                Fetched::Gone => continue,
                Fetched::Fitted(img, key) => {
                    frames.push(img);
                    prefit.push(true);
                    fkeys.push(None);
                    match key {
                        Some(k) => ids.push(json!(k)),
                        None => cacheable = false,
                    }
                }
                Fetched::Got(img, key) => {
                    prefit.push(false);
                    frames.push(img);
                    fkeys.push(key.clone().filter(|k| k.starts_with(':')));
                    match key {
                        Some(k) => ids.push(json!(k)),
                        None => cacheable = false,
                    }
                }
                Fetched::Key(key) => match key {
                    Some(k) => ids.push(json!(k)),
                    None => cacheable = false,
                },
            }
        }
        // A resample trigger feeds the clip's own output at its last hit back in as a source.
        if let (Some(from), true, None) = (clip.resample_from, rdepth < RESAMPLE_DEPTH, cut) {
            if !cached_only {
                let key = format!("{}:{clip_id}:resample:{}", self.depth, key_of(from));
                if let Some(r) = self.memo(key, || self.clip_image(clip_id, from, None, below, rdepth + 1, false, false)) {
                    frames.push(r);
                    fkeys.push(None);
                    prefit.push(false);
                }
            }
            ids.extend([json!("resample"), json!(from), json!(self.sig)]);
        }
        let chain: Vec<EffectInstance> = match cut {
            Some(n) => clip.chain[..n.min(clip.chain.len())].to_vec(),
            None => clip.chain.clone(),
        };
        let still = Still {
            version: 1,
            seed: clip.seed.unwrap_or(c.seed),
            long_side: w.max(h) as f64,
            aspect: format!("{w}:{h}"),
            background: c.background.clone(),
            clip: StillClip { base: base_of(clip), chain },
        };
        let cache = match (cacheable, self.cache()) {
            (true, Some(store)) => Some(ChainCache { store, key: stage_key("clip", &Value::Array(ids)), temporal_sig: self.sig.clone() }),
            _ => None,
        };
        let take = if clip.kind == "media" { 1 } else { frames.len() };
        let source_frames: Vec<Frame> = frames.into_iter().take(take).collect();
        fkeys.truncate(take);
        prefit.truncate(take);
        let long = w.max(h) as f64;
        if cached_only {
            let cache = cache?;
            return cache.store.get(&still_key(&still, &source_frames, long, local, &cache));
        }
        // A history frame already cached (a host playing in order rendered it).
        if let (Some(cache), Some(_)) = (&cache, cut) {
            if f != self.frame {
                if let Some(hit) = cache.store.get(&still_key(&still, &source_frames, long, local, cache)) {
                    return Some(hit);
                }
            }
        }
        let history = |i: usize, n: usize| {
            let get = |n: usize| {
                let g = f - n as f64;
                self.memo(format!("{}:{clip_id}:{}:{i}", self.depth, key_of(g)), || self.once("chist", json!([clip_id, g, i]), || self.clip_image(clip_id, g, Some(i), below, 0, false, false)))
            };
            self.earlier(f, n, |n| self.once_key("chist", json!([clip_id, f - n as f64, i])), get)
        };
        let previous = |i: usize, n: usize| {
            let g = f - n as f64;
            self.memo(format!("{}:{clip_id}:{}:prev:{i}", self.depth, key_of(g)), || self.clip_image(clip_id, g, Some(i + 1), below, 0, true, false))
        };
        if let Some(img) = premixed {
            return Some(render_mixed(&still, img, &[], w, h, local, Some(&history), Some(&previous), cache.as_ref(), self.s.gpu).frame);
        }
        let sources = if prefit.contains(&true) {
            source_frames
                .iter()
                .zip(&fkeys)
                .zip(&prefit)
                .map(|((fr, k), done)| if *done { Source::new(fr.clone()) } else { self.s.fitted(std::slice::from_ref(fr), std::slice::from_ref(k), w, h, &still.clip.base).remove(0) })
                .collect()
        } else {
            self.s.fitted(&source_frames, &fkeys, w, h, &still.clip.base)
        };
        Some(render_fitted(&still, sources, w, h, local, Some(&history), Some(&previous), cache.as_ref(), self.s.gpu).frame)
    }

    /// A clip's sources placed and mixed by the provider in one go, when they are all videos it can draw, nothing
    /// in the chain reads them, and the base mix has a plan (single, collage, blocks, strips).
    fn premix(&self, clip: &Clip, c: &Comp, local: f64, time: &ClipTime, fit: &Params) -> Option<Frame> {
        if clip.resample_from.is_some() || clip.chain.iter().any(|fx| fx.on && engine::pipeline::reads_sources(fx)) {
            return None;
        }
        let take = if clip.kind == "media" { 1 } else { clip.sources.len() };
        let mut videos: Vec<(Media, i64)> = vec![];
        for s in clip.sources.iter().take(take) {
            let s = NodeSource::of(s);
            let m = self.s.tl.media(s.media.as_ref()?)?;
            if m.video.is_none() || m.generator.is_some() || m.origin == "live" {
                return None;
            }
            let index = video_frame_index(m, s.in_.unwrap_or(0.0), local, c.fps, Some(time));
            if videos.is_empty() {
                self.s.provider.playing(video_frame_index(m, s.in_.unwrap_or(0.0), local + 1.0, c.fps, Some(time)) - index, c.fps);
            }
            videos.push((m.clone(), index as i64));
        }
        let (w, h) = (self.w, self.h);
        let mut rng = engine::rng::base_mix_rng(clip.seed.unwrap_or(c.seed));
        let plan = engine::basemix::mix_plan(videos.len(), w, h, &mut rng, fit, w.max(h) as f64 / 1024.0)?;
        let list: Vec<(&Media, i64)> = videos.iter().map(|(m, i)| (m, *i)).collect();
        self.s.provider.videos_mixed(&list, c.fps, w, h, fit, &plan)
    }

    /// A track's picture at comp frame `f`: its clip (or the returns' sum, or its frozen proxy) through its
    /// insert cut at step `cut`. None where nothing is live.
    fn track_image(&self, track_id: &str, f: f64, cut: Option<usize>, below: Option<&Frame>) -> Option<Frame> {
        let c = if f == self.frame { self.comp.clone() } else { self.at(f) };
        let track = c.track(track_id)?;
        let (w, h) = (self.w, self.h);
        if let Some(fr) = &track.frozen {
            if f < fr.from || f >= fr.to {
                return None;
            }
            let src = NodeSource { media: Some(fr.media.clone()), ..Default::default() };
            let Fetched::Got(img, _) = self.fetch_source(&src, &c, f - fr.from, f, None, None, true, None) else { return None };
            if img.width == w && img.height == h {
                return Some(img);
            }
            return Some(fit_sources(&[img], w, h, &cover()).remove(0).frame);
        }
        let img = if track.is_return {
            // The tracks that send to it, each at its send level, summed bottom-up. Tracks above it that mix from
            // below, and other returns above it, can't be heard.
            let order = c.live_tracks();
            let at = order.iter().position(|x| x.id == track_id).map(|i| i as i64).unwrap_or(-1);
            let mut img: Option<Frame> = None;
            for (i, tr) in order.iter().enumerate().rev() {
                let i = i as i64;
                let level = if i == at { 0.0 } else { tr.send_level(track_id) };
                if level == 0.0 || level.is_nan() {
                    continue;
                }
                if i < at && (tr.is_return || (tr.frozen.is_none() && tr.clips.iter().any(|k| k.all_sources().iter().any(|s| s.below == Some(true))))) {
                    continue;
                }
                if let Some(pic) = self.track_pic(&tr.id, f, if i < at { None } else { below }) {
                    img = Some(composite_over(img.as_ref(), &pic, "normal", level, w, h, self.s.gpu));
                }
            }
            img?
        } else {
            let clip = if f >= 0.0 { track.clip_at(f)? } else { return None };
            self.clip_picture(&c, track, clip, f, below)?
        };
        let full = track.insert();
        let chain = match cut {
            Some(n) => &full[..n.min(full.len())],
            None => full,
        };
        if !chain.iter().any(|fx| fx.on) {
            return Some(img);
        }
        // Among threads that share their frames, this frame's input to each effect that reads earlier frames
        // is kept as the earlier frame it will be for the frames after it.
        if cut.is_none() && self.waiting().is_some() {
            for (i, fx) in chain.iter().enumerate() {
                if fx.on && engine::effects::effect(&fx.kind).is_some_and(|d| d.temporal && !d.carries) {
                    self.memo(format!("{}:track:{track_id}:{}:{i}", self.depth, key_of(f)), || self.once("thist", json!([track_id, f, i]), || self.track_image(track_id, f, Some(i), below)));
                }
            }
        }
        let history = |i: usize, n: usize| {
            let get = |n: usize| {
                let g = f - n as f64;
                self.memo(format!("{}:track:{track_id}:{}:{i}", self.depth, key_of(g)), || self.once("thist", json!([track_id, g, i]), || self.track_image(track_id, g, Some(i), below)))
            };
            self.earlier(f, n, |n| self.once_key("thist", json!([track_id, f - n as f64, i])), get)
        };
        let sources = fit_sources(std::slice::from_ref(&img), w, h, &cover());
        // The insert's stages are kept by frame in the session's cache (the track's picture has no key of its
        // own; not with a live camera, whose picture at a frame changes), so an effect that carries its output
        // on (Feedback, Datamosh bleed) continues from the frame before as it does on a clip, where it used to
        // start again from its whole memory on every frame of a track.
        let live = self.s.tl.media.iter().any(|m| m.origin == "live");
        let stage = |g: f64| ChainCache { store: self.cache().unwrap(), key: stage_key("insert", &json!(["", self.sig, track_id, g, w, h])), temporal_sig: self.sig.clone() };
        let cache = (!live && self.cache().is_some()).then(|| stage(f));
        let previous = |i: usize, n: usize| {
            let g = f - n as f64;
            let at = self.at(g);
            let then = at.track(track_id)?.insert();
            chain_keys(&stage(g), then, g).get(i).and_then(|k| self.cache()?.get(k))
        };
        let previous: Option<&dyn Fn(usize, usize) -> Option<Frame>> = if cache.is_some() { Some(&previous) } else { None };
        let t0 = std::time::Instant::now();
        let out = run_chain_with(img, chain, c.seed, f, &sources, &mut BTreeMap::new(), Some(&history), previous, cache.as_ref(), self.s.gpu);
        stage_note("insert chain", true, t0.elapsed().as_secs_f64() * 1000.0);
        Some(out)
    }

    /// What a clip that takes the tracks below as a source sees at frame `g`, when that isn't the frame being
    /// rendered: those tracks composited at `g`. An effect's history used to be given this frame's picture for
    /// every earlier frame, so nothing in it moved: Datamosh bleed, Feedback, Slit-scan and Stutter did nothing
    /// first in the chain of a mosh clip over the tracks below. None for a clip with no such source.
    /// Kept in the session's cache by frame (as a transition's memory is), so playing in order composites each
    /// frame's lower tracks once: `now`, this frame's, is kept for the frames after it.
    fn under_clip(&self, c: &Comp, clip: &Clip, g: f64, now: Option<&Frame>) -> Option<Frame> {
        if g < 0.0 || !clip.all_sources().iter().any(|s| s.below == Some(true)) {
            return None;
        }
        let track = c.tracks.iter().find(|t| t.clips.iter().any(|k| k.id == clip.id))?;
        let key = stage_key("under", &json!(["", self.sig, track.id, g, self.w, self.h]));
        // A live camera's picture at a frame changes: nothing of it is kept by frame.
        let live = self.s.tl.media.iter().any(|m| m.origin == "live");
        let cache = || self.cache().filter(|_| !live);
        if g == self.frame {
            if let (Some(cache), Some(now)) = (cache(), now) {
                if !self.memo.borrow().contains_key(&key) {
                    cache.set(key.clone(), now);
                    self.memo.borrow_mut().insert(key, None);
                }
            }
            return None;
        }
        if let Some(hit) = cache().and_then(|cache| cache.get(&key)) {
            return Some(hit);
        }
        self.memo(format!("{}:under:{}:{}", self.depth, track.id, key_of(g)), || {
            let mut acc: Option<Frame> = None;
            for t in c.live_tracks().into_iter().rev() {
                if t.id == track.id {
                    break;
                }
                if let Some(img) = self.track_pic(&t.id, g, acc.as_ref()) {
                    acc = Some(composite_over(acc.as_ref(), &img, &t.blend, t.opacity, self.w, self.h, self.s.gpu));
                }
            }
            if let (Some(cache), Some(a)) = (cache(), &acc) {
                cache.set(key.clone(), a);
            }
            acc
        })
    }

    /// A track's picture with its whole insert, once per frame.
    fn track_pic(&self, track_id: &str, f: f64, below: Option<&Frame>) -> Option<Frame> {
        self.memo(format!("{}:tpic:{track_id}:{}", self.depth, key_of(f)), || self.once("tpic", json!([track_id, f]), || self.track_image(track_id, f, None, below)))
    }

    /// `make`'s frame, made once among the threads rendering this timeline when they share their stages and wait
    /// for each other (`SharedStages::wait`); otherwise just made. `what` and `id` name it within this render's
    /// comp and size. Not with a live camera in the project: its picture at a frame changes.
    fn once(&self, what: &str, id: Value, make: impl FnOnce() -> Option<Frame>) -> Option<Frame> {
        match self.waiting() {
            Some(s) => {
                let t0 = std::time::Instant::now();
                let made = std::cell::Cell::new(false);
                let out = s.once(&self.once_key(what, id), || {
                    made.set(true);
                    make()
                });
                stage_note(what, made.get(), t0.elapsed().as_secs_f64() * 1000.0);
                out
            }
            None => make(),
        }
    }
    fn waiting(&self) -> Option<&SharedStages> {
        self.cache().and_then(|c| c.shared.as_deref()).filter(|s| s.wait && !self.s.tl.media.iter().any(|m| m.origin == "live"))
    }
    fn once_key(&self, what: &str, id: Value) -> String {
        stage_key(what, &json!(["", self.sig, id, self.w, self.h, self.s.only_track]))
    }
    /// An effect's input `n` frames back (`get(n)`, keyed `key(n)`). When another thread is making it, this one
    /// first makes the later ones nobody has started (an effect asks for its earlier frames oldest first, and
    /// every thread starting a run wants the same ones): waiting in a queue for one frame at a time left eleven
    /// of twelve threads idle.
    fn earlier(&self, f: f64, n: usize, key: impl Fn(usize) -> String, get: impl Fn(usize) -> Option<Frame>) -> Option<Frame> {
        if let Some(s) = self.waiting() {
            // Playback that left frames out has not made their inputs, and making each of them for this effect
            // costs what showing them would have: playback of a slit-scan could never catch up. The nearest one
            // that playback did show stands in (in playback only; an export makes every frame).
            if self.depth == 0 && s.skipped(f - n as f64) && s.busy(&key(n)).1 {
                for d in 1..=32usize {
                    for m in [n + d, n.saturating_sub(d)] {
                        if m >= 1 && m != n && f - m as f64 >= 0.0 && !s.skipped(f - m as f64) {
                            return get(m);
                        }
                    }
                }
            }
            let mut m = n;
            while m > 1 && s.busy(&key(n)).0 {
                m -= 1;
                if s.busy(&key(m)).1 {
                    get(m);
                }
            }
        }
        get(n)
    }

    /// The live clip's picture: the clip, or the transition into it with the clip before played on.
    fn clip_picture(&self, c: &Comp, track: &Track, clip: &Clip, f: f64, below: Option<&Frame>) -> Option<Frame> {
        let i = f - clip.start;
        let Some((from, t)) = track.transition_into(clip).filter(|(_, t)| i < t.length) else {
            return self.clip_image(&clip.id, f, None, below, 0, false, false);
        };
        let b = self.clip_image(&clip.id, f, None, below, 0, false, false);
        let a = self.clip_image(&from.id, f, None, below, 0, false, true);
        let tkey = |g: f64| stage_key("transition", &json!(["", self.sig, track.id, g, self.w, self.h]));
        let (mut prev, mut b_prev) = (None, None);
        if transition_memory(&t.kind) {
            prev = self.cache().and_then(|cache| cache.get(&tkey(f - 1.0)));
            if prev.is_none() {
                let g = f - 1.0;
                prev = self.memo(format!("{}:track:{}:{}:0", self.depth, track.id, key_of(g)), || self.track_image(&track.id, g, Some(0), below));
            }
            b_prev = if i == 0.0 { prev.clone() } else { self.clip_image(&clip.id, f - 1.0, None, below, 0, false, false) };
        }
        let seed = hash_str(&format!("{}:{}:{}:{}", to_js_string(c.seed), track.id, from.id, key_of(f)));
        let img = render_transition(t, a, b, prev.as_ref(), b_prev.as_ref(), i, seed, self.s.gpu);
        if let (Some(img), Some(cache)) = (&img, self.cache()) {
            if transition_memory(&t.kind) {
                cache.set(tkey(f), img);
            }
        }
        img
    }

    fn run(&self, opts: &RenderOpts) -> Frame {
        let t0 = std::time::Instant::now();
        let out = self.run_tracks(opts);
        if self.depth == 0 {
            stage_note("frame", true, t0.elapsed().as_secs_f64() * 1000.0);
        }
        out
    }

    fn run_tracks(&self, opts: &RenderOpts) -> Frame {
        let (w, h) = (self.w, self.h);
        let comp = self.comp.clone();
        let mut acc: Option<Frame> = None;
        for track in comp.live_tracks().into_iter().rev() {
            if self.depth > 8 {
                continue;
            }
            let img = self.track_pic(&track.id, self.frame, acc.as_ref());
            if opts.only_track.as_deref() == Some(&track.id) {
                return img.unwrap_or_else(|| empty(w, h));
            }
            if let Some(img) = img {
                acc = Some(composite_over(acc.as_ref(), &img, &track.blend, track.opacity, w, h, self.s.gpu));
            }
        }
        let out = acc.unwrap_or_else(|| empty(w, h));
        if comp.final_graph.is_some() && opts.final_cut.is_none() {
            let env = FinalGraph { r: self, composite: out.clone() };
            return run_graph(&env, self.frame).unwrap_or(out);
        }
        let chain: &[EffectInstance] = match opts.final_cut {
            Some(n) => &comp.final_chain[..n.min(comp.final_chain.len())],
            None => &comp.final_chain,
        };
        if !chain.iter().any(|f| f.on) {
            return out;
        }
        let sources = fit_sources(std::slice::from_ref(&out), w, h, &cover());
        let history = |i: usize, n: usize| {
            let g = self.frame - n as f64;
            if g < 0.0 {
                return None;
            }
            self.memo(format!("{}:final:{}:{i}", self.depth, key_of(g)), || self.composite_at(g, Some(i)))
        };
        run_chain_with(out, chain, comp.seed, self.frame, &sources, &mut BTreeMap::new(), Some(&history), None, None, self.s.gpu)
    }

    /// The comp at another frame with its final chain cut at a step (sharing this render's memo).
    fn composite_at(&self, g: f64, final_cut: Option<usize>) -> Option<Frame> {
        let opts = RenderOpts { final_cut, memo: Some(self.memo.clone()), only_track: None };
        self.s.render_comp(&self.found.id, g, self.long_side, self.depth, opts).ok()
    }
}

fn cover() -> Params {
    Params(resolve(base_params(), &Obj::new()))
}

/// A clip's node graph, read through the render.
struct ClipGraph<'r, 's, 'a> {
    r: &'r Render<'s, 'a>,
    clip_id: &'r str,
    start: f64,
    seed: f64,
    below: Option<&'r Frame>,
    time: ClipTime,
    scope: String,
}

impl GraphEnv for ClipGraph<'_, '_, '_> {
    fn size(&self) -> (usize, usize) {
        (self.r.w, self.r.h)
    }
    fn seed(&self) -> f64 {
        self.seed
    }
    fn local(&self, f: f64) -> f64 {
        f - self.start
    }
    fn graph_at(&self, g: f64) -> Option<Rc<Graph>> {
        let c = if g == self.r.frame { self.r.comp.clone() } else { self.r.at(g) };
        let k = c.clip(self.clip_id)?;
        if g >= k.start && g < k.start + k.length { k.graph.clone().map(Rc::new) } else { None }
    }
    fn source(&self, s: &NodeSource, g: f64) -> Option<Frame> {
        if s.is_composite() {
            return None;
        }
        let c = if g == self.r.frame { self.r.comp.clone() } else { self.r.at(g) };
        let under = c.clip(self.clip_id).and_then(|k| self.r.under_clip(&c, k, g, self.below));
        let below = if g == self.r.frame { self.below } else { under.as_ref() };
        match self.r.fetch_source(s, &c, g - self.start, g, below, Some(&self.time), true, None) {
            Fetched::Got(f, _) => Some(f),
            _ => None,
        }
    }
    fn linked(&self, g: f64) -> Option<Linked> {
        let c = if g == self.r.frame { self.r.comp.clone() } else { self.r.at(g) };
        let k = c.clip(self.clip_id)?;
        if g < k.start || g >= k.start + k.length {
            return None;
        }
        let time = ClipTime::of(k);
        let list: Vec<_> = if k.kind == "media" { k.sources.iter().take(1).collect() } else { k.sources.iter().collect() };
        let mut sources = Vec::new();
        let under = self.r.under_clip(&c, k, g, self.below);
        let below = if g == self.r.frame { self.below } else { under.as_ref() };
        for s in list {
            match self.r.fetch_source(&NodeSource::of(s), &c, g - k.start, g, below, Some(&time), true, None) {
                Fetched::Got(f, _) => sources.push(f),
                Fetched::Gone | Fetched::Fitted(..) => {}
                Fetched::Key(_) => return None,
            }
        }
        Some(Linked { sources, base: base_of(k), chain: k.chain.clone() })
    }
    fn memo(&self) -> &Memo {
        &self.r.graph_memo
    }
    fn gpu(&self) -> Option<&dyn Gpu> {
        self.r.s.gpu
    }
    fn scope(&self) -> &str {
        &self.scope
    }
}

/// A comp's final graph: its composite sources read this frame's composite, or another frame's.
struct FinalGraph<'r, 's, 'a> {
    r: &'r Render<'s, 'a>,
    composite: Frame,
}

impl FinalGraph<'_, '_, '_> {
    fn composite(&self, g: f64) -> Option<Frame> {
        if g == self.r.frame { Some(self.composite.clone()) } else { self.r.composite_at(g, Some(0)) }
    }
}

impl GraphEnv for FinalGraph<'_, '_, '_> {
    fn size(&self) -> (usize, usize) {
        (self.r.w, self.r.h)
    }
    fn seed(&self) -> f64 {
        self.r.comp.seed
    }
    fn local(&self, f: f64) -> f64 {
        f
    }
    fn graph_at(&self, g: f64) -> Option<Rc<Graph>> {
        if g < 0.0 {
            return None;
        }
        let c = if g == self.r.frame { self.r.comp.clone() } else { self.r.at(g) };
        c.final_graph.clone().map(Rc::new)
    }
    fn source(&self, s: &NodeSource, g: f64) -> Option<Frame> {
        if !s.is_composite() {
            return None;
        }
        self.composite(g)
    }
    fn linked(&self, g: f64) -> Option<Linked> {
        if g < 0.0 {
            return None;
        }
        let c = if g == self.r.frame { self.r.comp.clone() } else { self.r.at(g) };
        let frame = self.composite(g)?;
        let base = resolve(base_params(), json!({ "mode": "single", "a": 0 }).as_object().unwrap());
        Some(Linked { sources: vec![frame], base, chain: c.final_chain.clone() })
    }
    fn memo(&self) -> &Memo {
        &self.r.graph_memo
    }
    fn gpu(&self) -> Option<&dyn Gpu> {
        self.r.s.gpu
    }
    fn scope(&self) -> &str {
        "final"
    }
}

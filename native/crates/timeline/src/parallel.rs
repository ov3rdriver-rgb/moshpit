//! Rendering a range of frames on several threads (an export), handed back in order. Each thread renders runs
//! of consecutive frames with a session of its own, so temporal effects find their history in its cache, as
//! TypeScript's export pins runs of frames to one worker. A comp with an effect that carries its own output on
//! (Feedback, Datamosh bleed) renders on one thread, in order: a run starting cold would look different.

use crate::{Provider, Session};
use engine::Frame;
use engine::effects::effect;
use modulate::{FeatureSampler, Timeline};
use std::collections::BTreeMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;

/// Whether any comp of the timeline has a temporal effect on (it reads earlier frames).
pub fn reads_history(tl: &Timeline) -> bool {
    tl.comps.iter().any(|c| c.effects().iter().any(|fx| fx.on && effect(&fx.kind).is_some_and(|d| d.temporal)))
        || tl.comps.iter().any(|c| c.final_graph.is_some() || c.tracks.iter().any(|t| t.clips.iter().any(|k| k.graph.is_some() || k.transition.is_some())))
}

/// Whether any comp of the timeline has an effect on that carries its own output on.
pub fn carries_state(tl: &Timeline) -> bool {
    tl.comps.iter().any(|c| c.effects().iter().any(|fx| fx.on && effect(&fx.kind).is_some_and(|d| d.carries)))
}

/// Frames rendered per run on one thread.
pub const RUN: usize = 8;

/// Render `frames` of a comp on up to `threads` threads, calling `sink` with each frame in order. `make`
/// builds a provider per thread. `cache_bytes` is shared out between the threads' sessions.
#[allow(clippy::too_many_arguments)]
pub fn render_frames<P: Provider>(
    tl: &Timeline,
    comp: &str,
    frames: &[f64],
    long_side: Option<f64>,
    threads: usize,
    cache_bytes: usize,
    sampler: Option<&(dyn FeatureSampler + Sync)>,
    make: &(dyn Fn() -> P + Sync),
    sink: &mut dyn FnMut(usize, Frame) -> Result<(), String>,
) -> Result<(), String> {
    render_frames_of(tl, comp, None, frames, long_side, threads, cache_bytes, sampler, make, sink)
}

/// `render_frames` of one track's picture (after its insert, before its blend) when `only_track` names one: what
/// freeze renders.
#[allow(clippy::too_many_arguments)]
pub fn render_frames_of<P: Provider>(
    tl: &Timeline,
    comp: &str,
    only_track: Option<&str>,
    frames: &[f64],
    long_side: Option<f64>,
    threads: usize,
    cache_bytes: usize,
    sampler: Option<&(dyn FeatureSampler + Sync)>,
    make: &(dyn Fn() -> P + Sync),
    sink: &mut dyn FnMut(usize, Frame) -> Result<(), String>,
) -> Result<(), String> {
    let threads = if carries_state(tl) { 1 } else { threads.max(1) };
    // Runs keep history in one session's cache; without temporal effects frames are dealt out one by one, so the
    // threads ask the decoders for neighbouring frames (a run each would make them seek back to keyframes).
    let run = if threads == 1 { frames.len().max(1) } else if reads_history(tl) { RUN } else { 1 };
    let runs: Vec<&[f64]> = frames.chunks(run).collect();
    // How far ahead of the sink runs may start: a frame or two per thread. Further ahead, renderers only take
    // CPU from the sink (an encoder), which is the in-order bottleneck.
    let window = threads * run + threads.min(4);
    let next_run = AtomicUsize::new(0);
    // The next frame the sink wants: threads don't start runs too far ahead of it, which bounds memory.
    let emitted = AtomicUsize::new(0);
    let failed: Mutex<Option<String>> = Mutex::new(None);
    let (tx, rx) = mpsc::channel::<(usize, Result<Frame, String>)>();
    std::thread::scope(|scope| {
        for _ in 0..threads {
            let tx = tx.clone();
            let (runs, next_run, emitted, failed) = (&runs, &next_run, &emitted, &failed);
            scope.spawn(move || {
                // Frames are the parallelism here: the canvas's own parallel loops run on this thread alone (a
                // one-thread pool), so render threads, their loops and the sink's encoder don't fight for cores.
                let solo = if threads > 1 { rayon::ThreadPoolBuilder::new().num_threads(1).build().ok() } else { None };
                let work = || {
                let provider = make();
                let mut session = Session::new(tl, &provider).with_cache(cache_bytes / threads).with_only_track(only_track.map(str::to_string));
                if let Some(s) = sampler {
                    session = session.with_sampler(s);
                }
                loop {
                    let r = next_run.fetch_add(1, Ordering::SeqCst);
                    if r >= runs.len() || failed.lock().unwrap().is_some() {
                        return;
                    }
                    let first = r * run;
                    while first > emitted.load(Ordering::SeqCst) + window && failed.lock().unwrap().is_none() {
                        std::thread::sleep(std::time::Duration::from_millis(2));
                    }
                    for (i, f) in runs[r].iter().enumerate() {
                        let out = session.render(comp, *f, long_side);
                        let bad = out.is_err();
                        if tx.send((first + i, out)).is_err() || bad {
                            return;
                        }
                    }
                }
                };
                match &solo {
                    Some(pool) => pool.install(work),
                    None => work(),
                }
            });
        }
        drop(tx);
        let mut pending: BTreeMap<usize, Frame> = BTreeMap::new();
        let mut next = 0;
        for (i, r) in rx {
            match r {
                Ok(f) => {
                    pending.insert(i, f);
                }
                Err(e) => {
                    *failed.lock().unwrap() = Some(e);
                    break;
                }
            }
            while let Some(f) = pending.remove(&next) {
                if let Err(e) = sink(next, f) {
                    *failed.lock().unwrap() = Some(e);
                    break;
                }
                next += 1;
                emitted.store(next, Ordering::SeqCst);
            }
            if failed.lock().unwrap().is_some() {
                break;
            }
        }
    });
    match failed.into_inner().unwrap() {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

//! Real-time playback of a comp: render threads draw the frames just ahead of the clock (each with its own
//! session, so their stage caches carry history; frames already late are skipped, never rendered), and the
//! display takes the newest frame that is due. A comp with an effect that carries its output on plays on one
//! thread, in order, as in TypeScript.

use audio::clock::{Clock, Output};
use engine::Frame;
use modulate::{FeatureSampler, Timeline};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use timeline::parallel::{RUN, carries_state, reads_history};
use timeline::{Provider, Session};

pub type MakeProvider = Arc<dyn Fn() -> Box<dyn Provider> + Send + Sync>;

pub struct Options {
    pub comp: String,
    /// First comp frame.
    pub from: usize,
    /// Long side to render at (preview size).
    pub long_side: Option<f64>,
    pub threads: usize,
    /// Loop back at the end: to `loop_from` (or `from`).
    pub looping: bool,
    /// Where playback ends (exclusive; the comp's end when None or past it).
    pub to: Option<usize>,
    /// Where a loop starts over (`from` when None).
    pub loop_from: Option<usize>,
    /// Play the sound silently (the device still drives the clock).
    pub muted: bool,
    /// Bytes of stage cache, shared out between the threads.
    pub cache_bytes: usize,
}

#[derive(Default, Debug, Clone, Copy)]
pub struct Stats {
    /// Frames shown, and frames whose time passed without a picture.
    pub shown: usize,
    pub dropped: usize,
    /// Frames skipped between two shown frames (the drops a viewer sees; `dropped` also counts frames still
    /// due but not yet shown).
    pub skipped: usize,
    pub rendered: usize,
    /// How long after its time a frame reaches the screen, on average (milliseconds).
    pub late_ms: f64,
}

struct Shared {
    /// Set once the first frame is ready (preroll): until then the threads work from `from`.
    clock: std::sync::OnceLock<Arc<Clock>>,
    ready: Mutex<BTreeMap<usize, Frame>>,
    next: AtomicUsize,
    stop: AtomicBool,
    rendered: AtomicUsize,
    /// How long a frame takes to render lately (milliseconds, a running average over the threads).
    render_ms: AtomicUsize,
    error: Mutex<Option<String>>,
}

/// How many frames past the one due a thread that is behind starts on: the frames a render takes (`ms` each
/// lately), up to what the threads may run ahead of the clock.
fn lead_frames(ms: f64, fps: f64, ahead: usize) -> usize {
    ((ms / 1000.0 * fps).ceil().max(0.0) as usize).min(ahead)
}

#[cfg(test)]
mod tests {
    use super::lead_frames;

    #[test]
    fn a_thread_behind_aims_at_the_frame_due_when_it_is_done() {
        assert_eq!(lead_frames(0.0, 24.0, 14), 0);
        assert_eq!(lead_frames(30.0, 24.0, 14), 1);
        assert_eq!(lead_frames(300.0, 24.0, 14), 8);
        // Never past what the threads may run ahead.
        assert_eq!(lead_frames(5000.0, 24.0, 14), 14);
    }
}

pub struct Player {
    pub clock: Arc<Clock>,
    shared: Arc<Shared>,
    fps: f64,
    from: usize,
    /// Where the loop starts over.
    wrap: usize,
    end: usize,
    looping: bool,
    shown: Option<usize>,
    /// The due frame at the last `take`: when it goes back, the loop has started over.
    last_due: usize,
    stats: Stats,
    threads: Vec<std::thread::JoinHandle<()>>,
}

impl Player {
    /// Start playing `opts.comp` of `tl`, with `audio` (the comp's mixdown at 48 kHz stereo, from frame 0).
    pub fn start(tl: Arc<Timeline>, opts: Options, make: MakeProvider, sampler: Option<Arc<dyn FeatureSampler + Send + Sync>>, audio: Option<Arc<[Vec<f32>; 2]>>) -> Result<Player, String> {
        let comp = tl.comp(&opts.comp).ok_or_else(|| format!("No comp {}.", opts.comp))?;
        let frames = comp.frames.max(1.0) as usize;
        let (fps, end) = (comp.fps, opts.to.map_or(frames, |t| t.clamp(1, frames)));
        let from = opts.from.min(end - 1);
        let wrap = opts.loop_from.map_or(from, |w| w.min(from));
        let shared = Arc::new(Shared { clock: std::sync::OnceLock::new(), ready: Mutex::new(BTreeMap::new()), next: AtomicUsize::new(from), stop: AtomicBool::new(false), rendered: AtomicUsize::new(0), render_ms: AtomicUsize::new(0), error: Mutex::new(None) });
        let carries = carries_state(&tl);
        let threads = if carries { 1 } else { opts.threads.max(1) };
        let run = if carries { 1 } else if reads_history(&tl) { RUN.min(4) } else { 1 };
        let ahead = threads * run + 2;
        let mut handles = vec![];
        // One cache of stages for every render thread: an effect's earlier frames are rendered once.
        let stages = timeline::SharedStages::waiting(opts.cache_bytes, reads_history(&tl));
        for _ in 0..threads {
            let (tl, make, sampler, shared, stages) = (tl.clone(), make.clone(), sampler.clone(), shared.clone(), stages.clone());
            let (comp, long, cache, looping) = (opts.comp.clone(), opts.long_side, opts.cache_bytes / threads, opts.looping);
            handles.push(std::thread::spawn(move || {
                // With many frames in flight their loops stay on their own threads (no oversubscription); with a few,
                // each frame's loops use every core, so frames finish sooner.
                let solo = if threads > 4 { rayon::ThreadPoolBuilder::new().num_threads(1).build().ok() } else { None };
                let work = || {
                    let provider = make();
                    let _ = cache;
                    let mut session = Session::new(&tl, provider.as_ref()).with_shared_cache(stages.clone());
                    if let Some(s) = &sampler {
                        session = session.with_sampler(s.as_ref());
                    }
                    while !shared.stop.load(Ordering::Relaxed) {
                        let due = shared.clock.get().map_or(from, |c| (c.now() * fps).floor() as usize);
                        let due = if looping && due >= end { wrap + (due - wrap) % (end - wrap).max(1) } else { due };
                        // Take the next run; frames whose time has passed are skipped. Behind the clock, the run taken
                        // is the one that will be due when it is rendered, not the one due now: a frame that takes
                        // 300 ms started at its own time is seven frames late when it is done, every time (a heavy
                        // chain over a clip played backwards at twice the speed showed 4 fps of the 24 it rendered,
                        // each frame a third of a second after its time).
                        let lead = lead_frames(shared.render_ms.load(Ordering::Relaxed) as f64, fps, ahead);
                        let mut start = shared.next.load(Ordering::SeqCst);
                        loop {
                            let want = if start < due { (due + lead).min(end.saturating_sub(1)).max(due) } else { start };
                            let want = if want >= end && looping { wrap } else { want };
                            match shared.next.compare_exchange(start, want + run, Ordering::SeqCst, Ordering::SeqCst) {
                                Ok(_) => {
                                    if want > start {
                                        stages.skip(start, want);
                                    }
                                    start = want;
                                    break;
                                }
                                Err(cur) => start = cur,
                            }
                        }
                        if start >= end {
                            std::thread::sleep(std::time::Duration::from_millis(5));
                            continue;
                        }
                        // Too far ahead of the clock: wait (the clock catches up).
                        while start > due + ahead && !shared.stop.load(Ordering::Relaxed) {
                            std::thread::sleep(std::time::Duration::from_millis(2));
                            let d = shared.clock.get().map_or(from, |c| (c.now() * fps).floor() as usize);
                            if d + ahead >= start || (looping && d >= end) {
                                break;
                            }
                        }
                        for f in start..(start + run).min(end) {
                            let t0 = std::time::Instant::now();
                            match session.render(&comp, f as f64, long) {
                                Ok(img) => {
                                    let ms = t0.elapsed().as_secs_f64() * 1000.0;
                                    let was = shared.render_ms.load(Ordering::Relaxed) as f64;
                                    shared.render_ms.store(if was == 0.0 { ms } else { was + (ms - was) / 8.0 }.round() as usize, Ordering::Relaxed);
                                    shared.ready.lock().unwrap().insert(f, img);
                                    shared.rendered.fetch_add(1, Ordering::Relaxed);
                                }
                                Err(e) => {
                                    *shared.error.lock().unwrap() = Some(e);
                                    shared.stop.store(true, Ordering::Relaxed);
                                }
                            }
                        }
                    }
                };
                match &solo {
                    Some(p) => p.install(work),
                    None => work(),
                }
            }));
        }
        // Preroll: the clock (and the sound) start when the first frame of each thread is ready (cold threads are
        // slow on their first frame), or after three seconds.
        let t = std::time::Instant::now();
        let first: Vec<usize> = (from..(from + threads * run).min(end)).collect();
        while !first.iter().all(|f| shared.ready.lock().unwrap().contains_key(f)) && shared.error.lock().unwrap().is_none() && t.elapsed().as_secs_f64() < 3.0 {
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        let samples = |f: usize| (f as f64 / fps * 48000.0) as usize;
        let output = audio.and_then(|a| Output::start(a, samples(from), opts.muted, opts.looping.then(|| (samples(wrap), samples(end)))));
        let clock = Arc::new(Clock::new(from as f64 / fps, output));
        let _ = shared.clock.set(clock.clone());
        Ok(Player { clock, shared, fps, from, wrap, end, looping: opts.looping, shown: None, last_due: from, stats: Stats::default(), threads: handles })
    }

    /// The comp frame the clock is on.
    pub fn due(&self) -> usize {
        let d = (self.clock.now() * self.fps).floor() as usize;
        if self.looping && d >= self.end { self.wrap + (d - self.wrap) % (self.end - self.wrap).max(1) } else { d.min(self.end) }
    }

    pub fn finished(&self) -> bool {
        !self.looping && self.due() >= self.end
    }

    /// The newest frame that is due, if it's new since the last call (older ready frames are discarded).
    pub fn take(&mut self) -> Option<(usize, Frame)> {
        let due = self.due();
        if self.looping && due < self.last_due {
            // The loop started over: frames of the last pass still waiting are stale.
            self.shown = None;
            let mut ready = self.shared.ready.lock().unwrap();
            let old: Vec<usize> = ready.range(due + 1..).filter(|(k, _)| **k >= self.last_due).map(|(k, _)| *k).collect();
            for k in old {
                ready.remove(&k);
            }
        }
        self.last_due = due;
        let mut ready = self.shared.ready.lock().unwrap();
        let pick = ready.range(..=due).next_back().map(|(k, _)| *k)?;
        if self.shown.is_some_and(|s| pick <= s) {
            return None;
        }
        let frame = ready.remove(&pick)?;
        // Frames just before the shown one are late: gone. (Far before it are the next pass's, when looping.)
        let stale: Vec<usize> = ready.range(pick.saturating_sub(16)..pick).map(|(k, _)| *k).collect();
        for k in stale {
            ready.remove(&k);
        }
        if let Some(s) = self.shown {
            self.stats.skipped += pick.saturating_sub(s + 1);
        }
        self.shown = Some(pick);
        self.stats.shown += 1;
        let late = (self.clock.now() - pick as f64 / self.fps).max(0.0) * 1000.0;
        if late < 1000.0 {
            self.stats.late_ms += (late - self.stats.late_ms) / self.stats.shown as f64;
        }
        Some((pick, frame))
    }

    /// Shown frames, and dropped ones: every frame time the clock has passed since the start without a picture.
    pub fn stats(&self) -> Stats {
        let elapsed = ((self.clock.now() - self.from as f64 / self.fps) * self.fps).floor().max(0.0) as usize;
        Stats { rendered: self.shared.rendered.load(Ordering::Relaxed), dropped: elapsed.saturating_sub(self.stats.shown), ..self.stats }
    }

    pub fn error(&self) -> Option<String> {
        self.shared.error.lock().unwrap().clone()
    }

    pub fn stop(mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
        for h in self.threads.drain(..) {
            let _ = h.join();
        }
    }
}

//! Media (L2): decoding through FilmCraft's codecs (MP4/MOV, Matroska and the rest, H.264, HEVC, ProRes, VP9,
//! AV1; AAC, MP3, FLAC, WAV…), the audio mixdown of a comp, and export: H.264 + AAC in MP4, ProRes 4444 with
//! alpha + PCM in MOV, PNG sequences. No ffmpeg.

pub mod camera;
pub mod export;
pub mod hwenc;
pub mod mix;
pub mod mosh;
pub mod webm;
pub mod yuv;

use engine::Frame;
use engine::canvas::Canvas;
pub use filmcraft_frame::{Chroma, PixelData, VideoFrame};
use filmcraft_media::{FrameRequest, SharedSource};
use filmcraft_time::Tick;
use std::collections::HashMap;
use std::path::Path;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex, OnceLock};

/// Open media files by path, each opened once.
#[derive(Default)]
pub struct Library {
    sources: Mutex<HashMap<String, Arc<OnceLock<Result<SharedSource, String>>>>>,
    /// Video frames decoded and scaled ahead (`video_frame_ahead`), by (path, frame, width, height), and the
    /// readers making them.
    ahead: Mutex<Ahead>,
    /// Woken whenever a reader finishes a frame or stops.
    made: std::sync::Condvar,
}

/// What a reader makes: a frame scaled to a size as RGBA, or the decoded picture as it comes (YUV planes, for
/// the GPU to convert and place).
#[derive(Clone)]
enum Made {
    Rgba(Frame),
    Raw(Arc<VideoFrame>),
}

type Slot = Arc<OnceLock<Result<Made, String>>>;
/// (path, frame, width, height, raw): a raw lane's size is the picture's own (for the memory count).
type AheadKey = (String, i64, usize, usize, bool);
type LaneKey = (String, usize, usize, bool);

/// Frames made ahead (oldest first, so the oldest go first) and one reader per file and size.
#[derive(Default)]
struct Ahead {
    slots: HashMap<AheadKey, Slot>,
    order: VecDeque<AheadKey>,
    bytes: usize,
    lanes: HashMap<LaneKey, Lane>,
}

/// A file's reader: it decodes `next`, then the frames after it, up to `until`. It follows the frames asked for:
/// the range of the latest (`lo`..`hi`, at most `RECENT` wide, so it moves with them either way) and which way
/// they go (`dir`: up for each new highest, down for each new lowest). Played backwards (a ping-pong clip end, a
/// reversed clip) it decodes a stretch below the frames asked for at a time, in order, from the stretch's own key
/// frame (`back`: the lowest frame asked of it so far), rather than starting again from a key frame for every
/// frame. `stride` is the step between new highest frames (a clip at twice the speed asks for every other one),
/// and it reads ahead that many times further.
struct Lane {
    next: i64,
    until: i64,
    running: bool,
    lo: i64,
    hi: i64,
    dir: i32,
    back: Option<i64>,
    stride: i64,
    /// The step between new lowest frames, played backwards (a clip at twice the speed: 2). A stretch is that
    /// many times longer and only every `step`-th frame of it is made, so it lasts as long in playback, starts
    /// as far ahead of the frames asked for, and takes the same memory as at normal speed.
    down: i64,
    step: i64,
    /// With the clip's own step known (`hint`): the whole number of frames between the ones asked for and which
    /// of them they are (frame mod step), while every request agrees; `mixed` once two disagree (two clips on
    /// one file out of step), and then every frame is made.
    phase: Option<(i64, i64)>,
    mixed: bool,
    /// The clip said which way it plays.
    told: bool,
    /// Played backwards: the highest frame the stretches decoded so far reach.
    top: Option<i64>,
}

impl Lane {
    fn at(n: i64, running: bool) -> Lane {
        Lane { next: n, until: n, running, lo: n, hi: n, dir: 0, back: None, stride: 1, down: 1, step: 1, phase: None, mixed: false, told: false, top: None }
    }
    /// It's still making frames it was asked for.
    fn busy(&self) -> bool {
        self.running && self.next <= self.until
    }
    /// Played backwards: mostly new lowest frames, over more than the spread of render threads starting at once
    /// (a dozen threads asking for their first frames in no order can make four new lowest frames in a row, and
    /// a start taken for playing backwards decoded stretches below the frames and left the threads to decode
    /// their own from the key frame: thirty restarts starting a clip of four videos, at 4 fps).
    fn backwards(&self) -> bool {
        self.dir >= 4 && (self.told || self.hi - self.lo > BACK_SPAN / 2 + 4)
    }
    /// The clip asking plays `step` of this file's frames for each of its own (negative: backwards). The steps
    /// and the direction then come from that, not from guessing at the order frames are asked in: render
    /// threads that each draw four frames in a row start a dozen runs at once, in no order, and a start inside
    /// the backwards half of a ping-pong clip looked like playing forwards with a stride of 4.
    fn tell(&mut self, n: i64, step: f64) {
        if !step.is_finite() || step.abs() < 0.01 {
            return;
        }
        self.told = true;
        let wide = (step.abs().ceil() as i64).clamp(1, 8);
        if step < 0.0 {
            (self.down, self.dir) = (wide, (self.dir + 2).min(8));
        } else {
            (self.stride, self.dir) = (wide, (self.dir - 2).max(-8));
        }
        // Whole steps of two or more: only those frames are wanted, while every clip asking agrees which.
        let k = step.abs().round() as i64;
        if k >= 2 && (step.abs() - k as f64).abs() < 1e-6 && !self.mixed {
            let at = n.rem_euclid(k);
            match self.phase {
                Some(p) if p != (k, at) => (self.mixed, self.phase) = (true, None),
                _ => self.phase = Some((k, at)),
            }
        } else {
            (self.mixed, self.phase) = (self.mixed || self.phase.is_some(), None);
        }
    }
    /// The step a reader takes from `next` (moved up to a wanted frame first).
    fn stepping(&mut self) {
        self.step = match self.phase {
            Some((k, at)) => {
                self.next += (at - self.next).rem_euclid(k);
                k
            }
            None => 1,
        };
    }
    /// Frame `n` was asked for: the range, direction and stride follow it.
    fn observe(&mut self, n: i64) {
        let told = self.told;
        if n > self.hi {
            // Out of order the steps vary; the stride follows the smallest, creeping up one at a time.
            let step = (n - self.hi).min(4);
            if !told {
                self.stride = if step <= self.stride { step } else { self.stride + 1 };
                self.dir = (self.dir - 1).max(-8);
            }
            self.hi = n;
            self.lo = self.lo.max(n - RECENT * self.stride);
        } else if n < self.lo {
            let step = (self.lo - n).min(4);
            if !told {
                self.down = if step <= self.down { step } else { self.down + 1 };
                self.dir = (self.dir + 1).min(8);
            }
            self.lo = n;
            self.hi = self.hi.min(n + RECENT * self.down);
        }
    }
}

#[cfg(test)]
mod lane_tests {
    use super::*;

    fn after(order: impl IntoIterator<Item = i64>) -> Lane {
        let mut it = order.into_iter();
        let mut l = Lane::at(it.next().unwrap(), false);
        for n in it {
            l.observe(n);
        }
        l
    }

    #[test]
    fn a_jumbled_start_is_forwards() {
        // Twelve render threads' first frames arriving last first, then playing on.
        assert!(!after((100..112).rev()).backwards());
        assert!(!after((100..112).rev().chain(112..140)).backwards());
    }

    #[test]
    fn playing_backwards_is_seen() {
        assert!(after((0..100).rev()).backwards());
        // At twice the speed too.
        assert!(after((0..100).rev().step_by(2)).backwards());
    }

    #[test]
    fn a_frame_waited_for_stays_when_memory_is_full() {
        let mut a = Ahead::default();
        // 1080x1920 RGBA frames: 8 MB each, so about a hundred fit.
        let key = |n: i64| ("v.mp4".to_string(), n, 1080, 1920, false);
        let waited = a.slot(key(0));
        let made = a.slot(key(1));
        let _ = made.set(Err(String::new()));
        drop(made);
        for n in 2..1000 {
            let s = a.slot(key(n));
            let _ = s.set(Err(String::new()));
        }
        // The frame waited for is the same slot still; a made one as old is gone.
        assert!(Arc::ptr_eq(&a.slot(key(0)), &waited));
        assert!(!a.slots.contains_key(&key(1)));
        assert!(a.bytes <= keep_bytes() + bytes_of(&key(0)));
    }

    #[test]
    fn the_stride_follows_the_speed() {
        assert_eq!(after(0..50).stride, 1);
        assert_eq!(after((0..100).step_by(2)).stride, 2);
        // Out of order at normal speed it stays small.
        assert!(after([0, 2, 1, 4, 3, 5, 7, 6, 8, 9, 11, 10, 12]).stride <= 2);
        // Told the clip's step, a jumbled start inside a backwards stretch is backwards at once, at that step,
        // and only the frames in step are made.
        let mut l = Lane::at(94, false);
        for n in [102, 134, 126, 110, 118, 142, 150] {
            l.tell(n, -2.0);
            l.observe(n);
        }
        assert!(l.backwards());
        assert_eq!((l.down, l.phase), (2, Some((2, 0))));
        l.next = 95;
        l.stepping();
        assert_eq!((l.next, l.step), (96, 2));
        // A clip out of step with it on the same file: every frame again.
        l.tell(97, -2.0);
        l.stepping();
        assert_eq!((l.mixed, l.phase, l.step), (true, None, 1));
        // A step that isn't whole (a 30 fps file in a 24 fps comp) never skips.
        let mut l = Lane::at(0, false);
        l.tell(0, 2.5);
        assert_eq!((l.stride, l.phase), (3, None));
        // Backwards it has a step of its own.
        assert_eq!(after((0..100).rev()).down, 1);
        assert_eq!(after((0..100).rev().step_by(2)).down, 2);
        assert_eq!(after((0..200).rev().step_by(3)).down, 3);
    }
}

impl Ahead {
    /// The slot for a frame (new and empty if there isn't one), dropping the oldest past the memory cap.
    fn slot(&mut self, key: AheadKey) -> Slot {
        if let Some(s) = self.slots.get(&key) {
            return s.clone();
        }
        let s: Slot = Arc::new(OnceLock::new());
        self.bytes += bytes_of(&key);
        self.slots.insert(key.clone(), s.clone());
        self.order.push_back(key);
        // Oldest first, but never a frame a render thread is waiting for that isn't made yet (it holds the slot).
        let mut kept = 0;
        while self.bytes > keep_bytes() && self.order.len() > 8 + kept {
            let Some(old) = self.order.pop_front() else { break };
            let waited = self.slots.get(&old).is_some_and(|s| s.get().is_none() && Arc::strong_count(s) > 1);
            if waited {
                self.order.push_back(old);
                kept += 1;
                continue;
            }
            self.bytes -= bytes_of(&old);
            self.slots.remove(&old);
            count(5);
        }
        s
    }
}

/// What a frame made ahead takes (raw pictures: 8-bit 4:2:0, about 1.5 bytes a pixel).
fn bytes_of(k: &AheadKey) -> usize {
    if k.4 { k.2 * k.3 * 3 / 2 } else { k.2 * k.3 * 4 }
}

/// The read-ahead's threads: one per file being read at once (a clip of several videos, the same videos on
/// several tracks), up to one per core. Each mostly waits on FilmCraft's own decode threads, so they cost little;
/// with fewer threads than files, a file waited for its turn while the frame needing it stalled (a clip of four
/// videos on three threads played at half speed).
fn ahead_pool() -> &'static rayon::ThreadPool {
    static P: OnceLock<rayon::ThreadPool> = OnceLock::new();
    P.get_or_init(|| {
        let n = std::thread::available_parallelism().map_or(8, |n| n.get()).max(8);
        rayon::ThreadPoolBuilder::new().num_threads(n).thread_name(|i| format!("read-ahead {i}")).build().expect("read-ahead threads")
    })
}

/// What the read-ahead did, for `cli play --headless` with MOSHPIT_AHEAD_STATS set: frames its readers made,
/// frames render threads made themselves (each a decoder restart), lanes started over (jumps), readers stepped
/// back or moved on, backward stretches, and frames dropped for memory.
pub static STATS: [std::sync::atomic::AtomicU64; 6] = [const { std::sync::atomic::AtomicU64::new(0) }; 6];
fn count(i: usize) {
    STATS[i].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}
pub fn ahead_stats() -> String {
    let v: Vec<u64> = STATS.iter().map(|s| s.load(std::sync::atomic::Ordering::Relaxed)).collect();
    format!("read-ahead: {} frames by readers, {} by render threads, {} lanes started over, {} reader moves, {} backward stretches, {} dropped for memory", v[0], v[1], v[2], v[3], v[4], v[5])
}

/// How far past the latest frame asked for a reader decodes, and the memory frames made ahead may take.
const READ_AHEAD: i64 = 8;
/// Frames decoded at a time when played backwards (more than a usual key frame interval, so a stretch costs one
/// restart), and how wide the range of recent frames asked for is kept.
const BACK_SPAN: i64 = 24;
const RECENT: i64 = 32;
/// The memory frames made ahead may take: an eighth of the machine's (768 MB at least, 3 GB at most;
/// MOSHPIT_FRAME_MEMORY_MB sets it). A clip of four 1080×1920 videos at twice the speed under a chain that reads
/// history has about 100 frames of each in flight (twelve threads, four frames in a row each, two video frames a
/// frame): 1.2 GB decoded. With 768 MB whatever the machine, frames were dropped before they were drawn and
/// decoded again, and playback fell to 4 fps.
fn keep_bytes() -> usize {
    static B: OnceLock<usize> = OnceLock::new();
    *B.get_or_init(|| {
        let mb = std::env::var("MOSHPIT_FRAME_MEMORY_MB").ok().and_then(|v| v.parse::<usize>().ok()).filter(|m| *m >= 64);
        mb.map_or_else(|| (physical_memory() / 8).clamp(768 << 20, 3 << 30), |m| m << 20)
    })
}

/// The machine's memory in bytes (0 when it can't be asked).
#[cfg(windows)]
fn physical_memory() -> usize {
    #[repr(C)]
    struct Status {
        length: u32,
        load: u32,
        total_phys: u64,
        rest: [u64; 6],
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GlobalMemoryStatusEx(status: *mut Status) -> i32;
    }
    let mut s = Status { length: std::mem::size_of::<Status>() as u32, load: 0, total_phys: 0, rest: [0; 6] };
    // SAFETY: `s` is a MEMORYSTATUSEX with its length set, as the call asks.
    if unsafe { GlobalMemoryStatusEx(&mut s) } != 0 { s.total_phys as usize } else { 0 }
}
#[cfg(not(windows))]
fn physical_memory() -> usize {
    0
}

thread_local! {
    /// The step the next frame asked for on this thread belongs to (`playing`).
    static STEP: std::cell::Cell<Option<f64>> = const { std::cell::Cell::new(None) };
}

/// Say how the clip about to ask for a video frame on this thread plays it: `seconds` of the file for each frame
/// of the comp (negative: backwards). The read-ahead then knows the direction and the stride without guessing.
pub fn playing(seconds: f64) {
    STEP.with(|s| s.set(Some(seconds)));
}
impl Library {
    pub fn new() -> Library {
        Library::default()
    }

    /// Open a file. When FilmCraft can't decode its picture (MPEG-4 Part 2, WMV, …) and an ffmpeg is available,
    /// it is transcoded once to a ProRes LT proxy (with its sound) and the proxy opens instead (NATIVE-PLAN §5.9).
    ///
    /// Threads opening the same file at once wait for one of them: each used to open and probe it (a decode from
    /// its first key frame) and all but one were thrown away, which made starting playback on twelve render
    /// threads decode a clip's videos twelve times over.
    pub fn open(&self, path: &str) -> Result<SharedSource, String> {
        let once = self.sources.lock().unwrap().entry(path.to_string()).or_default().clone();
        once.get_or_init(|| self.open_now(path)).clone()
    }

    fn open_now(&self, path: &str) -> Result<SharedSource, String> {
        let direct = open_streaming(Path::new(path)).map_err(|e| format!("{path}: {e}"));
        let s = match direct {
            Ok(src) if decodable(&src) => Ok(src),
            other => {
                let why = match &other {
                    Ok(_) => format!("{path}: no decoder for its video"),
                    Err(e) => e.clone(),
                };
                match proxy::make(path) {
                    Ok(Some(p)) => open_streaming(&p).map_err(|e| format!("{path} (proxy {}): {e}", p.display())),
                    Ok(None) => Err(format!("{why}. An ffmpeg that can write ProRes or DNxHD (on the PATH, or set MOSHPIT_FFMPEG) opens it through a proxy")),
                    Err(e) => Err(format!("{why}; making a proxy failed: {e}")),
                }
            }
        };
        s
    }

    /// The video frame shown at `seconds` (the nearest frame, as ffmpeg's fps filter picks), as straight RGBA8
    /// scaled to w×h.
    pub fn video_frame(&self, path: &str, seconds: f64, w: usize, h: usize) -> Result<Frame, String> {
        let src = self.open(path)?;
        let info = src.info();
        let rate = info.video.as_ref().map(|v| v.frame_rate.num as f64 / v.frame_rate.den.max(1) as f64).filter(|r| *r > 0.0).unwrap_or(25.0);
        let t = (seconds + 0.5 / rate).max(0.0);
        let vf = src.video_frame(FrameRequest::full(Tick::from_seconds_f64(t))).map_err(|e| format!("{path}: {e}"))?;
        let f = Frame::from_data(vf.width as usize, vf.height as usize, vf.to_rgba8());
        Ok(if f.width == w && f.height == h { f } else { scale(&f, w, h) })
    }

    /// As `video_frame`, through one reader per file and size that decodes its frames in order, a few ahead of the
    /// latest asked for, on threads of its own. Renders of several frames at once (playback and export render in
    /// parallel) then don't make one decoder jump back and forth (asked out of order, it starts again from a key
    /// frame), and a clip of several videos decodes them side by side.
    pub fn video_frame_ahead(self: &Arc<Self>, path: &str, seconds: f64, w: usize, h: usize) -> Result<Frame, String> {
        match self.ahead(path, seconds, Some((w, h)))? {
            Made::Rgba(f) => Ok(f),
            Made::Raw(_) => Err("read-ahead mixed up its frames".into()),
        }
    }

    /// The decoded picture shown at `seconds` as it comes from the decoder (planar YUV for most video), read ahead
    /// as `video_frame_ahead` does: for the GPU, which converts and places it in one pass.
    pub fn video_raw_ahead(self: &Arc<Self>, path: &str, seconds: f64) -> Result<Arc<VideoFrame>, String> {
        match self.ahead(path, seconds, None)? {
            Made::Raw(v) => Ok(v),
            Made::Rgba(_) => Err("read-ahead mixed up its frames".into()),
        }
    }

    /// The decoded picture shown at `seconds`, as it comes.
    pub fn video_raw(&self, path: &str, seconds: f64) -> Result<Arc<VideoFrame>, String> {
        let src = self.open(path)?;
        let rate = rate_of(&src);
        let t = (seconds + 0.5 / rate).max(0.0);
        src.video_frame(FrameRequest::full(Tick::from_seconds_f64(t))).map_err(|e| format!("{path}: {e}"))
    }

    fn make(&self, path: &str, n: i64, rate: f64, size: Option<(usize, usize)>) -> Result<Made, String> {
        let s = n as f64 / rate;
        match size {
            Some((w, h)) => self.video_frame(path, s, w, h).map(Made::Rgba),
            None => self.video_raw(path, s).map(Made::Raw),
        }
    }

    fn ahead(self: &Arc<Self>, path: &str, seconds: f64, size: Option<(usize, usize)>) -> Result<Made, String> {
        let src = self.open(path)?;
        let rate = rate_of(&src);
        // The clip's step in this file's frames, when the caller said (`playing`).
        let step = STEP.with(|s| s.take()).map(|s| s * rate);
        // The frame `video_frame` picks for `seconds`.
        let n = ((seconds + 0.5 / rate).max(0.0) * rate).floor() as i64;
        let (w, h) = size.unwrap_or_else(|| src.info().video.as_ref().map_or((1920, 1080), |v| (v.width as usize, v.height as usize)));
        let lane: LaneKey = (path.to_string(), w, h, size.is_none());
        let mut a = self.ahead.lock().unwrap_or_else(|e| e.into_inner());
        let key: AheadKey = (path.to_string(), n, w, h, size.is_none());
        loop {
            // Looked up again on every wake: the slot may have been dropped for memory while this waited, and the
            // reader then fills a new one (waiting on the old one, it sent the reader back for this frame again
            // and again, for ever: a clip at twice the speed with a slow chain filled the cap and hung).
            let slot = a.slot(key.clone());
            let coming = self.want(&mut a, &lane, n, rate, slot.get().is_some(), step);
            if let Some(v) = slot.get() {
                return v.clone();
            }
            // The reader won't make this frame (it has gone past it, or it was dropped for memory): made here
            // instead.
            if !coming {
                drop(a);
                return slot.get_or_init(|| {
                    count(1);
                    self.make(path, n, rate, size)
                }).clone();
            }
            a = self.made.wait(a).unwrap_or_else(|e| e.into_inner());
        }
    }

    /// Tells a file's reader frame `n` is wanted (`made`: it is already), starting it if it's idle; true if it
    /// will make that frame (or, played backwards, the stretch with it once it's done with the one it is on).
    /// Played forwards it decodes up to a few frames past the latest asked for; a frame asked for behind it that
    /// isn't made (render threads start out of order) steps it back, as the reader is the only one that should
    /// decode a file: FilmCraft decodes a frame asked for while another is decoding the same file on a decoder
    /// of its own, from the key frame (twelve render threads starting playback made twelve restarts a file).
    /// A jump (a seek, a loop back) moves it there.
    fn want(self: &Arc<Self>, a: &mut Ahead, lane: &LaneKey, n: i64, rate: f64, made: bool, step: Option<f64>) -> bool {
        let l = a.lanes.entry(lane.clone()).or_insert_with(|| Lane::at(n, false));
        // A jump: further than the frames in flight spread (twice as far in a clip at twice the speed).
        let wide = l.stride.max(l.down);
        if n > l.hi + (RECENT + 2 * BACK_SPAN) * wide || n < l.lo - (RECENT + 2 * BACK_SPAN) * wide {
            // The clip's speed is still what it was: the steps are kept.
            *l = Lane { stride: l.stride, down: l.down, ..Lane::at(n, l.running) };
            count(2);
        }
        if let Some(s) = step {
            l.tell(n, s);
        }
        l.observe(n);
        let coming = if l.backwards() {
            let back = l.back.unwrap_or(n + 1);
            let span = BACK_SPAN * l.down;
            if let Some(top) = l.top.filter(|t| !l.busy() && !made && n > *t) {
                // A frame above every stretch so far: render threads start in no order, and the one that asked
                // first was not the one with the highest frame. The reader decodes up to it (and to the highest
                // asked for), where each thread used to decode its own from the key frame: a start inside a
                // backwards stretch at twice the speed lost its first second or two to that.
                let hi = n.max(l.hi);
                (l.next, l.until, l.top) = ((top + 1).max(hi - 2 * span), hi, Some(hi));
                l.stepping();
                count(4);
            } else if !l.busy() && n - back < span / 2 && back > 0 {
                // The next stretch down, from just below the last one (or from this frame), ahead of the frames
                // asked for; at a clip speed of 2 or more, only the frames in step with this one.
                let hi = (back - 1).min(n.max(l.lo) + span / 2);
                let lo = (hi - span + 1).max(0);
                (l.next, l.until, l.back) = (lo, hi, Some(lo));
                l.top = Some(l.top.map_or(hi, |t| t.max(hi)));
                l.stepping();
                count(4);
            }
            // While it decodes a stretch, frames it won't make wait for it to finish rather than decode beside it.
            l.busy()
        } else {
            if n > l.next + 8 * READ_AHEAD * l.stride || (n < l.next && !made) {
                l.next = n;
                count(3);
            }
            l.until = l.until.max(n + READ_AHEAD * l.stride);
            (l.back, l.top) = (None, None);
            l.stepping();
            true
        };
        if !l.running && l.next <= l.until {
            l.running = true;
            let (lib, lane) = (self.clone(), lane.clone());
            ahead_pool().spawn(move || lib.read(lane, rate));
        }
        let l = &a.lanes[lane];
        // A frame the reader steps over is not coming.
        let stepped_over = l.phase.is_some_and(|(k, at)| n.rem_euclid(k) != at);
        coming && !stepped_over && l.running && (l.backwards() || l.next <= n)
    }

    /// A reader: decode frames in order until there's nothing more wanted.
    fn read(&self, lane: LaneKey, rate: f64) {
        let size = (!lane.3).then_some((lane.1, lane.2));
        loop {
            let (i, slot) = {
                let mut a = self.ahead.lock().unwrap_or_else(|e| e.into_inner());
                let Some(l) = a.lanes.get_mut(&lane) else { return };
                if l.next > l.until {
                    l.running = false;
                    self.made.notify_all();
                    return;
                }
                let i = l.next;
                l.next += l.step.max(1);
                (i, a.slot((lane.0.clone(), i, lane.1, lane.2, lane.3)))
            };
            slot.get_or_init(|| {
                count(0);
                self.make(&lane.0, i, rate, size)
            });
            self.made.notify_all();
        }
    }
    /// `seconds` of a file's sound from `start`, as 48 kHz stereo (mono doubled; silence past the end).
    pub fn audio(&self, path: &str, start: f64, seconds: f64) -> Result<[Vec<f32>; 2], String> {
        let src = self.open(path)?;
        let n = (seconds * RATE as f64).round().max(0.0) as usize;
        let from = (start * RATE as f64).round() as i64;
        let b = src.audio(from, n, RATE).map_err(|e| format!("{path}: {e}"))?;
        let mut l = b.channels.first().cloned().unwrap_or_default();
        let mut r = b.channels.get(1).cloned().unwrap_or_else(|| l.clone());
        l.resize(n, 0.0);
        r.resize(n, 0.0);
        Ok([l, r])
    }

    /// A file's whole sound as mono at `rate` (the channels averaged), as the analysis reads it.
    pub fn mono(&self, path: &str, rate: u32) -> Result<Vec<f32>, String> {
        let src = self.open(path)?;
        let n = (src.info().duration.seconds() * rate as f64).round().max(0.0) as usize;
        let b = src.audio(0, n, rate).map_err(|e| format!("{path}: {e}"))?;
        let ch = b.channels.len().max(1) as f32;
        let len = b.channels.iter().map(Vec::len).max().unwrap_or(0);
        Ok((0..len).map(|i| b.channels.iter().map(|c| c.get(i).copied().unwrap_or(0.0)).sum::<f32>() / ch).collect())
    }

    /// Seconds of sound a file has (0 when it has none).
    pub fn audio_duration(&self, path: &str) -> f64 {
        self.open(path).map(|s| if s.info().has_audio() { s.info().duration.seconds() } else { 0.0 }).unwrap_or(0.0)
    }
}

/// Open a file read in place as the decoder asks for it (MP4/MOV, Matroska, WAV…), or whole when no streaming
/// reader takes its format.
fn open_streaming(path: &Path) -> Result<SharedSource, String> {
    let reader: filmcraft_media::SharedReader = std::sync::Arc::new(filmcraft_media::reader::FileReader::open(path).map_err(|e| e.to_string())?);
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    filmcraft_media::reader::open_reader(&name, reader, &filmcraft_codecs::reader_openers(), &filmcraft_codecs::openers()).map_err(|e| e.to_string())
}

/// Whether a source's picture (if it has one) decodes.
fn decodable(src: &SharedSource) -> bool {
    !src.info().has_video() || src.video_frame(FrameRequest::full(Tick(0))).is_ok()
}

/// An 8-bit planar Y'CbCr picture's planes, with the constants FilmCraft's display conversion (`to_rgba8`) turns
/// it into R'G'B' 0–255 with: (luma scale, luma offset, Cr→R, Cr→G, Cb→G, Cb→B).
pub struct YuvPlanes<'a> {
    pub y: &'a [u8],
    pub u: &'a [u8],
    pub v: &'a [u8],
    pub cw: usize,
    pub ch: usize,
    pub coeffs: [f32; 6],
}

/// The planes of a picture that converts as plain 8-bit Y'CbCr (no alpha, BT.709 or sRGB transfer: the pictures
/// `to_rgba8` converts directly), else None (convert it with `to_rgba8`).
pub fn yuv_planes(f: &VideoFrame) -> Option<YuvPlanes<'_>> {
    let PixelData::Yuv8 { planes, chroma, alpha: None } = &f.data else { return None };
    if !matches!(f.color.transfer, filmcraft_color::Transfer::Bt709 | filmcraft_color::Transfer::Srgb) || f.par.0 != f.par.1 {
        return None;
    }
    let (w, h) = (f.width as usize, f.height as usize);
    let (sx, sy) = chroma.shifts();
    let (cw, ch) = (w.div_ceil(1 << sx), h.div_ceil(1 << sy));
    if planes[0].len() < w * h || planes[1].len() < cw * ch || planes[2].len() < cw * ch {
        return None;
    }
    let (kr, kb) = f.color.matrix.kr_kb();
    let kg = 1.0 - kr - kb;
    let (ys, yo, cs) = match f.color.range {
        filmcraft_color::Range::Limited => (255.0 / 219.0, 16.0, 255.0 / 224.0),
        filmcraft_color::Range::Full => (1.0, 0.0, 1.0),
    };
    let (crr, cbb) = (2.0 * (1.0 - kr) * cs, 2.0 * (1.0 - kb) * cs);
    Some(YuvPlanes { y: &planes[0], u: &planes[1], v: &planes[2], cw, ch, coeffs: [ys, yo, crr, crr * kr / kg, cbb * kb / kg, cbb] })
}

/// A source's picture rate (25 when it doesn't say).
fn rate_of(src: &SharedSource) -> f64 {
    src.info().video.as_ref().map(|v| v.frame_rate.num as f64 / v.frame_rate.den.max(1) as f64).filter(|r| *r > 0.0).unwrap_or(25.0)
}

/// The ffmpeg fallback: an ffmpeg the user has, never bundled.
pub mod proxy {
    use std::path::{Path, PathBuf};
    use std::process::{Command, Stdio};

    static CHOSEN: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

    /// The ffmpeg the app's settings name (tried before `MOSHPIT_FFMPEG` and the PATH); None clears it.
    pub fn set_ffmpeg(path: Option<String>) {
        *CHOSEN.lock().unwrap_or_else(|e| e.into_inner()) = path.filter(|p| !p.trim().is_empty());
    }

    /// The ffmpeg to use and the proxy encoder it has: the settings' choice, `MOSHPIT_FFMPEG`, else `ffmpeg` on the
    /// PATH, the first that runs and can write ProRes or DNxHD (both of which FilmCraft decodes). None when none does.
    pub fn ffmpeg() -> Option<(String, &'static [&'static str])> {
        const ENCODERS: [(&str, &[&str]); 3] = [
            ("prores_ks", &["-c:v", "prores_ks", "-profile:v", "1", "-pix_fmt", "yuv422p10le"]),
            ("prores", &["-c:v", "prores", "-profile:v", "1", "-pix_fmt", "yuv422p10le"]),
            ("dnxhd", &["-c:v", "dnxhd", "-profile:v", "dnxhr_sq", "-pix_fmt", "yuv422p"]),
        ];
        let chosen = CHOSEN.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let candidates = chosen.into_iter().chain(std::env::var("MOSHPIT_FFMPEG").ok()).chain(["ffmpeg".to_string()]);
        for c in candidates {
            let Ok(o) = Command::new(&c).args(["-hide_banner", "-encoders"]).stdin(Stdio::null()).output() else { continue };
            let list = String::from_utf8_lossy(&o.stdout).into_owned();
            let has = |name: &str| list.lines().any(|l| l.split_whitespace().nth(1) == Some(name));
            if let Some((_, args)) = ENCODERS.iter().find(|(n, _)| has(n)) {
                return Some((c, args));
            }
        }
        None
    }

    /// Where proxies are kept.
    pub fn dir() -> PathBuf {
        let base = std::env::var("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(|_| std::env::temp_dir());
        base.join("moshpit-native").join("proxies")
    }

    /// The proxy of a file (made now if it doesn't exist), or None without an ffmpeg.
    pub fn make(path: &str) -> Result<Option<PathBuf>, String> {
        let meta = std::fs::metadata(path).map_err(|e| format!("{path}: {e}"))?;
        let stamp = meta.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
        let key = engine::rng::hash_str(&format!("{path}|{}|{stamp}", meta.len()));
        let stem = Path::new(path).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let out = dir().join(format!("{stem}-{key:08x}.mov"));
        if out.exists() {
            return Ok(Some(out));
        }
        let Some((ff, enc)) = ffmpeg() else { return Ok(None) };
        std::fs::create_dir_all(dir()).map_err(|e| e.to_string())?;
        let tmp = out.with_extension("part.mov");
        let o = Command::new(&ff)
            .args(["-v", "error", "-nostdin", "-y", "-i", path, "-map", "0:v:0", "-map", "0:a:0?"])
            .args(enc)
            .args(["-c:a", "pcm_s16le"])
            .arg(&tmp)
            .output()
            .map_err(|e| format!("{ff}: {e}"))?;
        if !o.status.success() {
            let _ = std::fs::remove_file(&tmp);
            return Err(String::from_utf8_lossy(&o.stderr).lines().last().unwrap_or("ffmpeg failed").to_string());
        }
        std::fs::rename(&tmp, &out).map_err(|e| e.to_string())?;
        Ok(Some(out))
    }
}

/// The mix and export sample rate.
pub const RATE: u32 = 48000;

/// Scale a frame to w×h (bilinear, as the canvas draws images).
pub fn scale(f: &Frame, w: usize, h: usize) -> Frame {
    let src = Canvas::from_frame(f);
    let mut c = Canvas::new(w, h);
    c.ctx().draw_image_sized(&src.pix, 0.0, 0.0, w as f64, h as f64);
    c.to_frame()
}

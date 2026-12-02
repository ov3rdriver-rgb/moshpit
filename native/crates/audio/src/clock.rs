//! The playback clock: the audio device leads (the samples it has played are the time), and when its callbacks
//! stop for a while (a stalled or missing device) the clock carries on from wall time, as the Electron app's
//! player falls back to its frame clock.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};

/// How long the device may go without a callback before the clock stops following it.
pub const STALL: Duration = Duration::from_millis(200);

/// The master playback gain (linear, f32 bits): the monitor's volume and DIM. Every output reads it per callback.
static GAIN: AtomicU32 = AtomicU32::new(0x3f80_0000);

/// Set the master playback gain (linear; 1 is unity).
pub fn set_gain(g: f32) {
    GAIN.store(g.max(0.0).to_bits(), Ordering::Relaxed);
}

/// The master playback gain.
pub fn gain() -> f32 {
    f32::from_bits(GAIN.load(Ordering::Relaxed))
}

/// The output playback uses, by name (empty: the system's default).
static OUTPUT: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());

/// Choose the output playback uses from its next start (empty, or a name that is gone: the system's default).
pub fn set_output(name: &str) {
    let mut o = OUTPUT.lock().unwrap();
    if *o != name {
        *o = name.to_string();
    }
}

/// The sound outputs by name.
pub fn outputs() -> Vec<String> {
    cpal::default_host().output_devices().map(|ds| ds.filter_map(|d| d.description().ok().map(|x| x.name().to_string())).collect()).unwrap_or_default()
}

/// The chosen output when it is there, else the system's default.
fn output_device(host: &cpal::Host) -> Option<cpal::Device> {
    let want = OUTPUT.lock().unwrap().clone();
    if !want.is_empty() {
        if let Some(d) = host.output_devices().ok().and_then(|mut ds| ds.find(|d| d.description().is_ok_and(|x| x.name() == want))) {
            return Some(d);
        }
    }
    host.default_output_device()
}

/// Sound playing on the chosen output device (the default one unless `set_output` named another) from a 48 kHz
/// stereo buffer.
pub struct Output {
    _stream: cpal::Stream,
    /// Frames (sample pairs at 48 kHz) handed to the device so far.
    played: Arc<AtomicU64>,
    /// When the last callback ran, in microseconds since `epoch`.
    last: Arc<AtomicU64>,
    epoch: Instant,
    pub device: String,
    pub rate: u32,
}

impl Output {
    /// Play `pcm` (48 kHz stereo) from frame `from`, going back to `a` on reaching `b` when `wrap` is `Some((a, b))`
    /// (the time reported keeps counting on). None without an output device.
    pub fn start(pcm: Arc<[Vec<f32>; 2]>, from: usize, muted: bool, wrap: Option<(usize, usize)>) -> Option<Output> {
        let host = cpal::default_host();
        let dev = output_device(&host)?;
        let device = dev.description().map(|d| d.name().to_string()).unwrap_or_else(|_| "output".into());
        let cfg = dev.default_output_config().ok()?;
        let rate = cfg.sample_rate();
        let channels = cfg.channels() as usize;
        let played = Arc::new(AtomicU64::new(0));
        let last = Arc::new(AtomicU64::new(0));
        let epoch = Instant::now();
        let (p, l) = (played.clone(), last.clone());
        let step = 48000.0 / rate as f64;
        let mut pos = from as f64;
        let mut elapsed = 0.0f64;
        let wrap = wrap.filter(|(a, b)| b > a).map(|(a, b)| (a as f64, b as f64));
        let stream = dev
            .build_output_stream(
                &cfg.into(),
                move |out: &mut [f32], _| {
                    let g = gain();
                    for frame in out.chunks_mut(channels) {
                        let i = pos as usize;
                        let (lv, rv) = if muted { (0.0, 0.0) } else { (pcm[0].get(i).copied().unwrap_or(0.0) * g, pcm[1].get(i).copied().unwrap_or(0.0) * g) };
                        for (c, s) in frame.iter_mut().enumerate() {
                            *s = if c % 2 == 0 { lv } else { rv };
                        }
                        pos += step;
                        elapsed += step;
                        if let Some((a, b)) = wrap {
                            if pos >= b {
                                pos = a + (pos - b);
                            }
                        }
                    }
                    p.store(elapsed as u64, Ordering::Relaxed);
                    l.store(epoch.elapsed().as_micros() as u64, Ordering::Relaxed);
                },
                |_| {},
                None,
            )
            .ok()?;
        stream.play().ok()?;
        Some(Output { _stream: stream, played, last, epoch, device, rate })
    }

    fn played_seconds(&self) -> f64 {
        self.played.load(Ordering::Relaxed) as f64 / 48000.0
    }
    fn since_callback(&self) -> Duration {
        let last = Duration::from_micros(self.last.load(Ordering::Relaxed));
        self.epoch.elapsed().saturating_sub(last)
    }
}

/// Comp time in seconds from the moment playback started.
pub struct Clock {
    start: Instant,
    /// Comp seconds at `start`.
    origin: f64,
    output: Option<Output>,
    /// Set once the device has stalled: from then on wall time, from `anchor`.
    stalled: AtomicBool,
    anchor: std::sync::Mutex<(Instant, f64)>,
    /// The last time returned (f64 bits): the clock never goes back.
    last: AtomicU64,
}

impl Clock {
    pub fn new(origin: f64, output: Option<Output>) -> Clock {
        Clock { start: Instant::now(), origin, output, stalled: AtomicBool::new(false), anchor: std::sync::Mutex::new((Instant::now(), origin)), last: AtomicU64::new(origin.to_bits()) }
    }

    /// Whether the audio device is driving the clock now.
    pub fn following_audio(&self) -> bool {
        self.output.is_some() && !self.stalled.load(Ordering::Relaxed)
    }

    pub fn device(&self) -> Option<&str> {
        self.output.as_ref().map(|o| o.device.as_str())
    }

    /// The comp time now (never earlier than the last answer: interpolation between callbacks can overshoot).
    pub fn now(&self) -> f64 {
        let t = self.raw();
        let prev = self.last.fetch_max(t.to_bits(), Ordering::Relaxed);
        t.max(f64::from_bits(prev))
    }

    fn raw(&self) -> f64 {
        let Some(out) = &self.output else { return self.origin + self.start.elapsed().as_secs_f64() };
        if self.stalled.load(Ordering::Relaxed) {
            let (at, t) = *self.anchor.lock().unwrap();
            return t + at.elapsed().as_secs_f64();
        }
        let played = out.played_seconds();
        let gap = out.since_callback();
        // Before the first callback the device hasn't started: hold at the start for up to the stall time.
        if gap > STALL && self.start.elapsed() > STALL {
            let t = self.origin + played;
            *self.anchor.lock().unwrap() = (Instant::now(), t);
            self.stalled.store(true, Ordering::Relaxed);
            return t;
        }
        // Between callbacks the device keeps playing: interpolate by wall time, at most one buffer's worth.
        self.origin + played + gap.as_secs_f64().min(0.05)
    }
}

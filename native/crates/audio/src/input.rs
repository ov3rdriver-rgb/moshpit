//! The live audio input (perform.ts): a mic or interface analysed every 10 ms into level (RMS), 8 log bands from
//! 20 Hz to 20 kHz, spectral flux and onsets (flux well above its running average, at most every 100 ms), each
//! normalised against a slowly falling peak so quiet and loud inputs both use the full range. It appears to
//! automation and onset triggers as the audio track "live" ([`LIVE_TRACK`]).

use crate::analysis::fft;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use modulate::FeatureSampler;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The audio "track" the live input appears as.
pub const LIVE_TRACK: &str = "live";

const BANDS: [&str; 8] = ["sub", "bass", "low mid", "mid", "upper mid", "presence", "brilliance", "air"];
const N: usize = 2048;

/// The live input's features now (0–1), and how many onsets it has had.
#[derive(Clone, Debug, Default)]
pub struct LiveFeatures {
    pub level: f64,
    pub flux: f64,
    pub bands: [f64; 8],
    pub onset: f64,
    pub onsets: u64,
}

/// A running input. Dropping it stops it.
pub struct Input {
    pub device: String,
    pub features: Arc<Mutex<LiveFeatures>>,
    stop: Arc<AtomicBool>,
}

impl Drop for Input {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        let mut c = current_slot().lock().unwrap();
        if c.as_ref().is_some_and(|f| Arc::ptr_eq(f, &self.features)) {
            *c = None;
        }
    }
}

fn current_slot() -> &'static Mutex<Option<Arc<Mutex<LiveFeatures>>>> {
    static C: std::sync::OnceLock<Mutex<Option<Arc<Mutex<LiveFeatures>>>>> = std::sync::OnceLock::new();
    C.get_or_init(Default::default)
}

/// The running input's features (the newest input started), for samplers made anywhere in the process.
pub fn current() -> Option<Arc<Mutex<LiveFeatures>>> {
    current_slot().lock().unwrap().clone()
}

/// A sampler that adds the live input (when one runs) to inner.
pub fn with_live<S: FeatureSampler>(inner: Option<S>) -> Result<LiveSampler<S>, Option<S>> {
    match current() {
        Some(live) => Ok(LiveSampler { inner, live }),
        None => Err(inner),
    }
}

/// The input devices' names.
pub fn devices() -> Vec<String> {
    let host = cpal::default_host();
    host.input_devices().map(|ds| ds.filter_map(|d| d.description().ok().map(|x| x.name().to_string())).collect()).unwrap_or_default()
}

impl Input {
    /// Start analysing an input (by name; the default one with None). `on_onset` runs on each onset.
    pub fn start(name: Option<&str>, on_onset: Arc<dyn Fn() + Send + Sync>) -> Result<Input, String> {
        let stop = Arc::new(AtomicBool::new(false));
        let features = Arc::new(Mutex::new(LiveFeatures::default()));
        let ring = Arc::new(Mutex::new(VecDeque::<f32>::with_capacity(N * 4)));
        let (tx, rx) = std::sync::mpsc::channel();
        let (st, r, want) = (stop.clone(), ring.clone(), name.map(str::to_string));
        // The stream lives on its own thread (cpal streams aren't Send everywhere).
        std::thread::Builder::new()
            .name("audio input".into())
            .spawn(move || {
                let host = cpal::default_host();
                let dev = match &want {
                    Some(n) => host.input_devices().ok().and_then(|mut ds| ds.find(|d| d.description().is_ok_and(|x| x.name() == n))),
                    None => host.default_input_device(),
                };
                let Some(dev) = dev else {
                    let _ = tx.send(Err("No audio input found.".to_string()));
                    return;
                };
                let device = dev.description().map(|d| d.name().to_string()).unwrap_or_else(|_| "input".into());
                let stream = match open(&dev, r) {
                    Ok(s) => s,
                    Err(e) => {
                        let _ = tx.send(Err(e));
                        return;
                    }
                };
                let rate = dev.default_input_config().map_or(48000, |c| c.sample_rate());
                let _ = tx.send(Ok((device, rate)));
                while !st.load(Ordering::Relaxed) {
                    std::thread::sleep(Duration::from_millis(50));
                }
                drop(stream);
            })
            .map_err(|e| e.to_string())?;
        let (device, rate) = rx.recv_timeout(Duration::from_secs(5)).map_err(|_| "The audio input didn't start.".to_string())??;
        let (st, f) = (stop.clone(), features.clone());
        std::thread::Builder::new().name("audio analysis".into()).spawn(move || analyse(ring, rate as f64, f, st, on_onset)).map_err(|e| e.to_string())?;
        *current_slot().lock().unwrap() = Some(features.clone());
        Ok(Input { device, features, stop })
    }
}

/// Open the device's default input format, mixing channels down to mono into the ring.
fn open(dev: &cpal::Device, ring: Arc<Mutex<VecDeque<f32>>>) -> Result<cpal::Stream, String> {
    let cfg = dev.default_input_config().map_err(|e| e.to_string())?;
    let ch = cfg.channels() as usize;
    fn push<T: Copy>(ring: &Mutex<VecDeque<f32>>, data: &[T], ch: usize, f: impl Fn(T) -> f32) {
        let mut r = ring.lock().unwrap();
        for fr in data.chunks(ch) {
            r.push_back(fr.iter().map(|&s| f(s)).sum::<f32>() / ch as f32);
        }
        let extra = r.len().saturating_sub(N * 4);
        r.drain(..extra);
    }
    let err = |e: cpal::StreamError| eprintln!("audio input: {e}");
    let s = match cfg.sample_format() {
        cpal::SampleFormat::F32 => dev.build_input_stream(&cfg.into(), move |d: &[f32], _: &_| push(&ring, d, ch, |s| s), err, None),
        cpal::SampleFormat::I16 => dev.build_input_stream(&cfg.into(), move |d: &[i16], _: &_| push(&ring, d, ch, |s| s as f32 / 32768.0), err, None),
        cpal::SampleFormat::I32 => dev.build_input_stream(&cfg.into(), move |d: &[i32], _: &_| push(&ring, d, ch, |s| s as f32 / 2147483648.0), err, None),
        cpal::SampleFormat::U16 => dev.build_input_stream(&cfg.into(), move |d: &[u16], _: &_| push(&ring, d, ch, |s| (s as f32 - 32768.0) / 32768.0), err, None),
        f => return Err(format!("The input's sample format ({f}) isn't supported.")),
    }
    .map_err(|e| e.to_string())?;
    s.play().map_err(|e| e.to_string())?;
    Ok(s)
}

fn analyse(ring: Arc<Mutex<VecDeque<f32>>>, rate: f64, out: Arc<Mutex<LiveFeatures>>, stop: Arc<AtomicBool>, on_onset: Arc<dyn Fn() + Send + Sync>) {
    // Blackman window, as the Web Audio analyser applies.
    let win: Vec<f32> = (0..N).map(|i| {
        let x = 2.0 * std::f64::consts::PI * i as f64 / N as f64;
        (0.42 - 0.5 * x.cos() + 0.08 * (2.0 * x).cos()) as f32
    }).collect();
    let edges: Vec<f64> = (0..9).map(|i| 20.0 * 1000f64.powf(i as f64 / 8.0)).collect();
    let band_of: Vec<Option<usize>> = (0..N / 2).map(|b| {
        let hz = b as f64 * rate / N as f64;
        (0..8).find(|&j| hz >= edges[j] && hz < edges[j + 1])
    }).collect();
    let mut prev = vec![0f32; N / 2];
    let (mut pk_level, mut pk_flux, mut pk_bands) = (1e-3f64, 1e-3f64, [1e-3f64; 8]);
    let (mut flux_avg, mut last_onset, mut onsets) = (0.0f64, Instant::now() - Duration::from_secs(1), 0u64);
    let norm = |v: f64, pk: &mut f64| {
        *pk = v.max(*pk * 0.999).max(1e-4);
        (v / *pk).min(1.0)
    };
    while !stop.load(Ordering::Relaxed) {
        std::thread::sleep(Duration::from_millis(10));
        let samples: Vec<f32> = {
            let r = ring.lock().unwrap();
            if r.len() < N {
                continue;
            }
            r.iter().skip(r.len() - N).copied().collect()
        };
        let rms = (samples.iter().map(|s| (*s as f64).powi(2)).sum::<f64>() / N as f64).sqrt();
        let mut re: Vec<f32> = samples.iter().zip(&win).map(|(s, w)| s * w).collect();
        let mut im = vec![0f32; N];
        fft(&mut re, &mut im);
        let (mut bands, mut counts, mut flux) = ([0f64; 8], [0usize; 8], 0f64);
        for i in 1..N / 2 {
            let mag = ((re[i] as f64).hypot(im[i] as f64) / N as f64) as f32;
            flux += (mag - prev[i]).max(0.0) as f64;
            prev[i] = mag;
            if let Some(b) = band_of[i] {
                bands[b] += mag as f64;
                counts[b] += 1;
            }
        }
        flux_avg = flux_avg * 0.95 + flux * 0.05;
        let onset = flux > flux_avg * 1.8 + 1e-3 && last_onset.elapsed() > Duration::from_millis(100);
        if onset {
            last_onset = Instant::now();
            onsets += 1;
        }
        {
            let mut f = out.lock().unwrap();
            f.level = norm(rms, &mut pk_level);
            f.flux = norm(flux, &mut pk_flux);
            for j in 0..8 {
                f.bands[j] = norm(if counts[j] > 0 { bands[j] / counts[j] as f64 } else { 0.0 }, &mut pk_bands[j]);
            }
            f.onset = if onset { 1.0 } else { 0.0 };
            f.onsets = onsets;
        }
        if onset {
            on_onset();
        }
    }
}

/// A sampler that reads the live input on the "live" track (the same at every time: it's now) and `inner`
/// everywhere else.
pub struct LiveSampler<S> {
    pub inner: Option<S>,
    pub live: Arc<Mutex<LiveFeatures>>,
}

impl<S: FeatureSampler> FeatureSampler for LiveSampler<S> {
    fn sample(&self, track: &str, feature: &str, seconds: f64) -> f64 {
        if track != LIVE_TRACK {
            return self.inner.as_ref().map_or(0.0, |s| s.sample(track, feature, seconds));
        }
        let f = self.live.lock().unwrap();
        match feature {
            "level" => f.level,
            "flux" => f.flux,
            "onsets" => f.onset,
            b => BANDS.iter().position(|x| *x == b).map_or(0.0, |i| f.bands[i]),
        }
    }
    fn onset_count(&self, track: &str, seconds: f64) -> f64 {
        if track == LIVE_TRACK { self.live.lock().unwrap().onsets as f64 } else { self.inner.as_ref().map_or(0.0, |s| s.onset_count(track, seconds)) }
    }
    fn onsets(&self, track: &str) -> Vec<f64> {
        if track == LIVE_TRACK { vec![] } else { self.inner.as_ref().map_or(vec![], |s| s.onsets(track)) }
    }
    fn hits(&self, track: &str, kind: &str) -> Vec<f64> {
        if track == LIVE_TRACK { vec![] } else { self.inner.as_ref().map_or(vec![], |s| s.hits(track, kind)) }
    }
}

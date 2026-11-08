//! Offline audio analysis (packages/media/src/audio.ts `analyze`, `peaks`): per-hop features at 100 a second
//! (level, 8 bands, spectral flux) as bytes, onset times, a tempo estimate and a key. Mono PCM at 22.05 kHz, as
//! the Electron app decodes it. Values are stored in f32 where TypeScript stores them in Float32Arrays, so the
//! bytes come out the same.

use serde::{Deserialize, Serialize};
use std::f64::consts::PI;

/// Band edges (Hz), log-spaced: sub, bass, low-mid, mid, upper-mid, presence, brilliance, air.
pub const BAND_EDGES: [f64; 9] = [30.0, 60.0, 150.0, 400.0, 1000.0, 2500.0, 5000.0, 9000.0, 11025.0];
pub const BAND_NAMES: [&str; 8] = ["sub", "bass", "low mid", "mid", "upper mid", "presence", "brilliance", "air"];
pub const NOTE_NAMES: [&str; 12] = ["C", "C♯", "D", "E♭", "E", "F", "F♯", "G", "A♭", "A", "B♭", "B"];
const MAJOR: [f64; 12] = [6.35, 2.23, 3.48, 2.33, 4.38, 4.09, 2.52, 5.19, 2.39, 3.66, 2.29, 2.88];
const MINOR: [f64; 12] = [6.33, 2.68, 3.52, 5.38, 2.6, 3.53, 2.54, 4.75, 3.98, 2.69, 3.34, 3.17];

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Tempo {
    pub bpm: f64,
    pub offset: f64,
    pub confidence: f64,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Key {
    pub name: String,
    pub root: usize,
    pub mode: String,
    pub confidence: f64,
}

/// The media package's AudioAnalysis (and modulate's FeatureData reads the same JSON).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Analysis {
    pub rate: f64,
    pub duration: f64,
    pub rms: Vec<u8>,
    pub bands: Vec<Vec<u8>>,
    pub flux: Vec<u8>,
    pub onsets: Vec<f64>,
    pub tempo: Tempo,
    /// Absent in analyses made before key detection.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<Key>,
}

/// JavaScript's Math.round.
fn js_round(v: f64) -> f64 {
    let r = v.floor();
    if v - r >= 0.5 { r + 1.0 } else { r }
}

fn q(v: f64) -> u8 {
    js_round(v * 255.0).clamp(0.0, 255.0) as u8
}

/// In-place radix-2 FFT on f32 arrays with f64 arithmetic in between, as the TypeScript does on Float32Arrays.
pub(crate) fn fft(re: &mut [f32], im: &mut [f32]) {
    let n = re.len();
    let mut j = 0usize;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j ^= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let ang = (-2.0 * PI) / len as f64;
        let (wr, wi) = (ang.cos(), ang.sin());
        let mut i = 0;
        while i < n {
            let (mut cr, mut ci) = (1.0f64, 0.0f64);
            for k in 0..len / 2 {
                let (a, b) = (i + k, i + k + len / 2);
                let tr = re[b] as f64 * cr - im[b] as f64 * ci;
                let ti = re[b] as f64 * ci + im[b] as f64 * cr;
                re[b] = (re[a] as f64 - tr) as f32;
                im[b] = (im[a] as f64 - ti) as f32;
                re[a] = (re[a] as f64 + tr) as f32;
                im[a] = (im[a] as f64 + ti) as f32;
                let nr = cr * wr - ci * wi;
                ci = cr * wi + ci * wr;
                cr = nr;
            }
            i += len;
        }
        len <<= 1;
    }
}

/// Normalise to the maximum (Float32Array.map: f32 results).
fn norm(a: &[f32]) -> Vec<f32> {
    let m = a.iter().fold(0f32, |m, v| if *v > m { *v } else { m });
    if m > 0.0 { a.iter().map(|v| (*v as f64 / m as f64) as f32).collect() } else { a.to_vec() }
}

pub fn analyze(pcm: &[f32], rate: f64) -> Analysis {
    let hz = 100.0;
    let hop = rate / hz;
    const N: usize = 1024;
    let hops = ((pcm.len() as f64 / hop).floor() as usize).max(1);
    let win: Vec<f32> = (0..N).map(|i| (0.5 - 0.5 * ((2.0 * PI * i as f64) / (N - 1) as f64).cos()) as f32).collect();
    let mut rms = vec![0f32; hops];
    let mut flux = vec![0f32; hops];
    let mut bands = vec![vec![0f32; hops]; BAND_NAMES.len()];
    let bin_of = |f: f64| js_round((f / rate) * N as f64).min((N / 2) as f64) as usize;
    let edges: Vec<usize> = BAND_EDGES.iter().map(|f| bin_of(*f)).collect();
    let mut chroma = [0f32; 12];
    let mut pitch_class = vec![-1i8; N / 2];
    for (k, pc) in pitch_class.iter_mut().enumerate().take(bin_of(5000.0)).skip(bin_of(60.0)) {
        let p = js_round(12.0 * (((k as f64 * rate) / N as f64) / 440.0).log2()) as i64;
        *pc = (((p % 12) + 12 + 9) % 12) as i8;
    }
    let mut prev = vec![0f32; N / 2];
    let (mut re, mut im) = (vec![0f32; N], vec![0f32; N]);
    let (lo_rms, hi_rms) = (N as f64 / 2.0 - hop / 2.0, N as f64 / 2.0 + hop / 2.0);
    for h in 0..hops {
        let c = (h as f64 * hop).floor() as i64;
        let mut sq = 0f64;
        for i in 0..N {
            let at = c - (N / 2) as i64 + i as i64;
            let s = if at >= 0 { pcm.get(at as usize).copied().unwrap_or(0.0) } else { 0.0 } as f64;
            re[i] = (s * win[i] as f64) as f32;
            im[i] = 0.0;
            if (i as f64) >= lo_rms && (i as f64) < hi_rms {
                sq += s * s;
            }
        }
        rms[h] = (sq / hop).sqrt() as f32;
        fft(&mut re, &mut im);
        let mut mag = vec![0f32; N / 2];
        let mut fl = 0f64;
        for k in 1..N / 2 {
            mag[k] = engine::util::hypot(re[k] as f64, im[k] as f64).ln_1p() as f32;
            let d = mag[k] as f64 - prev[k] as f64;
            if d > 0.0 {
                fl += d;
            }
            if pitch_class[k] >= 0 {
                let p = pitch_class[k] as usize;
                chroma[p] = (chroma[p] as f64 + mag[k] as f64) as f32;
            }
        }
        flux[h] = fl as f32;
        for (b, band) in bands.iter_mut().enumerate() {
            let mut e = 0f64;
            for v in &mag[edges[b]..(edges[b] + 1).max(edges[b + 1])] {
                e += *v as f64;
            }
            band[h] = (e / (edges[b + 1] as f64 - edges[b] as f64).max(1.0)) as f32;
        }
        prev = mag;
    }

    // Onsets: flux peaks above a local adaptive threshold (median + margin), at least 60 ms apart.
    let nflux = norm(&flux);
    let mut onsets: Vec<f64> = Vec::new();
    let w = 15;
    for h in 1..hops.saturating_sub(1) {
        let (lo, hi) = (h.saturating_sub(w), (h + w + 1).min(hops));
        let mut local: Vec<f32> = nflux[lo..hi].to_vec();
        local.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let thr = local[local.len() >> 1] as f64 * 1.5 + 0.06;
        let v = nflux[h] as f64;
        if v > thr && nflux[h] >= nflux[h - 1] && nflux[h] > nflux[h + 1] && onsets.last().is_none_or(|l| h as f64 / hz - l > 0.06) {
            onsets.push(h as f64 / hz);
        }
    }
    let bytes = |a: &[f32]| norm(a).iter().map(|v| q(*v as f64)).collect::<Vec<u8>>();
    Analysis {
        rate: hz,
        duration: pcm.len() as f64 / rate,
        rms: bytes(&rms),
        bands: bands.iter().map(|b| bytes(b)).collect(),
        flux: nflux.iter().map(|v| q(*v as f64)).collect(),
        onsets: onsets.iter().map(|t| js_round(t * 1000.0) / 1000.0).collect(),
        tempo: estimate_tempo(&nflux, hz),
        key: Some(estimate_key(&chroma)),
    }
}

/// The key whose Krumhansl-Kessler profile correlates best with the chroma.
pub fn estimate_key(chroma: &[f32; 12]) -> Key {
    let c: Vec<f64> = chroma.iter().map(|v| *v as f64).collect();
    let mean = c.iter().sum::<f64>() / 12.0;
    let corr = |profile: &[f64; 12], root: usize| {
        let pm = profile.iter().sum::<f64>() / 12.0;
        let (mut num, mut da, mut db) = (0.0, 0.0, 0.0);
        for i in 0..12 {
            let a = c[(i + root) % 12] - mean;
            let b = profile[i] - pm;
            num += a * b;
            da += a * a;
            db += b * b;
        }
        if da > 0.0 { num / (da * db).sqrt() } else { 0.0 }
    };
    let mut scores: Vec<(usize, &str, f64)> = Vec::new();
    for root in 0..12 {
        scores.push((root, "major", corr(&MAJOR, root)));
        scores.push((root, "minor", corr(&MINOR, root)));
    }
    // Array.prototype.sort is stable: equal scores keep their order.
    scores.sort_by(|a, b| b.2.partial_cmp(&a.2).unwrap_or(std::cmp::Ordering::Equal));
    let (best, next) = (scores[0], scores[1]);
    let confidence = if best.2 > 0.0 { ((best.2 - next.2) / best.2).clamp(0.0, 1.0) } else { 0.0 };
    Key { name: format!("{} {}", NOTE_NAMES[best.0], best.1), root: best.0, mode: best.1.to_string(), confidence: js_round(confidence * 100.0) / 100.0 }
}

/// Tempo from the onset envelope: autocorrelation over 60–200 BPM, weighted toward 90–150, refined to 0.1 BPM;
/// then the beat phase that lines up best with the envelope.
pub fn estimate_tempo(env: &[f32], hz: f64) -> Tempo {
    let n = env.len();
    if (n as f64) < hz * 4.0 {
        return Tempo { bpm: 120.0, offset: 0.0, confidence: 0.0 };
    }
    let mean = env.iter().map(|v| *v as f64).sum::<f64>() / n as f64;
    let x: Vec<f32> = env.iter().map(|v| (*v as f64 - mean) as f32).collect();
    let score = |bpm: f64| {
        let lag = (60.0 / bpm) * hz;
        let mut s = 0.0;
        let mut i = 0usize;
        while (i as f64) + lag + 1.0 < n as f64 {
            let j = i as f64 + lag;
            let j0 = j.floor();
            let f = j - j0;
            let j0 = j0 as usize;
            s += x[i] as f64 * (x[j0] as f64 * (1.0 - f) + x[j0 + 1] as f64 * f);
            i += 1;
        }
        let w = (-0.5 * ((bpm / 120.0).log2() / 0.7).powi(2)).exp();
        s * w
    };
    let (mut best, mut best_s) = (120.0, f64::NEG_INFINITY);
    let mut all = Vec::new();
    let mut bpm = 60.0;
    while bpm <= 200.0 {
        let s = score(bpm);
        all.push(s);
        if s > best_s {
            best_s = s;
            best = bpm;
        }
        bpm += 0.5;
    }
    let mut bpm = best - 0.5;
    let top = best + 0.5;
    while bpm <= top {
        let s = score(bpm);
        if s > best_s {
            best_s = s;
            best = bpm;
        }
        bpm += 0.1;
    }
    let mut sorted = all.clone();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let median = sorted[sorted.len() >> 1];
    let confidence = if best_s > 0.0 { ((best_s - median) / best_s).clamp(0.0, 1.0) } else { 0.0 };
    let period = (60.0 / best) * hz;
    let (mut phase, mut phase_s) = (0.0, f64::NEG_INFINITY);
    let mut p = 0.0;
    while p < period {
        let mut s = 0.0;
        let mut t = p;
        while t < n as f64 {
            s += env.get(js_round(t) as usize).map_or(0.0, |v| *v as f64);
            t += period;
        }
        if s > phase_s {
            phase_s = s;
            phase = p;
        }
        p += 1.0;
    }
    Tempo { bpm: js_round(best * 10.0) / 10.0, offset: js_round((phase / hz) * 1000.0) / 1000.0, confidence: js_round(confidence * 100.0) / 100.0 }
}

/// Waveform peaks: the loudest sample in each of `per_second` buckets a second, as bytes.
pub fn peaks(pcm: &[f32], rate: f64, per_second: f64) -> Vec<u8> {
    let size = rate / per_second;
    let mut out = Vec::new();
    let mut i = 0.0;
    while i < pcm.len() as f64 {
        let mut m = 0f64;
        let end = (pcm.len() as f64).min(i + size);
        let mut j = i.floor() as usize;
        while (j as f64) < end {
            m = m.max((pcm[j] as f64).abs());
            j += 1;
        }
        out.push(q(m.min(1.0)));
        i += size;
    }
    out
}

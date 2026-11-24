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

/// A transient (a hit), DJ-software style: when, how hard (0–1), and where in the spectrum it mostly is: "low"
/// (kicks, bass), "mid" (snares, claps, vocals) or "high" (hats, cymbals).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Transient {
    pub t: f64,
    pub strength: f64,
    pub band: String,
}

/// What the analysis holds: version 2 added the beat grid, downbeats and transients; version 3 picks the tempo from
/// the strongest periodicity's family and fits it through the beats (fast songs no longer read as 2/3).
pub const VERSION: u32 = 3;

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
    /// Every beat (seconds), tracked through the song so the grid follows small tempo drifts (empty before
    /// version 2).
    #[serde(default)]
    pub beats: Vec<f64>,
    /// The first beat of each bar (4/4), picked from the beats where the low end hits and the harmony moves.
    #[serde(default)]
    pub downbeats: Vec<f64>,
    /// The hits, with their strength and band.
    #[serde(default)]
    pub transients: Vec<Transient>,
    #[serde(default)]
    pub version: u32,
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
    // Per hop: rises in the low (under 150 Hz), mid (150–2500 Hz) and high bands, and the pitch classes.
    let (lo_edge, hi_edge) = (bin_of(150.0), bin_of(2500.0));
    let mut rise = [vec![0f32; hops], vec![0f32; hops], vec![0f32; hops]];
    // Where the rise above the low band sits (Hz, rise-weighted): hats high, snares lower.
    let mut centroid = vec![0f32; hops];
    let mut hop_chroma = vec![[0f32; 12]; hops];
    let mut prev = vec![0f32; N / 2];
    let mut prev_lin = vec![0f32; N / 2];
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
        let (mut cw, mut cs) = (0f64, 0f64);
        for k in 1..N / 2 {
            let lin = engine::util::hypot(re[k] as f64, im[k] as f64);
            mag[k] = lin.ln_1p() as f32;
            let d = mag[k] as f64 - prev[k] as f64;
            if d > 0.0 {
                fl += d;
            }
            // The bands' rises in plain magnitude (log rises favour whichever band was quiet).
            let dl = lin - prev_lin[k] as f64;
            if dl > 0.0 {
                let b = if k < lo_edge { 0 } else if k < hi_edge { 1 } else { 2 };
                rise[b][h] += dl as f32;
                if k >= lo_edge {
                    cw += dl * k as f64 * rate / N as f64;
                    cs += dl;
                }
            }
            prev_lin[k] = lin as f32;
            if pitch_class[k] >= 0 {
                let p = pitch_class[k] as usize;
                chroma[p] = (chroma[p] as f64 + mag[k] as f64) as f32;
                hop_chroma[h][p] += mag[k];
            }
        }
        flux[h] = fl as f32;
        centroid[h] = if cs > 0.0 { (cw / cs) as f32 } else { 0.0 };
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
    let mut tempo = estimate_tempo(&nflux, hz);
    let beats = track_beats(&nflux, hz, tempo.bpm);
    // The tempo the tracked beats keep on average (a line fitted through them, as a DJ app fits its grid): finer
    // than the autocorrelation at fast tempos (a 174 BPM track read 175 from it).
    if let Some(fit) = fitted_bpm(&beats).filter(|f| (f / tempo.bpm - 1.0).abs() < 0.03) {
        tempo.bpm = js_round(fit * 10.0) / 10.0;
    }
    let downbeats = find_downbeats(&beats, &rise[0], &hop_chroma, hz);
    let transients = classify(&onsets, &nflux, &rise, &centroid, hz);
    Analysis {
        rate: hz,
        duration: pcm.len() as f64 / rate,
        rms: bytes(&rms),
        bands: bands.iter().map(|b| bytes(b)).collect(),
        flux: nflux.iter().map(|v| q(*v as f64)).collect(),
        onsets: onsets.iter().map(|t| js_round(t * 1000.0) / 1000.0).collect(),
        tempo,
        key: Some(estimate_key(&chroma)),
        beats: beats.iter().map(|t| js_round(t * 1000.0) / 1000.0).collect(),
        downbeats: downbeats.iter().map(|t| js_round(t * 1000.0) / 1000.0).collect(),
        transients,
        version: VERSION,
    }
}

/// Beat tracking by dynamic programming (Ellis, "Beat Tracking by Dynamic Programming", 2007): each hop's best
/// score is its onset strength plus the best earlier beat's, penalised by how far the gap is from one beat period
/// (on a log scale); the beats are read back from the best hop in the last period. The grid follows the music, so
/// small drifts and pushed beats land where they are.
pub fn track_beats(env: &[f32], hz: f64, bpm: f64) -> Vec<f64> {
    let n = env.len();
    if (n as f64) < hz * 4.0 || bpm <= 0.0 {
        return vec![];
    }
    let period = 60.0 / bpm * hz;
    // The envelope over its spread (as librosa does), so the tightness below means the same for any song.
    let mean = env.iter().map(|v| *v as f64).sum::<f64>() / n as f64;
    let sd = (env.iter().map(|v| (*v as f64 - mean).powi(2)).sum::<f64>() / n as f64).sqrt().max(1e-9);
    let local: Vec<f64> = env.iter().map(|v| *v as f64 / sd).collect();
    let (lo, hi) = ((period * 0.5).round().max(1.0) as usize, (period * 2.0).round() as usize);
    let mut score = vec![0f64; n];
    let mut back = vec![usize::MAX; n];
    const TIGHT: f64 = 100.0;
    for i in 0..n {
        let (mut best, mut from) = (0.0, usize::MAX);
        for gap in lo..=hi.min(i) {
            let j = i - gap;
            let pen = (gap as f64 / period).ln();
            let s = score[j] - TIGHT * pen * pen;
            if from == usize::MAX || s > best {
                best = s;
                from = j;
            }
        }
        score[i] = local[i] + if from != usize::MAX && best > 0.0 { best } else { 0.0 };
        back[i] = if from != usize::MAX && best > 0.0 { from } else { usize::MAX };
    }
    let tail = (n as f64 - period).max(0.0) as usize;
    let mut i = (tail..n).max_by(|a, b| score[*a].total_cmp(&score[*b])).unwrap_or(n - 1);
    let mut out = vec![];
    loop {
        out.push(i as f64 / hz);
        if back[i] == usize::MAX {
            break;
        }
        i = back[i];
    }
    out.reverse();
    // Before the first tracked beat, the grid continues backwards at the start's period (an intro).
    while let Some(&first) = out.first() {
        let t = first - period / hz;
        if t < -0.5 / hz {
            break;
        }
        out.insert(0, t.max(0.0));
    }
    out
}

/// The tempo of a beat grid: 60 over the slope of a line fitted through the beat times (16 beats at least).
pub fn fitted_bpm(beats: &[f64]) -> Option<f64> {
    let n = beats.len();
    if n < 16 {
        return None;
    }
    let (mut sx, mut sy, mut sxx, mut sxy) = (0.0, 0.0, 0.0, 0.0);
    for (i, t) in beats.iter().enumerate() {
        let x = i as f64;
        (sx, sy, sxx, sxy) = (sx + x, sy + t, sxx + x * x, sxy + x * t);
    }
    let n = n as f64;
    let slope = (n * sxy - sx * sy) / (n * sxx - sx * sx);
    (slope > 0.0).then(|| 60.0 / slope)
}

/// The downbeats among the beats (4/4): of the four ways to group the beats into bars, the one whose first beats
/// have the strongest low-end hits and the biggest change of harmony from the bar before.
pub fn find_downbeats(beats: &[f64], low: &[f32], chroma: &[[f32; 12]], hz: f64) -> Vec<f64> {
    if beats.len() < 8 {
        return beats.first().copied().into_iter().collect();
    }
    let at = |t: f64| ((t * hz).round() as usize).min(low.len().saturating_sub(1));
    // The low-end hit at each beat (the strongest rise within 30 ms).
    let hit: Vec<f64> = beats.iter().map(|&b| (at(b).saturating_sub(3)..=(at(b) + 3).min(low.len() - 1)).map(|i| low[i] as f64).fold(0.0, f64::max)).collect();
    // The harmony of each beat's span, and how much it changes from the beat before (chords move on the bar).
    let span = |i: usize| -> [f64; 12] {
        let (a, b) = (at(beats[i]), if i + 1 < beats.len() { at(beats[i + 1]) } else { chroma.len() });
        let mut c = [0f64; 12];
        for h in chroma.iter().take(b.max(a + 1)).skip(a) {
            for k in 0..12 {
                c[k] += h[k] as f64;
            }
        }
        c
    };
    let spans: Vec<[f64; 12]> = (0..beats.len()).map(span).collect();
    let change = |i: usize| -> f64 {
        if i < 1 {
            return 0.0;
        }
        let (a, b) = (&spans[i], &spans[i - 1]);
        let dot: f64 = (0..12).map(|k| a[k] * b[k]).sum();
        let (na, nb) = (a.iter().map(|v| v * v).sum::<f64>().sqrt(), b.iter().map(|v| v * v).sum::<f64>().sqrt());
        if na * nb > 0.0 { 1.0 - dot / (na * nb) } else { 0.0 }
    };
    let z = |v: &[f64]| {
        let m = v.iter().sum::<f64>() / v.len() as f64;
        let sd = (v.iter().map(|x| (x - m) * (x - m)).sum::<f64>() / v.len() as f64).sqrt().max(1e-9);
        v.iter().map(|x| (x - m) / sd).collect::<Vec<f64>>()
    };
    let (hz_hit, hz_change) = (z(&hit), z(&(0..beats.len()).map(change).collect::<Vec<_>>()));
    let phase = (0..4)
        .max_by(|&a, &b| {
            let s = |p: usize| (p..beats.len()).step_by(4).map(|i| hz_hit[i] + 0.5 * hz_change[i]).sum::<f64>() / ((beats.len() - p).div_ceil(4)) as f64;
            s(a).total_cmp(&s(b))
        })
        .unwrap_or(0);
    beats.iter().skip(phase).step_by(4).copied().collect()
}

/// The onsets as transients (the faint ones left out): each one's strength (the onset envelope there) and its band. A hit is low when its
/// low end (under 150 Hz) rises at least half as much as its mids (kicks, bass); otherwise it's high when the rise
/// above the low end centres high (hats, cymbals, shakers) and mid below that (snares, claps, vocals). Where the
/// line between those lies depends on the song (its mix, its sample rate), so it's found from the song: the
/// non-low hits' centres split into two groups, the line halfway between them; 5 kHz when they don't split clearly.
/// Two groups of values (1D k-means from the lowest and highest): their centres, lowest first.
fn two_groups(v: &[f64]) -> Option<(f64, f64)> {
    if v.len() < 4 {
        return None;
    }
    let (mut a, mut b) = (v.iter().copied().fold(f64::INFINITY, f64::min), v.iter().copied().fold(f64::NEG_INFINITY, f64::max));
    for _ in 0..20 {
        let mid = (a + b) / 2.0;
        let (lo, hi): (Vec<f64>, Vec<f64>) = v.iter().partition(|x| **x <= mid);
        if lo.is_empty() || hi.is_empty() {
            return None;
        }
        (a, b) = (lo.iter().sum::<f64>() / lo.len() as f64, hi.iter().sum::<f64>() / hi.len() as f64);
    }
    Some((a, b))
}

pub fn classify(onsets: &[f64], env: &[f32], rise: &[Vec<f32>; 3], centroid: &[f32], hz: f64) -> Vec<Transient> {
    let hop = |t: f64| ((t * hz).round() as usize).min(env.len().saturating_sub(1));
    // The strongest rise within ±10 ms, and the centroid where it is.
    let peak = |r: &Vec<f32>, h: usize| (h.saturating_sub(1)..=(h + 1).min(r.len() - 1)).max_by(|a, b| r[*a].total_cmp(&r[*b])).unwrap_or(h);
    let feat = |t: f64| {
        let h = hop(t);
        (rise[0][peak(&rise[0], h)] as f64, rise[1][peak(&rise[1], h)] as f64, centroid[peak(&rise[2], h)] as f64)
    };
    // The groups come from the clear hits only (a quarter of a strong one's rise or more): faint tails would make
    // a group of their own.
    let size = |t: f64| {
        let h = hop(t);
        rise[1][peak(&rise[1], h)] as f64 + rise[2][peak(&rise[2], h)] as f64
    };
    let mut sizes: Vec<f64> = onsets.iter().map(|t| size(*t)).collect();
    sizes.sort_by(|a, b| a.total_cmp(b));
    let strong = sizes.get(((sizes.len() as f64 * 0.9) as usize).min(sizes.len().saturating_sub(1))).copied().unwrap_or(0.0) * 0.25;
    let cs: Vec<f64> = onsets.iter().filter(|t| size(**t) >= strong).map(|t| feat(*t)).filter(|(lo, mid, _)| *lo < 0.5 * mid).map(|f| f.2).collect();
    let line = two_groups(&cs).filter(|(a, b)| b - a > 800.0).map_or(5000.0, |(a, b)| (a + b) / 2.0);
    onsets
        .iter()
        .map(|&t| {
            let h = hop(t);
            let (lo, mid, c) = feat(t);
            let band = if lo >= 0.5 * mid { "low" } else if c > line { "high" } else { "mid" };
            Transient { t: js_round(t * 1000.0) / 1000.0, strength: js_round(env[h] as f64 * 100.0) / 100.0, band: band.to_string() }
        })
        // Faint ones (a fifth of the loudest hit or less: tails, ghost notes) aren't transients.
        .filter(|x| x.strength >= 0.2)
        .collect()
}/// The key whose Krumhansl-Kessler profile correlates best with the chroma.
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

/// Tempo from the onset envelope: autocorrelation over 60–200 BPM, refined to 0.1 BPM, then the beat phase that
/// lines up best with the envelope.
///
/// Which tempo of a song's family it reports: the strongest raw periodicity, or its double or half when that
/// lands in 90–180 BPM and is nearly as strong, as DJ software does (jungle's 87 reads as 174). Never a
/// two-thirds or three-halves relative: weighting every tempo toward 120 BPM, as this did before, let a weaker
/// 2/3 relation win (a 174 BPM jungle track read as 115.4).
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
        s
    };
    // The best tempo within ±`reach` of `around`, to 0.1 BPM, and its score.
    let refine = |around: f64, reach: f64| {
        let (mut best, mut best_s) = (around, f64::NEG_INFINITY);
        let mut bpm = (around - reach).max(60.0);
        while bpm <= (around + reach).min(200.0) + 1e-9 {
            let s = score(bpm);
            if s > best_s {
                (best, best_s) = (bpm, s);
            }
            bpm += 0.1;
        }
        (best, best_s)
    };
    let (mut peak, mut peak_s) = (120.0, f64::NEG_INFINITY);
    let mut all = Vec::new();
    let mut bpm = 60.0;
    while bpm <= 200.0 {
        let s = score(bpm);
        all.push(s);
        if s > peak_s {
            (peak, peak_s) = (bpm, s);
        }
        bpm += 0.5;
    }
    let _ = (peak, peak_s);
    // Candidates: the strongest periodicities (local peaks), with their doubles and halves.
    let grid: Vec<f64> = (0..all.len()).map(|i| 60.0 + i as f64 * 0.5).collect();
    let mut peaks: Vec<usize> = (1..all.len().saturating_sub(1)).filter(|&i| all[i] > all[i - 1] && all[i] >= all[i + 1] && all[i] > 0.0).collect();
    peaks.sort_by(|a, b| all[*b].total_cmp(&all[*a]));
    let mut cands: Vec<(f64, f64)> = vec![];
    for &i in peaks.iter().take(5) {
        for b in [grid[i], grid[i] * 2.0, grid[i] / 2.0] {
            if (60.0..=200.0).contains(&b) && !cands.iter().any(|(c, _)| (c - b).abs() < 1.0) {
                cands.push(refine(b, 0.6));
            }
        }
    }
    // Which one the music keeps hitting: the mean of the envelope on its beat grid at its best phase. A tempo's
    // 2/3 or 3/2 relative lands on a hit only every other step.
    let on_grid = |bpm: f64| {
        let period = 60.0 / bpm * hz;
        let mut best = 0.0f64;
        let mut p = 0.0;
        while p < period {
            let (mut s, mut k, mut t) = (0.0f64, 0.0f64, p);
            while t < n as f64 {
                s += env.get(js_round(t) as usize).map_or(0.0, |v| *v as f64);
                k += 1.0;
                t += period;
            }
            best = best.max(s / k.max(1.0));
            p += 1.0;
        }
        best
    };
    let (peak, peak_s) = cands.iter().copied().max_by(|a, b| on_grid(a.0).total_cmp(&on_grid(b.0))).unwrap_or((120.0, 0.0));
    // Its double and half, where they're nearly as strong; the one in 90–180 BPM is reported.
    let family: Vec<(f64, f64)> = [peak / 2.0, peak, peak * 2.0]
        .into_iter()
        .filter(|b| (60.0..=200.0).contains(b))
        .map(|b| if b == peak { (peak, peak_s) } else { refine(b, 1.0) })
        .filter(|(_, s)| *s >= peak_s * 0.7)
        .collect();
    let (best, best_s) = family.iter().copied().find(|(b, _)| (90.0..180.0).contains(b)).unwrap_or((peak, peak_s));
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

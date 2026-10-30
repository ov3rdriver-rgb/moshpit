// Audio: probing, decoding to PCM, a playback copy for Web Audio, waveform peaks and offline analysis.
import { ffmpegBin, ffprobeBin, runToEnd } from './ffmpeg';
import type { AudioAnalysis, AudioInfo } from './types';

export async function probeAudio(path: string): Promise<AudioInfo> {
  const json = JSON.parse((await runToEnd(ffprobeBin(), ['-v', 'error', '-print_format', 'json', '-show_streams', '-show_format', path])).toString());
  const a = (json.streams ?? []).find((s: { codec_type: string }) => s.codec_type === 'audio');
  if (!a) throw new Error('That file has no audio.');
  return {
    duration: Number(a.duration ?? json.format?.duration ?? 0),
    sampleRate: Number(a.sample_rate) || 48000,
    channels: Number(a.channels) || 2,
    codec: String(a.codec_name),
  };
}

/** Decode the first audio stream to mono float PCM at `rate` (for analysis). */
export async function decodeMono(path: string, rate = 22050): Promise<Float32Array> {
  const b = await runToEnd(ffmpegBin(), ['-v', 'error', '-nostdin', '-i', path, '-vn', '-ac', '1', '-ar', String(rate), '-f', 'f32le', 'pipe:1']);
  return new Float32Array(b.buffer.slice(b.byteOffset, b.byteOffset + (b.length - (b.length % 4))));
}

/** A 48 kHz stereo FLAC copy that Web Audio can decode, whatever the source container (video files included). */
export function makePlaybackCopy(path: string, out: string) {
  return runToEnd(ffmpegBin(), ['-v', 'error', '-nostdin', '-y', '-i', path, '-vn', '-ac', '2', '-ar', '48000', '-c:a', 'flac', out]);
}

// ---------- analysis ----------

/** In-place radix-2 FFT (re/im of length 2^k). */
function fft(re: Float32Array, im: Float32Array) {
  const n = re.length;
  for (let i = 1, j = 0; i < n; i++) {
    let bit = n >> 1;
    for (; j & bit; bit >>= 1) j ^= bit;
    j ^= bit;
    if (i < j) {
      [re[i], re[j]] = [re[j], re[i]];
      [im[i], im[j]] = [im[j], im[i]];
    }
  }
  for (let len = 2; len <= n; len <<= 1) {
    const ang = (-2 * Math.PI) / len, wr = Math.cos(ang), wi = Math.sin(ang);
    for (let i = 0; i < n; i += len) {
      let cr = 1, ci = 0;
      for (let k = 0; k < len / 2; k++) {
        const a = i + k, b = a + len / 2;
        const tr = re[b] * cr - im[b] * ci, ti = re[b] * ci + im[b] * cr;
        re[b] = re[a] - tr; im[b] = im[a] - ti;
        re[a] += tr; im[a] += ti;
        const nr = cr * wr - ci * wi;
        ci = cr * wi + ci * wr;
        cr = nr;
      }
    }
  }
}

/** Band edges (Hz), log-spaced: sub, bass, low-mid, mid, upper-mid, presence, brilliance, air. */
export const BAND_EDGES = [30, 60, 150, 400, 1000, 2500, 5000, 9000, 11025];
export const BAND_NAMES = ['sub', 'bass', 'low mid', 'mid', 'upper mid', 'presence', 'brilliance', 'air'];

const q = (v: number) => Math.max(0, Math.min(255, Math.round(v * 255)));

/**
 * Per-hop features at `FEATURE_RATE` per second, normalised 0–1 and stored as bytes: level (RMS), 8 bands,
 * spectral flux; onset times; and a tempo estimate (BPM and the time of the first beat).
 */
export function analyze(pcm: Float32Array, rate: number): AudioAnalysis {
  const hz = 100, hop = rate / hz, N = 1024, hops = Math.max(1, Math.floor(pcm.length / hop));
  const win = new Float32Array(N).map((_, i) => 0.5 - 0.5 * Math.cos((2 * Math.PI * i) / (N - 1)));
  const rms = new Float32Array(hops), flux = new Float32Array(hops);
  const bands = BAND_NAMES.map(() => new Float32Array(hops));
  const binOf = (f: number) => Math.min(N / 2, Math.round((f / rate) * N));
  const edges = BAND_EDGES.map(binOf);
  // Chroma: each bin between 60 Hz and 5 kHz votes for its pitch class, summed over the whole file (for the key).
  const chroma = new Float32Array(12), pitchClass = new Int8Array(N / 2).fill(-1);
  for (let k = binOf(60); k < binOf(5000); k++) pitchClass[k] = ((Math.round(12 * Math.log2(((k * rate) / N) / 440)) % 12) + 12 + 9) % 12;
  let prev = new Float32Array(N / 2);
  const re = new Float32Array(N), im = new Float32Array(N);
  for (let h = 0; h < hops; h++) {
    const c = Math.floor(h * hop);
    let sq = 0;
    for (let i = 0; i < N; i++) {
      const s = pcm[c - N / 2 + i] ?? 0;
      re[i] = s * win[i];
      im[i] = 0;
      if (i >= N / 2 - hop / 2 && i < N / 2 + hop / 2) sq += s * s;
    }
    rms[h] = Math.sqrt(sq / hop);
    fft(re, im);
    const mag = new Float32Array(N / 2);
    let fl = 0;
    for (let k = 1; k < N / 2; k++) {
      mag[k] = Math.log1p(Math.hypot(re[k], im[k]));
      const d = mag[k] - prev[k];
      if (d > 0) fl += d;
      if (pitchClass[k] >= 0) chroma[pitchClass[k]] += mag[k];
    }
    flux[h] = fl;
    prev = mag;
    for (let b = 0; b < bands.length; b++) {
      let e = 0;
      for (let k = edges[b]; k < Math.max(edges[b] + 1, edges[b + 1]); k++) e += mag[k];
      bands[b][h] = e / Math.max(1, edges[b + 1] - edges[b]);
    }
  }
  const norm = (a: Float32Array) => {
    let m = 0;
    for (const v of a) if (v > m) m = v;
    return m > 0 ? a.map((v) => v / m) : a;
  };

  // Onsets: flux peaks above a local adaptive threshold (median + margin), at least 60 ms apart.
  const nflux = norm(flux), onsets: number[] = [];
  const W = 15;
  for (let h = 1; h < hops - 1; h++) {
    const lo = Math.max(0, h - W), hi = Math.min(hops, h + W + 1);
    const local = Array.from(nflux.subarray(lo, hi)).sort((a, b) => a - b);
    const thr = local[local.length >> 1] * 1.5 + 0.06;
    if (nflux[h] > thr && nflux[h] >= nflux[h - 1] && nflux[h] > nflux[h + 1] && (!onsets.length || h / hz - onsets.at(-1)! > 0.06)) onsets.push(h / hz);
  }

  return {
    rate: hz,
    duration: pcm.length / rate,
    rms: Array.from(norm(rms), q),
    bands: bands.map((b) => Array.from(norm(b), q)),
    flux: Array.from(nflux, q),
    onsets: onsets.map((t) => Math.round(t * 1000) / 1000),
    tempo: estimateTempo(nflux, hz),
    key: estimateKey(chroma),
  };
}

export const NOTE_NAMES = ['C', 'C♯', 'D', 'E♭', 'E', 'F', 'F♯', 'G', 'A♭', 'A', 'B♭', 'B'];
// Krumhansl-Kessler key profiles: how much each scale degree belongs in a major / minor key.
const MAJOR = [6.35, 2.23, 3.48, 2.33, 4.38, 4.09, 2.52, 5.19, 2.39, 3.66, 2.29, 2.88];
const MINOR = [6.33, 2.68, 3.52, 5.38, 2.6, 3.53, 2.54, 4.75, 3.98, 2.69, 3.34, 3.17];

/**
 * The key whose profile correlates best with a 12-bin chroma (pitch classes C…B). Confidence is how far the
 * best key stands above the runner-up (0: a toss-up, 1: unambiguous).
 */
export function estimateKey(chroma: ArrayLike<number>): NonNullable<AudioAnalysis['key']> {
  const c = Array.from(chroma), mean = c.reduce((a, b) => a + b, 0) / 12;
  const corr = (profile: number[], root: number) => {
    const pm = profile.reduce((a, b) => a + b, 0) / 12;
    let num = 0, da = 0, db = 0;
    for (let i = 0; i < 12; i++) {
      const a = c[(i + root) % 12] - mean, b = profile[i] - pm;
      num += a * b;
      da += a * a;
      db += b * b;
    }
    return da > 0 ? num / Math.sqrt(da * db) : 0;
  };
  const scores: { root: number; mode: 'major' | 'minor'; r: number }[] = [];
  for (let root = 0; root < 12; root++) scores.push({ root, mode: 'major', r: corr(MAJOR, root) }, { root, mode: 'minor', r: corr(MINOR, root) });
  scores.sort((a, b) => b.r - a.r);
  const [best, next] = scores;
  const confidence = best.r > 0 ? Math.max(0, Math.min(1, (best.r - next.r) / best.r)) : 0;
  return { name: `${NOTE_NAMES[best.root]} ${best.mode}`, root: best.root, mode: best.mode, confidence: Math.round(confidence * 100) / 100 };
}

/**
 * Tempo from the onset envelope: autocorrelation over 60–200 BPM, weighted toward 90–150, refined to 0.1 BPM;
 * then the beat phase that lines up best with the envelope. Confidence is the peak's prominence (0–1).
 */
export function estimateTempo(env: Float32Array, hz: number): { bpm: number; offset: number; confidence: number } {
  const n = env.length;
  if (n < hz * 4) return { bpm: 120, offset: 0, confidence: 0 };
  const mean = env.reduce((a, b) => a + b, 0) / n;
  const x = env.map((v) => v - mean);
  const score = (bpm: number) => {
    const lag = (60 / bpm) * hz;
    let s = 0;
    for (let i = 0; i + lag + 1 < n; i++) {
      const j = i + lag, j0 = Math.floor(j), f = j - j0;
      s += x[i] * (x[j0] * (1 - f) + x[j0 + 1] * f);
    }
    // A gentle preference for common dance and hip-hop tempos over their halves and doubles.
    const w = Math.exp(-0.5 * Math.pow(Math.log2(bpm / 120) / 0.7, 2));
    return s * w;
  };
  let best = 120, bestS = -Infinity;
  const all: number[] = [];
  for (let bpm = 60; bpm <= 200; bpm += 0.5) {
    const s = score(bpm);
    all.push(s);
    if (s > bestS) { bestS = s; best = bpm; }
  }
  for (let bpm = best - 0.5; bpm <= best + 0.5; bpm += 0.1) {
    const s = score(bpm);
    if (s > bestS) { bestS = s; best = bpm; }
  }
  const sorted = [...all].sort((a, b) => a - b), median = sorted[sorted.length >> 1];
  const confidence = bestS > 0 ? Math.max(0, Math.min(1, (bestS - median) / bestS)) : 0;
  // Phase: the offset within one beat whose comb of beats collects the most onset energy.
  const period = (60 / best) * hz;
  let phase = 0, phaseS = -Infinity;
  for (let p = 0; p < period; p++) {
    let s = 0;
    for (let t = p; t < n; t += period) s += env[Math.round(t)] ?? 0;
    if (s > phaseS) { phaseS = s; phase = p; }
  }
  return { bpm: Math.round(best * 10) / 10, offset: Math.round((phase / hz) * 1000) / 1000, confidence: Math.round(confidence * 100) / 100 };
}

/** Waveform peaks: the loudest sample in each of `perSecond` buckets a second, as bytes. */
export function peaks(pcm: Float32Array, rate: number, perSecond = 100): number[] {
  const size = rate / perSecond, out: number[] = [];
  for (let i = 0; i < pcm.length; i += size) {
    let m = 0;
    for (let j = Math.floor(i); j < Math.min(pcm.length, i + size); j++) m = Math.max(m, Math.abs(pcm[j]));
    out.push(q(Math.min(1, m)));
  }
  return out;
}

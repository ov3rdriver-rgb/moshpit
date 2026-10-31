// Audio in the renderer: decoded buffers per media item, analysis and peaks, and a Web Audio mix of a comp's
// audio tracks that plays in sync with the playhead (and drives the playback clock while it plays).
import type { Comp, MediaItem } from '@moshpit/engine';
import { audibleClips, audioFades, audioSpan } from '@moshpit/project';
import type { AudioData } from '../shared/api';
import { store } from './store';

const data = new Map<string, AudioData>();
const buffers = new Map<string, Promise<AudioBuffer>>();
const preparing = new Map<string, Promise<AudioData>>();
let ctx: AudioContext | null = null;

const context = () => (ctx ??= new AudioContext({ latencyHint: 'interactive' }));

/** The file whose audio a media item plays: itself (audio files and videos with sound). */
const hasSound = (m: MediaItem) => !!(m.audio || m.video?.hasAudio);

/** Fetch (or make) the playback copy, analysis and peaks for a media item's audio. */
export function prepareAudio(m: MediaItem): Promise<AudioData> | null {
  if (!hasSound(m) || !m.path) return null;
  const done = data.get(m.hash);
  if (done) return Promise.resolve(done);
  let job = preparing.get(m.hash);
  if (!job) {
    job = window.moshpit.audioPrepare(m.path, m.hash).then((d) => {
      data.set(m.hash, d);
      store.setState((s) => ({ audioReady: { ...s.audioReady, [m.hash]: true } }));
      return d;
    });
    job.finally(() => preparing.delete(m.hash));
    preparing.set(m.hash, job);
  }
  return job;
}

export const audioData = (hash: string) => data.get(hash);

/** A media item's audio backwards (made once, for reversed clips). */
const reversed = new Map<string, Promise<AudioBuffer>>();
function reversedBuffer(m: MediaItem): Promise<AudioBuffer> {
  let r = reversed.get(m.hash);
  if (!r) {
    r = buffer(m).then((b) => {
      const out = context().createBuffer(b.numberOfChannels, b.length, b.sampleRate);
      for (let ch = 0; ch < b.numberOfChannels; ch++) {
        const d = b.getChannelData(ch).slice();
        d.reverse();
        out.copyToChannel(d, ch);
      }
      return out;
    });
    r.catch(() => reversed.delete(m.hash));
    reversed.set(m.hash, r);
  }
  return r;
}

function buffer(m: MediaItem): Promise<AudioBuffer> {
  let b = buffers.get(m.hash);
  if (!b) {
    b = (async () => {
      const d = data.get(m.hash) ?? (await prepareAudio(m));
      if (!d) throw new Error(`${m.name} has no audio.`);
      const bytes = await (await fetch(d.url)).arrayBuffer();
      return context().decodeAudioData(bytes);
    })();
    b.catch(() => buffers.delete(m.hash));
    buffers.set(m.hash, b);
  }
  return b;
}

// ---------- playback ----------

let sources: AudioBufferSourceNode[] = [];
/** AudioContext time at which comp time 0 would have played; null when not playing. */
let base: number | null = null;
let session = 0;

const LEAD = 0.08; // seconds between scheduling and sound, so every clip starts together

function stopSources() {
  for (const s of sources) {
    try {
      s.stop();
    } catch {
      /* already stopped */
    }
    s.disconnect();
  }
  sources = [];
}

/**
 * Start the comp's audible clips from comp time `t` (seconds), up to `until`. Resolves once scheduled, or
 * immediately with false when there's nothing to hear (the player then keeps its own clock).
 */
export async function startAudio(comp: Comp, at: number | (() => number), until: number): Promise<boolean> {
  stopAudio();
  let t = typeof at === 'function' ? at() : at;
  const mine = ++session;
  const p = store.getState().project, fps = comp.fps;
  // Each clip with its fades and how far it plays on past its end (across a transition on its picture).
  const clips = audibleClips(comp)
    .map((a) => ({ ...a, fades: audioFades(p, comp, a.clip) }))
    .filter(({ clip, fades }) => (clip.start + clip.length) / fps + fades.tail > t && clip.start / fps < until);
  if (!clips.length) return false;
  const c = context();
  if (c.state !== 'running') await c.resume();
  const bufs = await Promise.all(clips.map(({ clip }) => {
    const m = p.media.find((x) => x.id === clip.media);
    return m ? (clip.reverse ? reversedBuffer(m) : buffer(m)).catch(() => null) : Promise.resolve(null);
  }));
  if (mine !== session) return false;
  // Decoding can take a moment the first time: join wherever playback has got to by now.
  if (typeof at === 'function') t = at();
  const now = c.currentTime + LEAD;
  base = now - t;
  clips.forEach(({ clip, gain, fades }, i) => {
    const b = bufs[i];
    if (!b || gain <= 0) return;
    const s0 = clip.start / fps, end = s0 + clip.length / fps + fades.tail, s1 = Math.min(end, until);
    const from = Math.max(t, s0);
    if (s1 <= from) return;
    // The stretch of the file this window plays, at the clip's speed and direction (a reversed clip plays the
    // reversed buffer, on which the file's end is 0).
    const span = audioSpan(clip, b.duration, from - s0, s1 - s0);
    if (!span) return;
    const offset = span.reverse ? b.duration - (span.start + span.duration) : span.start;
    const src = c.createBufferSource(), g = c.createGain();
    src.buffer = b;
    src.playbackRate.value = span.speed;
    // Fades: linear ramps in clip time, starting from wherever in a fade playback begins.
    const { fadeIn, fadeOut } = fades, t0 = base! + from;
    const env = (t: number) => Math.min(fadeIn ? (t - s0) / fadeIn : 1, fadeOut ? (end - t) / fadeOut : 1, 1);
    g.gain.setValueAtTime(gain * Math.max(0, env(from)), t0);
    if (fadeIn && s0 + fadeIn > from) g.gain.linearRampToValueAtTime(gain * env(s0 + fadeIn), base! + s0 + fadeIn);
    if (fadeOut && end - fadeOut >= from) {
      g.gain.setValueAtTime(gain * env(end - fadeOut), base! + end - fadeOut);
      g.gain.linearRampToValueAtTime(0, base! + end);
    } else if (fadeOut) g.gain.linearRampToValueAtTime(0, base! + end);
    src.connect(g).connect(c.destination);
    src.start(t0, offset, span.duration);
    sources.push(src);
  });
  return true;
}

export function stopAudio() {
  session++;
  stopSources();
  base = null;
}

/** Comp time (seconds) by the audio clock, or null when audio isn't driving playback. */
export const audioTime = () => (base !== null && ctx ? ctx.currentTime - base : null);

/** A short snippet at comp time `t` while scrubbing, so you hear where you are. */
let lastScrub = 0;
export async function scrubAudio(comp: Comp, t: number) {
  const now = performance.now();
  if (now - lastScrub < 60) return;
  lastScrub = now;
  if (await startAudio(comp, t, t + 0.09)) setTimeout(() => base !== null && audioTime()! > t + 0.09 && stopAudio(), 150);
}

(globalThis as unknown as { __moshpitAudio?: () => unknown }).__moshpitAudio = () => ({ state: ctx?.state, time: ctx?.currentTime, base, sources: sources.length });

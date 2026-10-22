// Audio in the renderer: decoded buffers per media item, analysis and peaks, and a Web Audio mix of a comp's
// audio tracks that plays in sync with the playhead (and drives the playback clock while it plays).
import type { Comp, MediaItem } from '@moshpit/engine';
import { audibleClips } from '@moshpit/project';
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
  const clips = audibleClips(comp).filter(({ clip }) => (clip.start + clip.length) / fps > t && clip.start / fps < until);
  if (!clips.length) return false;
  const c = context();
  if (c.state !== 'running') await c.resume();
  const bufs = await Promise.all(clips.map(({ clip }) => {
    const m = p.media.find((x) => x.id === clip.media);
    return m ? buffer(m).catch(() => null) : Promise.resolve(null);
  }));
  if (mine !== session) return false;
  // Decoding can take a moment the first time: join wherever playback has got to by now.
  if (typeof at === 'function') t = at();
  const now = c.currentTime + LEAD;
  base = now - t;
  clips.forEach(({ clip, gain }, i) => {
    const b = bufs[i];
    if (!b || gain <= 0) return;
    const s0 = clip.start / fps, s1 = Math.min((clip.start + clip.length) / fps, until);
    const from = Math.max(t, s0);
    if (s1 <= from) return;
    const offset = clip.in + (from - s0);
    if (offset >= b.duration) return;
    const src = c.createBufferSource(), g = c.createGain();
    src.buffer = b;
    g.gain.value = gain;
    src.connect(g).connect(c.destination);
    src.start(base! + from, offset, Math.min(s1 - from, b.duration - offset));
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

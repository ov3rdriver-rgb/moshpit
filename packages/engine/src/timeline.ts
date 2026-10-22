// Timeline evaluation: which clips are live at a frame, what source frames they need, and the composite.
import { BASE_PARAMS, type BaseParams } from './basemix';
import { resolveParams } from './params';
import type { EffectInstance, Still } from './model';
import { fitSources, frameSize, renderStill, runChain, type RenderResult } from './pipeline';
import type { Frame, Raster } from './types';
import { makeFrame } from './util';

export interface VideoMeta {
  fps: number;
  /** Seconds. */
  duration: number;
  frames: number;
  hasAudio: boolean;
}

export type MediaOrigin = 'file' | 'sample' | 'resample';

export interface MediaItem {
  id: string;
  name: string;
  /** SHA-256 of an encoded image, or a quick hash (size + head + tail) of a video. */
  hash: string;
  width: number;
  height: number;
  origin: MediaOrigin;
  /** Absolute path in memory; project-relative in the file. */
  path?: string;
  video?: VideoMeta;
  /** Present for audio-only files (songs, stems). Videos with sound say so in `video.hasAudio`. */
  audio?: { duration: number; sampleRate: number; channels: number };
  /** How a resampled range was made, so it can be re-rendered. */
  resample?: { comp: string; from: number; to: number; seed: number };
}

/**
 * A clip source: a media item, another comp, or (mosh clips only) the composite of the tracks below.
 * `in` is seconds into a video, or frames into a comp.
 */
export type ClipSource = { media: string; in?: number } | { comp: string; in?: number } | { below: true };

/**
 * A media clip is one source and a chain, like a clip in an NLE. A mosh clip is a container: several sources
 * (which can include the tracks below it) combined by a base mix, then a chain.
 */
export type ClipKind = 'media' | 'mosh';

export interface Clip {
  id: string;
  kind: ClipKind;
  /** First comp frame. */
  start: number;
  /** Length in frames. */
  length: number;
  sources: ClipSource[];
  base: BaseParams;
  chain: EffectInstance[];
}

/** Track blends: normal plus the canvas modes the base mix offers. */
export const TRACK_BLENDS = [
  'normal', 'screen', 'multiply', 'difference', 'exclusion', 'overlay', 'hard-light', 'lighter', 'hue', 'color-dodge',
] as const;
export type TrackBlend = (typeof TRACK_BLENDS)[number];

export interface Track {
  id: string;
  name: string;
  blend: TrackBlend;
  opacity: number;
  mute: boolean;
  solo: boolean;
  clips: Clip[];
}

/** A piece of audio on an audio track: `media` from `in` seconds, at `gain`, for `length` comp frames. */
export interface AudioClip {
  id: string;
  start: number;
  length: number;
  media: string;
  in: number;
  /** Linear gain (1 is unchanged). */
  gain: number;
}

/** An audio track: stems, a mix, or a video's sound. Tracks are mixed for playback and export. */
export interface AudioTrack {
  id: string;
  name: string;
  /** Linear gain (1 is unchanged). */
  gain: number;
  mute: boolean;
  solo: boolean;
  clips: AudioClip[];
}

export interface Comp {
  id: string;
  name: string;
  fps: number;
  frames: number;
  longSide: number;
  aspect: string;
  background: string;
  seed: number;
  /** tracks[0] is the top track: it composites last. */
  tracks: Track[];
  /** Runs on the composite of all tracks. */
  finalChain: EffectInstance[];
  /** Audio tracks, top to bottom; they don't affect the picture. */
  audio: AudioTrack[];
}

export interface Tempo {
  bpm: number;
  /** Seconds from frame 0 to the first downbeat. */
  offset: number;
  beatsPerBar: number;
}

export interface Marker {
  id: string;
  frame: number;
  name: string;
}

/** The timeline part of a project: what the engine needs to render any comp. */
export interface Timeline {
  media: MediaItem[];
  comps: Comp[];
  tempo: Tempo;
  markers: Marker[];
}

export const findComp = (t: Timeline, id: string) => t.comps.find((c) => c.id === id);
export const findMedia = (t: Timeline, id: string) => t.media.find((m) => m.id === id);

/** The clip live on a track at a frame (clips on a track never overlap). */
export const clipAt = (track: Track, frame: number) => track.clips.find((c) => frame >= c.start && frame < c.start + c.length);

/** Tracks that render: unmuted, and only soloed ones when any track is soloed. */
export function liveTracks(comp: Comp): Track[] {
  const solo = comp.tracks.some((t) => t.solo);
  return comp.tracks.filter((t) => !t.mute && (!solo || t.solo));
}

/** True when `comp` uses `target` anywhere below it (or is it): adding target as a source would loop. */
export function compDependsOn(t: Timeline, compId: string, target: string, seen = new Set<string>()): boolean {
  if (compId === target) return true;
  if (seen.has(compId)) return false;
  seen.add(compId);
  const c = findComp(t, compId);
  return !!c?.tracks.some((tr) => tr.clips.some((cl) => cl.sources.some((s) => 'comp' in s && compDependsOn(t, s.comp, target, seen))));
}

/** Pixel size of a source's natural image, for "first image" aspect. */
function sourceSize(t: Timeline, s: ClipSource, depth = 0): [number, number] | null {
  if ('below' in s) return null;
  if ('media' in s) {
    const m = findMedia(t, s.media);
    return m && m.width > 0 ? [m.width, m.height] : null;
  }
  const c = findComp(t, s.comp);
  return c && depth < 8 ? compSize(t, c, c.longSide, depth + 1) : null;
}

/** A comp's output size at a long side. "first image" takes the first source of the earliest clip. */
export function compSize(t: Timeline, comp: Comp, longSide = comp.longSide, depth = 0): [number, number] {
  let first: Frame | undefined;
  if (comp.aspect === 'first image') {
    const clips = comp.tracks.flatMap((tr) => tr.clips).sort((a, b) => a.start - b.start);
    for (const c of clips) {
      const s0 = c.sources.find((x) => !('below' in x));
      const sz = s0 && sourceSize(t, s0, depth);
      if (sz) { first = { width: sz[0], height: sz[1], data: new Uint8ClampedArray(0) }; break; }
    }
  }
  return frameSize(longSide, comp.aspect, first);
}

/** A video frame index at the comp's rate: the in-point plus the clip-local frame, held at the last frame. */
export function videoFrameIndex(media: MediaItem, inSeconds: number, local: number, fps: number) {
  const last = Math.max(0, Math.floor((media.video?.duration ?? 0) * fps) - 1);
  return Math.min(last, Math.max(0, Math.round(inSeconds * fps) + local));
}

/** A video frame the host must decode before rendering: `width`×`height` covers the clip. */
export interface VideoNeed {
  key: string;
  media: MediaItem;
  /** Frame index at `fps`, counted from the start of the file. */
  index: number;
  fps: number;
  width: number;
  height: number;
}

export const videoKey = (mediaId: string, index: number, w: number, h: number) => `${mediaId}@${index}@${w}x${h}`;

/** Cover size for a source of natural size sw×sh in a W×H frame, rounded to even pixels. */
export function coverSize(sw: number, sh: number, W: number, H: number): [number, number] {
  const sc = Math.max(W / sw, H / sh), even = (v: number) => Math.max(2, Math.round(v / 2) * 2);
  return [even(sw * sc), even(sh * sc)];
}

interface Visit {
  comp: Comp;
  frame: number;
  W: number;
  H: number;
  depth: number;
}

/** Walk every live clip source at a comp frame, recursing into nested comps. */
function walk(t: Timeline, v: Visit, onVideo: (n: VideoNeed) => void) {
  if (v.depth > 8) return;
  for (const tr of liveTracks(v.comp)) {
    const clip = clipAt(tr, v.frame);
    if (!clip) continue;
    const local = v.frame - clip.start;
    for (const s of clip.sources) {
      if ('below' in s) continue;
      if ('media' in s) {
        const m = findMedia(t, s.media);
        if (!m?.video) continue;
        const [w, h] = coverSize(m.width, m.height, v.W, v.H);
        const index = videoFrameIndex(m, s.in ?? 0, local, v.comp.fps);
        onVideo({ key: videoKey(m.id, index, w, h), media: m, index, fps: v.comp.fps, width: w, height: h });
      } else {
        const c = findComp(t, s.comp);
        if (!c) continue;
        const [W, H] = nestedSize(t, c, v);
        walk(t, { comp: c, frame: nestedFrame(c, s.in ?? 0, local), W, H, depth: v.depth + 1 }, onVideo);
      }
    }
  }
}

/** A nested comp renders at its own aspect, scaled like its parent (so previews stay proportional). */
function nestedSize(t: Timeline, c: Comp, parent: { comp: Comp; W: number; H: number }): [number, number] {
  const scale = Math.max(parent.W, parent.H) / parent.comp.longSide;
  return compSize(t, c, Math.max(8, Math.round(c.longSide * scale)));
}

/** Nested comps hold their last frame past their end. */
const nestedFrame = (c: Comp, inFrames: number, local: number) => Math.min(c.frames - 1, Math.max(0, Math.round(inFrames) + local));

/** The video frames a render of `compId` at `frame` will ask for, deduplicated. */
export function framesNeeded(t: Timeline, compId: string, frame: number, longSide?: number): VideoNeed[] {
  const comp = findComp(t, compId);
  if (!comp) return [];
  const [W, H] = compSize(t, comp, longSide ?? comp.longSide);
  const out = new Map<string, VideoNeed>();
  walk(t, { comp, frame, W, H, depth: 0 }, (n) => out.set(n.key, n));
  return [...out.values()];
}

/** A media clip's "base mix": its single source, fitted. */
const MEDIA_BASE = resolveParams(BASE_PARAMS, { mode: 'single', a: 0 });

/** Draw a layer over the composite with its track's blend and opacity. */
function composite(acc: Frame | null, layer: Frame, track: Track, W: number, H: number, raster: Raster): Frame {
  // An opaque normal layer on nothing is the result as-is: canvas compositing would round semi-transparent pixels.
  if (!acc && track.opacity >= 1 && track.blend === 'normal') return layer;
  const c = raster.canvas(W, H), x = raster.ctx(c);
  if (acc) x.drawImage(raster.fromFrame(acc), 0, 0);
  x.globalAlpha = Math.max(0, Math.min(1, track.opacity));
  x.globalCompositeOperation = track.blend === 'normal' ? 'source-over' : track.blend;
  x.drawImage(raster.fromFrame(layer), 0, 0);
  return raster.toFrame(c);
}

/** Where a host gets pixels: decoded images by media item, and pre-decoded video frames by key. */
export interface SourceProvider {
  image(media: MediaItem): Promise<Frame>;
  video(key: string): Frame | undefined;
}

/**
 * Render a comp at a frame: each live track's clip (base mix, then chain, seeded by its clip-local frame),
 * composited bottom-up with the track's blend and opacity, then the comp's final chain.
 */
export async function renderComp(
  t: Timeline, compId: string, frame: number, raster: Raster, provider: SourceProvider, longSide?: number, depth = 0,
): Promise<RenderResult> {
  const comp = findComp(t, compId);
  if (!comp) throw new Error(`No comp ${compId}.`);
  const [W, H] = compSize(t, comp, longSide ?? comp.longSide);
  const notes: Record<string, string> = {};
  // The running composite, bottom-up. Null while nothing has been drawn (transparent).
  let acc: Frame | null = null;

  for (const track of liveTracks(comp).reverse()) {
    const clip = clipAt(track, frame);
    if (!clip || depth > 8) continue;
    const local = frame - clip.start;
    const frames: Frame[] = [];
    for (const s of clip.sources) {
      if ('below' in s) {
        // The tracks under this one, composited so far.
        frames.push(acc ?? makeFrame(W, H));
      } else if ('media' in s) {
        const m = findMedia(t, s.media);
        if (!m) continue;
        if (!m.video) frames.push(await provider.image(m));
        else {
          const [w, h] = coverSize(m.width, m.height, W, H);
          const f = provider.video(videoKey(m.id, videoFrameIndex(m, s.in ?? 0, local, comp.fps), w, h));
          if (!f) throw new Error(`Video frame for ${m.name} was not supplied.`);
          frames.push(f);
        }
      } else {
        const c = findComp(t, s.comp);
        if (!c) continue;
        const [nw, nh] = nestedSize(t, c, { comp, W, H });
        const r = await renderComp(t, c.id, nestedFrame(c, s.in ?? 0, local), raster, provider, Math.max(nw, nh), depth + 1);
        frames.push(r.frame);
      }
    }
    // Each clip renders as a still at exactly the comp's size; its seed modes count from the clip start.
    // A media clip is its one source fitted to the frame, then its chain.
    const still: Still = {
      version: 1, seed: comp.seed, longSide: Math.max(W, H), aspect: `${W}:${H}`, background: comp.background,
      clip: { base: clip.kind === 'media' ? MEDIA_BASE : clip.base, chain: clip.chain },
    };
    const r = await renderStill(still, clip.kind === 'media' ? frames.slice(0, 1) : frames, raster, Math.max(W, H), local);
    Object.assign(notes, r.notes);
    acc = composite(acc, r.frame, track, W, H, raster);
  }

  let out = acc ?? makeFrame(W, H);
  if (comp.finalChain.some((f) => f.on)) {
    // The final chain sees the composite as its only source.
    const sources = fitSources([out], W, H, raster);
    out = await runChain(out, comp.finalChain, comp.seed, frame, sources, raster, notes);
  }
  return { frame: out, notes };
}

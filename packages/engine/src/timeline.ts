// Timeline evaluation: which clips are live at a frame, what source frames they need, and the composite.
import { applyAutomation, generatorAt, type AutoTrack, type FeatureSampler, type Macro, type Pattern } from './automation';
import { BASE_PARAMS, FIT_KEYS, type BaseParams } from './basemix';
import type { Lfo } from './lfo';
import { RESAMPLE_DEPTH, type Trigger } from './triggers';
import { graphHistory, runGraph, sourcesOf, type Graph, type GraphEnv, type NodeSource } from './graph';
import { stageKey, type StageCache } from './cache';
import { resolveParams } from './params';
import { hashStr } from './rng';
import type { EffectInstance, Still } from './model';
import { cachedStill, fitSources, frameSize, now, renderStill, runChain, stillKey, trace, type ChainHistory, type ChainPrevious, type RenderResult } from './pipeline';
import { gpuComposite } from './blend';
import { EFFECTS } from './registry';
import type { Frame, Raster } from './types';
import { makeFrame } from './util';
import { renderTransition, transitionMemory, type Transition } from './transitions';

export interface VideoMeta {
  fps: number;
  /** Seconds. */
  duration: number;
  frames: number;
  hasAudio: boolean;
}

export type MediaOrigin = 'file' | 'sample' | 'resample' | 'mosh' | 'live' | 'generator' | 'freeze';

/** A generated picture (solid, gradient, text): drawn by the host from these settings (generators.ts). */
export interface GeneratorSpec {
  type: string;
  params: Record<string, unknown>;
  /** LFO animators on its settings, by param key (comp time). Curves target it with `{media, param}`. */
  anim?: Record<string, Lfo>;
}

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
  /** A live input (performance mode): a camera or capture card, reopened by its label when the project loads. */
  live?: { kind: 'camera'; label: string };
  /** A generated picture: no file, drawn at the comp's size from these settings (its hash follows them). */
  generator?: GeneratorSpec;
  /** How a codec mosh was made (media pieces in seconds, encoder quality), so it can be remade. */
  codecMosh?: { pieces: { media: string; in: number; duration: number }[]; quality: number; cuts?: number[] };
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
  /** A disabled clip stays on the timeline but doesn't render (Resolve's "Enable clip", D). */
  disabled?: boolean;
  /** Shared with the audio clip carrying this clip's sound: they move, trim, split and delete together. */
  link?: string;
  /** LFO animators on base-mix params, by param name. */
  baseAnim?: Record<string, Lfo>;
  /**
   * An optional node graph around the clip (graph.ts). Its linked nodes read the clip's sources, base mix and
   * chain, which the rack edits as usual; extra nodes add branches, blends, keys and delays.
   */
  graph?: Graph;
  /**
   * Set only while rendering, by a resample trigger: the comp frame whose output of this clip feeds back in
   * as an extra source.
   */
  resampleFrom?: number;
  /** A label colour for the clip, from CLIP_COLORS. */
  color?: string;
  /** Playback speed of the clip's sources (1 is normal; frame-exact, no blending). */
  speed?: number;
  /** Play the sources backwards. */
  reverse?: boolean;
  /** Past the end of a source: hold its last frame (default), loop, or ping-pong. */
  end?: 'hold' | 'loop' | 'ping-pong';
  /**
   * How this clip hands over to the clip that starts exactly where it ends: rendered over that clip's first
   * frames, with this clip playing on underneath. Nothing happens without a clip right after.
   */
  transition?: Transition;
  /** The clip's own seed (absent: the comp's). Its effects' randomness follows it, nothing else does. */
  seed?: number;
  /** Takes: seeds kept for the clip (auditioned in Variations, picked here, or cycled with a key or a trigger). */
  takes?: number[];
}

/** The seed a clip's effects run on: its own take, else the comp's. */
export const clipSeed = (c: Pick<Comp, 'seed'>, k: Pick<Clip, 'seed'>) => k.seed ?? c.seed;

/** Clip label colours (as in Resolve). */
export const CLIP_COLORS = ['orange', 'apricot', 'yellow', 'lime', 'olive', 'green', 'teal', 'navy', 'blue', 'purple', 'violet', 'pink', 'tan', 'beige', 'brown', 'chocolate'] as const;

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
  /** A locked track can't be edited (it still renders). */
  locked?: boolean;
  /**
   * Auto-select (as on Resolve's headers): ripple edits, inserts and the cut at the playhead on another track act on
   * this one too, so it stays in sync. Absent: off (the track is left alone by edits on other tracks).
   */
  autoSelect?: boolean;
  clips: Clip[];
  /**
   * The track's insert: a chain every clip on the track passes through, after the clip's own chain and before
   * the track's blend (a DAW's channel effects). Absent in older files (none).
   */
  chain?: EffectInstance[];
  /**
   * Frozen (Ableton's): the track's picture over comp frames [from, to) was rendered to `media` (a video with
   * alpha), which plays in place of its clips, insert and transitions. Mute, solo, blend and opacity stay live.
   * Edits to the track's clips are refused until it is unfrozen.
   */
  frozen?: {
    media: string; from: number; to: number;
    /** A signature of what the render depended on when it was frozen (freezeSignature); absent in older files. */
    sig?: string;
  };
  /**
   * A return track (Ableton's): no clips of its own; its picture is the weighted sum of the tracks that
   * send to it (each track's picture after its insert, at its send level), through its own insert, then blended
   * like any track. It hears senders above it too, except one that mixes from the tracks below (its picture would
   * hold this return's) and other returns above it.
   */
  return?: boolean;
  /** Send levels (0–1) to return tracks, by return track id. Absent or 0: not sent. */
  sends?: Record<string, number>;
}

/** A track's insert chain (an empty one when it has none). */
export const trackChain = (t: Track): EffectInstance[] => t.chain ?? [];
/** How much of a track goes to a return (0–1). */
export const sendLevel = (t: Track, returnId: string) => Math.max(0, Math.min(1, t.sends?.[returnId] ?? 0));

/** A piece of audio on an audio track: `media` from `in` seconds, at `gain`, for `length` comp frames. */
export interface AudioClip {
  id: string;
  start: number;
  length: number;
  media: string;
  in: number;
  /** Linear gain (1 is unchanged). */
  gain: number;
  /** Fades, in comp frames from the clip's start and end (linear; absent means none). */
  fadeIn?: number;
  fadeOut?: number;
  /** Shared with the media clip whose sound this is: they move, trim, split and delete together. */
  link?: string;
  /** Playback speed (1 is normal), tape-style: the pitch moves with it. A linked picture clip's speed sets it. */
  speed?: number;
  /** Play the sound backwards (from the end of the file back to the in-point). */
  reverse?: boolean;
}

/** An audio track: stems, a mix, or a video's sound. Tracks are mixed for playback and export. */
export interface AudioTrack {
  id: string;
  name: string;
  /** Linear gain (1 is unchanged). */
  gain: number;
  mute: boolean;
  solo: boolean;
  /** Auto-select: ripple edits, inserts and the cut at the playhead on other tracks act on this one too (see Track). */
  autoSelect?: boolean;
  clips: AudioClip[];
}

export interface Comp {
  id: string;
  name: string;
  /** A track group's comp: the tracks shown under the group row. Kept the twin of the comp holding it (size, rate, length). */
  group?: boolean;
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
  /** The final chain as a node graph, reading the composite from `{composite: true}` source nodes. */
  finalGraph?: Graph;
  /** Audio tracks, top to bottom; they don't affect the picture. */
  audio: AudioTrack[];
  /** Automation tracks: clips that drive params over time. */
  automation: AutoTrack[];
  /** Triggers: events that reseed, toggle, gate, switch recipes or resample. */
  triggers?: Trigger[];
  /** Macros: knobs that turn several settings at once (automation.ts). Absent in older files. */
  macros?: Macro[];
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
  /** A section: the marker spans this many frames (intro, verse, drop…), shown as a band on the ruler. */
  length?: number;
  /** A label colour (CLIP_COLORS), for sections. */
  color?: string;
}

/** The timeline part of a project: what the engine needs to render any comp. */
export interface Timeline {
  media: MediaItem[];
  comps: Comp[];
  tempo: Tempo;
  markers: Marker[];
  /** Automation curves by id (shared by linked automation clips). */
  patterns: Record<string, Pattern>;
}

export const findComp = (t: Timeline, id: string) => t.comps.find((c) => c.id === id);
export const findMedia = (t: Timeline, id: string) => t.media.find((m) => m.id === id);

/** The clip live on a track at a frame (clips on a track never overlap). Disabled clips don't count. */
export const clipAt = (track: Track, frame: number) => track.clips.find((c) => !c.disabled && frame >= c.start && frame < c.start + c.length);

/** The transition into `clip`: the clip ending where it starts, if that one carries a transition. */
export function transitionInto(track: Track, clip: Clip): { from: Clip; t: Transition } | undefined {
  const from = track.clips.find((k) => k.id !== clip.id && !k.disabled && k.transition && k.start + k.length === clip.start);
  return from ? { from, t: from.transition! } : undefined;
}

/** The clip a transition on `clip` would play into: the one starting exactly where it ends. */
export const transitionTarget = (track: Track, clip: Clip) => track.clips.find((k) => k.id !== clip.id && !k.disabled && k.start === clip.start + clip.length);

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
  return !!c?.tracks.some((tr) => tr.clips.some((cl) => sourcesOf(cl).some((s) => 'comp' in s && compDependsOn(t, s.comp, target, seen))));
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
      const s0 = sourcesOf(c).find((x) => !('below' in x));
      const sz = s0 && sourceSize(t, s0, depth);
      if (sz) { first = { width: sz[0], height: sz[1], data: new Uint8ClampedArray(0) }; break; }
    }
  }
  return frameSize(longSide, comp.aspect, first);
}

/** How a clip plays its source: speed, direction, and what happens past the source's end. */
export type ClipTime = Pick<Clip, 'speed' | 'reverse' | 'end'>;

/**
 * The source-local frame a clip-local frame plays, through the clip's speed and direction and its end behaviour,
 * for a source with `n` frames from the in-point: hold stops at the last frame, loop starts over, ping-pong
 * turns around. Frame-exact (no blending), so a slowed clip stutters, as a glitch tool should.
 */
export function sourceLocal(clip: ClipTime | undefined, local: number, n: number): number {
  if (n <= 0) return 0;
  let f = Math.round(local * (clip?.speed ?? 1));
  if (clip?.reverse) f = n - 1 - f;
  const end = clip?.end ?? 'hold';
  if (end === 'loop') return ((f % n) + n) % n;
  if (end === 'ping-pong') {
    const p = Math.max(1, 2 * n - 2);
    f = ((f % p) + p) % p;
    return f >= n ? p - f : f;
  }
  return Math.min(n - 1, Math.max(0, f));
}

/** A video frame index at the comp's rate: the in-point plus the clip's playing of the rest of the video. */
export function videoFrameIndex(media: MediaItem, inSeconds: number, local: number, fps: number, clip?: ClipTime) {
  const total = Math.max(1, Math.floor((media.video?.duration ?? 0) * fps)), from = Math.min(total - 1, Math.max(0, Math.round(inSeconds * fps)));
  return from + sourceLocal(clip, local, total - from);
}

/** The frame of a nested comp a clip-local frame plays (the in-point is in frames). */
export function nestedFrameOf(c: Comp, inFrames: number, local: number, clip?: ClipTime) {
  const from = Math.min(Math.max(0, c.frames - 1), Math.max(0, inFrames));
  return from + sourceLocal(clip, local, c.frames - from);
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
  /** At most this many frames back for temporal effects (a host playing in order, whose effects carry on). */
  cap?: number;
}

/** Walk every live clip source at a comp frame, recursing into nested comps. */
function walk(t: Timeline, v: Visit, onVideo: (n: VideoNeed) => void) {
  if (v.depth > 8) return;
  const live = liveTracks(v.comp);
  for (const tr of live) {
    if (tr.frozen) {
      // A frozen track plays its proxy video: one frame, no history.
      const m = findMedia(t, tr.frozen.media);
      if (m?.video && v.frame >= tr.frozen.from && v.frame < tr.frozen.to) {
        const [w, h] = coverSize(m.width, m.height, v.W, v.H), index = videoFrameIndex(m, 0, v.frame - tr.frozen.from, v.comp.fps);
        onVideo({ key: videoKey(m.id, index, w, h), media: m, index, fps: v.comp.fps, width: w, height: h });
      }
      continue;
    }
    const clip = clipAt(tr, v.frame);
    if (!clip) continue;
    // Temporal effects (the clip's, the track insert's, and those of the returns it feeds) re-render the clip's
    // earlier frames, so their video frames are needed too.
    // A send counts when it is up, or automated (its level at this frame is decided later, by applyAutomation).
    const sending = (r: Track) => sendLevel(tr, r.id) > 0 || v.comp.automation.some((a) => a.clips.some((k) => 'track' in k.target && k.target.prop === 'send' && k.target.track === tr.id && k.target.to === r.id));
    const returnsBack = Math.max(0, ...live.filter((r) => r.return && sending(r)).map((r) => historyNeeded(trackChain(r))));
    const back = Math.min(v.frame - clip.start, v.cap ?? Infinity, (clip.graph ? graphHistory(clip.graph, historyNeeded, clip.chain) : historyNeeded(clip.chain)) + historyNeeded(trackChain(tr)) + returnsBack);
    visitClip(t, v, clip, v.frame - clip.start - back, v.frame - clip.start, onVideo);
    // Under a transition the outgoing clip plays on past its end; one with memory also needs the frames back to
    // the cut (and the outgoing clip's last frame before it), as far as the host allows.
    const into = transitionInto(tr, clip), i = v.frame - clip.start;
    if (into && i < into.t.length) {
      const tb = transitionMemory(into.t.type) ? Math.min(i + 1, v.cap ?? Infinity) : 0;
      visitClip(t, v, into.from, into.from.length + i - tb, into.from.length + i, onVideo);
      if (tb) visitClip(t, v, clip, Math.max(0, i - tb), i, onVideo);
    }
  }
}

/** Visit a clip's sources over a range of clip-local frames. */
function visitClip(t: Timeline, v: Visit, clip: Clip, from: number, to: number, onVideo: (n: VideoNeed) => void) {
  const sources = sourcesOf(clip);
  for (let local = from; local <= to; local++)
    for (const s of sources) {
      if ('below' in s) continue;
      if ('media' in s) {
        const m = findMedia(t, s.media);
        if (!m?.video) continue;
        const [w, h] = coverSize(m.width, m.height, v.W, v.H);
        const index = videoFrameIndex(m, s.in ?? 0, local, v.comp.fps, clip);
        onVideo({ key: videoKey(m.id, index, w, h), media: m, index, fps: v.comp.fps, width: w, height: h });
      } else {
        const c = findComp(t, s.comp);
        if (!c) continue;
        const [W, H] = nestedSize(t, c, v);
        walk(t, { comp: c, frame: nestedFrame(c, s.in ?? 0, local, clip), W, H, depth: v.depth + 1, cap: v.cap }, onVideo);
      }
    }
}

/** A nested comp renders at its own aspect, scaled like its parent (so previews stay proportional). */
function nestedSize(t: Timeline, c: Comp, parent: { comp: Comp; W: number; H: number }): [number, number] {
  const scale = Math.max(parent.W, parent.H) / parent.comp.longSide;
  return compSize(t, c, Math.max(8, Math.round(c.longSide * scale)));
}

/** Nested comps hold their last frame past their end. */
const nestedFrame = (c: Comp, inFrames: number, local: number, clip?: ClipTime) => nestedFrameOf(c, Math.round(inFrames), local, clip);

/** How many frames back a chain's temporal effects can read (automation clips on `frames` may read less). */
export function historyNeeded(chain: EffectInstance[]) {
  let n = 0;
  for (const fx of chain) {
    const def = EFFECTS[fx.type];
    if (!fx.on || !def?.temporal) continue;
    // Their "frames" setting is how far back they read, unless something animates it.
    const most = def.maxHistory ?? 0, set = def.historyFor ? def.historyFor(fx.params) : Number(fx.params.frames);
    const animated = fx.anim && Object.keys(fx.anim).length > 0 && def.historyFor ? true : fx.anim?.frames;
    n = Math.max(n, animated || !Number.isFinite(set) ? most : Math.min(most, set));
  }
  return n;
}

/** Whether a chain has an effect that carries on from its own previous output (hosts then render frames in order on one worker). */
export function carriesState(chain: EffectInstance[]) {
  return chain.some((fx) => fx.on && EFFECTS[fx.type]?.carries);
}

/**
 * The video frames a render of `compId` at `frame` will ask for, deduplicated. `historyCap` limits how far back
 * temporal effects' frames are fetched: a host playing in order with carrying effects needs one frame back, not
 * the whole window (which it would only replay cold).
 */
export function framesNeeded(t: Timeline, compId: string, frame: number, longSide?: number, historyCap?: number): VideoNeed[] {
  const comp = findComp(t, compId);
  if (!comp) return [];
  const [W, H] = compSize(t, comp, longSide ?? comp.longSide);
  const out = new Map<string, VideoNeed>();
  // A temporal final chain re-renders the whole comp at earlier frames.
  const finalBack = Math.min(historyCap ?? Infinity, comp.finalGraph ? graphHistory(comp.finalGraph, historyNeeded, comp.finalChain) : historyNeeded(comp.finalChain));
  for (let f = Math.max(0, frame - finalBack); f <= frame; f++)
    walk(t, { comp, frame: f, W, H, depth: 0, cap: historyCap }, (n) => out.set(n.key, n));
  return [...out.values()];
}

/** A media clip's "base mix": its single source, fitted. */
const MEDIA_BASE = resolveParams(BASE_PARAMS, { mode: 'single', a: 0 });
/** A clip's base for rendering: a media clip shows its one source, placed by its own fit params. */
const baseOf = (k: Clip): BaseParams => (k.kind === 'media' ? { ...MEDIA_BASE, ...Object.fromEntries(FIT_KEYS.map((f) => [f, resolveParams(BASE_PARAMS, k.base)[f]])) } : k.base);

/** Draw a layer over the composite with its track's blend and opacity. */
function composite(acc: Frame | null, layer: Frame, track: Track, W: number, H: number, raster: Raster): Frame {
  // An opaque normal layer on nothing is the result as-is: canvas compositing would round semi-transparent pixels.
  if (!acc && track.opacity >= 1 && track.blend === 'normal') return layer;
  if (acc && raster.gpu) return gpuComposite(raster.gpu, acc, layer, track.blend, track.opacity);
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
  /** Audio features for audio-driven automation and onset seeds (absent: those don't apply). */
  features?: FeatureSampler;
  /** A stage cache kept between renders (one per worker). Absent: nothing is cached. */
  cache?: StageCache;
  /** Anything else that changes what `image()` returns for the same media (e.g. a decode size cap). */
  cacheTag?: string;
  /**
   * Called with each stage a temporal effect reads back later (its input, and its own output), as it is cached:
   * a host hands them to other workers, so a run of frames can move between workers without re-rendering history.
   */
  share?(key: string, img: Frame, kind: 'mix' | 'step', note?: string): void;
  /** A stage this worker lacks that another may have rendered (or be rendering): the host waits for it, or gives null. */
  fetchStage?(key: string): Promise<Frame | null>;
}

/** Options for a render: run the final chain only up to a step (temporal history), and share memoised frames. */
export interface RenderOpts {
  finalCut?: number;
  memo?: Map<string, Promise<Frame | null>>;
  /** Render each clip's chain only up to its first temporal effect and share that stage (the output is discarded). */
  prerender?: boolean;
  /**
   * Return one track's picture (after its insert, before its blend) instead of the comp: the tracks below still
   * render for clips that read them; nothing above it and no final chain. Freeze renders a track this way.
   */
  onlyTrack?: string;
}

/**
 * Render a comp at a frame: each live track's clip (base mix, then chain, seeded by its clip-local frame),
 * composited bottom-up with the track's blend and opacity, then the comp's final chain.
 * Temporal effects read earlier frames through a history that re-renders the clip (or the comp) there.
 */
export async function renderComp(
  t: Timeline, compId: string, frame: number, raster: Raster, provider: SourceProvider, longSide?: number, depth = 0, opts: RenderOpts = {},
): Promise<RenderResult> {
  const found = findComp(t, compId);
  if (!found) throw new Error(`No comp ${compId}.`);
  const memo = opts.memo ?? new Map<string, Promise<Frame | null>>();
  const notes: Record<string, string> = {};
  // Automation first: the comp as its automation clips and musical seed modes make it at a frame.
  const at = (f: number) => applyAutomation(found, f, t.patterns ?? {}, t.tempo, provider.features, t.markers, t);
  const comp = at(frame);
  const [W, H] = compSize(t, comp, longSide ?? comp.longSide);
  // What earlier frames depend on (the comp as authored, its automation, tempo, markers and audio), for keys
  // of temporal steps and resample sources.
  const tsig = trace.times ? now() : 0;
  const sig = provider.cache ? stageKey('sig', found, t.patterns, t.tempo, t.markers, depth) : '';
  if (trace.times) trace.times['_sig'] = (trace.times['_sig'] ?? 0) + now() - tsig;

  /**
   * A source's raw frame at comp frame `f` (clip-local frame `local`), with a stage-cache key when it has one.
   * undefined: the source is gone (skip it). null: a history frame whose video wasn't decoded (skip the frame).
   */
  const fetchSource = async (s: NodeSource, c: Comp, local: number, f: number, below: Frame | null, time?: ClipTime): Promise<{ frame: Frame | null; key: string | null } | null | undefined> => {
    if ('composite' in s) return undefined;
    // The tracks under this one, composited so far (history frames reuse this frame's: an approximation).
    if ('below' in s) return { frame: below ?? makeFrame(W, H), key: null };
    if ('media' in s) {
      let m = findMedia(t, s.media);
      if (!m) return undefined;
      // A generator is drawn from its settings as automated at this frame (its hash follows them).
      if (m.generator) m = generatorAt(c, f, t.patterns ?? {}, t.tempo, m, provider.features);
      if (!m.video) return { frame: await provider.image(m), key: `${provider.cacheTag ?? ''}:${m.hash}` };
      const [w, h] = coverSize(m.width, m.height, W, H);
      const vk = videoKey(m.id, videoFrameIndex(m, s.in ?? 0, local, c.fps, time), w, h);
      const v = provider.video(vk);
      // A history frame the host didn't decode still has its key: its stages may be cached. If they aren't,
      // the frame is skipped (a host playing in order sends one frame back; it is only needed cold).
      if (!v && f !== frame) return { frame: null, key: `${m.hash}:${vk}` };
      if (!v) throw new Error(`Video frame for ${m.name} was not supplied.`);
      return { frame: v, key: `${m.hash}:${vk}` };
    }
    const n = findComp(t, s.comp);
    if (!n) return undefined;
    const [nw, nh] = nestedSize(t, n, { comp: c, W, H });
    const r = await renderComp(t, n.id, nestedFrame(n, s.in ?? 0, local, time), raster, provider, Math.max(nw, nh), depth + 1);
    return { frame: r.frame, key: null };
  };
  const graphMemo = new Map<string, Promise<{ frame: Frame; key: string | null } | null>>();
  /** The stage key of each clip's finished picture (by depth, clip and frame), once clipImage has made it. */
  const clipKeys = new Map<string, string | null>();

  /**
   * One clip at comp frame `f`, with its chain run up to step `cut` (all of it when undefined). `beyond` lets it
   * play on past its end (under a transition): its sources follow their end behaviour.
   */
  const clipImage = async (clipId: string, f: number, cut: number | undefined, below: Frame | null, rdepth = 0, cachedOnly = false, beyond = false): Promise<Frame | null> => {
    const c = f === frame ? comp : at(f);
    const clip = c.tracks.flatMap((tr) => tr.clips).find((k) => k.id === clipId);
    if (!clip || f < clip.start || (!beyond && f >= clip.start + clip.length)) return null;
    const local = f - clip.start;
    if (clip.graph) {
      // A graph clip: evaluate its graph (sources fetched like a clip's; stacks cached and with history).
      const env: GraphEnv = {
        W, H, raster, seed: clipSeed(c, clip), notes, scope: `${depth}:${clipId}`, memo: graphMemo, cache: provider.cache, temporalSig: sig,
        local: (g) => g - clip.start,
        graphAt: (g) => {
          const k = (g === frame ? comp : at(g)).tracks.flatMap((tr) => tr.clips).find((x) => x.id === clipId);
          return k?.graph && g >= k.start && g < k.start + k.length ? k.graph : null;
        },
        source: async (src, g) => {
          if ('composite' in src) return null;
          const r = await fetchSource(src, g === frame ? comp : at(g), g - clip.start, g, below, clip);
          return !r || !r.frame ? null : { frame: r.frame, key: r.key };
        },
        // Linked nodes read the clip itself: its sources (a media clip uses its first), base mix and chain.
        linked: async (g) => {
          const cc = g === frame ? comp : at(g), k = cc.tracks.flatMap((tr) => tr.clips).find((x) => x.id === clipId);
          if (!k || g < k.start || g >= k.start + k.length) return null;
          const sources: { frame: Frame; key: string | null }[] = [];
          for (const s of k.kind === 'media' ? k.sources.slice(0, 1) : k.sources) {
            const r = await fetchSource(s, cc, g - k.start, g, below, k);
            if (r === null || (r && !r.frame)) return null;
            if (r) sources.push({ frame: r.frame!, key: r.key });
          }
          return { sources, base: baseOf(k), chain: k.chain };
        },
      };
      return runGraph(env, f);
    }
    const frames: Frame[] = [];
    // The stage-cache key of this clip's input: its sources' identity. Only media and video sources can be keyed.
    const ids: unknown[] = [provider.cacheTag ?? '', clip.kind, W, H];
    let cacheable = !!provider.cache, missing = false;
    for (const s of clip.sources) {
      const r = await fetchSource(s, c, local, f, below, clip);
      if (r === null) return null;
      if (r === undefined) continue;
      if (r.frame) frames.push(r.frame);
      else missing = true;
      if (r.key) ids.push(r.key);
      else cacheable = false;
    }
    // Pixels missing (a history frame the host didn't send): only what's already cached can answer.
    if (missing) cachedOnly = true;
    // A resample trigger feeds the clip's own output at its last hit back in as a source (a few hits deep).
    if (clip.resampleFrom !== undefined && rdepth < RESAMPLE_DEPTH && cut === undefined) {
      const key = `${depth}:${clipId}:resample:${clip.resampleFrom}`;
      if (!memo.has(key)) memo.set(key, clipImage(clipId, clip.resampleFrom, undefined, below, rdepth + 1));
      const r = await memo.get(key)!;
      if (r) frames.push(r);
      ids.push('resample', clip.resampleFrom, sig);
    }
    // A pre-render stops at the first temporal effect: what it makes is that step's input, shared for the worker
    // that renders the frame in full.
    if (opts.prerender && cut === undefined && f === frame) {
      const ti = clip.chain.findIndex((fx) => fx.on && EFFECTS[fx.type]?.temporal);
      if (ti >= 0) cut = ti;
    }
    // Each clip renders as a still at exactly the comp's size; its seed modes count from the clip start.
    // A media clip is its one source fitted to the frame, then its chain.
    const chain = cut === undefined ? clip.chain : clip.chain.slice(0, cut);
    const still: Still = {
      version: 1, seed: clipSeed(c, clip), longSide: Math.max(W, H), aspect: `${W}:${H}`, background: c.background,
      clip: { base: baseOf(clip), chain },
    };
    const history: ChainHistory = (i, n) => {
      const key = `${depth}:${clipId}:${f - n}:${i}`;
      if (!memo.has(key)) memo.set(key, clipImage(clipId, f - n, i, below));
      return memo.get(key)!;
    };
    // A step's own earlier output, only from the cache (a carrying effect continues from it; nothing is rendered).
    const previous: ChainPrevious = (i, n) => {
      const key = `${depth}:${clipId}:${f - n}:prev:${i}`;
      if (!memo.has(key)) memo.set(key, clipImage(clipId, f - n, i + 1, below, 0, true));
      return memo.get(key)!;
    };
    const cache = cacheable
      ? { cache: provider.cache!, key: stageKey('clip', ...ids), temporalSig: sig, share: provider.share?.bind(provider), fetch: provider.fetchStage?.bind(provider) }
      : undefined;
    const sourceFrames = clip.kind === 'media' ? frames.slice(0, 1) : frames;
    // The key of this clip's finished picture, for the track insert's own stage cache (null when it can't be keyed).
    if (cut === undefined && !cachedOnly) clipKeys.set(`${depth}:${clipId}:${f}`, cache ? stillKey(still, sourceFrames, Math.max(W, H), local, cache).key : null);
    // A history frame (the chain up to a temporal step, at an earlier frame): cached here, or made by another
    // worker (waiting beats re-rendering it), else rendered.
    if (cut !== undefined && f !== frame && cache && !cachedOnly) {
      const hit = cachedStill(still, sourceFrames, Math.max(W, H), local, cache);
      if (hit) return hit;
      if (provider.fetchStage) {
        const { key, kind } = stillKey(still, sourceFrames, Math.max(W, H), local, cache);
        const got = await provider.fetchStage(key);
      if (trace.times) trace.times[got ? '_fetchHit' : '_fetchMiss'] = (trace.times[got ? '_fetchHit' : '_fetchMiss'] ?? 0) + 1;
        if (got) {
          cache.cache.set(key, kind === 'mix' ? { sources: [], img: got } : { img: got }, got.data.length);
          return got;
        }
      }
    }
    if (cachedOnly) {
      if (!cache) return null;
      const hit = cachedStill(still, sourceFrames, Math.max(W, H), local, cache);
      if (hit || !provider.fetchStage) return hit;
      // Not here: another worker may have it. Waiting beats re-rendering the frame's whole chain up to here.
      const { key, kind } = stillKey(still, sourceFrames, Math.max(W, H), local, cache);
      const got = await provider.fetchStage(key);
      if (trace.times) trace.times[got ? '_fetchHit' : '_fetchMiss'] = (trace.times[got ? '_fetchHit' : '_fetchMiss'] ?? 0) + 1;
      if (got) cache.cache.set(key, kind === 'mix' ? { sources: [], img: got } : { img: got }, got.data.length);
      return got;
    }
    const r = await renderStill(still, sourceFrames, raster, Math.max(W, H), local, history, cache, previous);
    if (f === frame && cut === undefined) Object.assign(notes, r.notes);
    // A pre-render's result is a temporal step's input: share it (its own cache has it already).
    if (opts.prerender && f === frame && cut !== undefined && cache && provider.share) {
      const { key, kind } = stillKey(still, sourceFrames, Math.max(W, H), local, cache);
      provider.share(key, r.frame, kind);
    }
    return r.frame;
  };

  /**
   * A track's picture at comp frame `f`: its live clip's image through the track's insert chain (cut at step
   * `cut` for a temporal step's history). Null when no clip is live there.
   */
  const trackImage = async (trackId: string, f: number, cut: number | undefined, below: Frame | null): Promise<Frame | null> => {
    const c = f === frame ? comp : at(f), track = c.tracks.find((x) => x.id === trackId);
    if (track?.frozen) {
      // Frozen: the proxy video's frame is the whole picture (clips, transitions and insert baked in).
      if (f < track.frozen.from || f >= track.frozen.to) return null;
      const r = await fetchSource({ media: track.frozen.media }, c, f - track.frozen.from, f, null);
      if (!r?.frame) return null;
      // Rendered at the comp's size, so it lands as-is; anything else is covered onto the frame.
      return r.frame.width === W && r.frame.height === H ? r.frame : fitSources([r.frame], W, H, raster)[0].frame;
    }
    if (!track) return null;
    let img: Frame | null = null;
    /** The stage key of the insert's input: a plain clip's picture has one; a return's sum and a transition don't. */
    let inKey: string | null = null;
    if (track.return) {
      // A return: the tracks that send to it, each at its send level, summed bottom-up. Tracks under it are the
      // pictures the composite already rendered at this frame; tracks above it render here first (the composite
      // reuses them), except one that mixes from below (its picture would hold this return's) or another return
      // (two returns sending to each other would never finish): those it can't hear.
      const order = liveTracks(c), at = order.findIndex((x) => x.id === trackId);
      for (let i = order.length - 1; i >= 0; i--) {
        const tr = order[i], level = i === at ? 0 : sendLevel(tr, trackId);
        if (!level) continue;
        if (i < at && (tr.return || (!tr.frozen && tr.clips.some((k) => sourcesOf(k).some((s) => 'below' in s))))) continue;
        const pic = await trackPic(tr.id, f, i < at ? null : below);
        if (pic) img = composite(img, pic, { blend: 'normal', opacity: level } as Track, W, H, raster);
      }
      if (!img) return null;
    } else {
      const clip = f >= 0 ? clipAt(track, f) : undefined;
      if (!clip) return null;
      img = await clipPicture(track, clip, f, below);
      const into = transitionInto(track, clip);
      if (!into || f - clip.start >= into.t.length) inKey = clipKeys.get(`${depth}:${clip.id}:${f}`) ?? null;
    }
    const full = trackChain(track), chain = cut === undefined ? full : full.slice(0, cut);
    if (!img || !chain.some((fx) => fx.on)) return img;
    // The insert sees the clip's picture as its one source; its seed modes and LFOs run on comp time.
    const history: ChainHistory = (i, n) => {
      const key = `${depth}:track:${trackId}:${f - n}:${i}`;
      if (!memo.has(key)) memo.set(key, trackImage(trackId, f - n, i, below));
      return memo.get(key)!;
    };
    // The insert's stages cache like a clip's: keyed on the clip picture they start from, so editing another
    // track (or a step later in this insert) doesn't re-run the insert from the top.
    const cache = inKey && provider.cache
      ? { cache: provider.cache, key: stageKey('insert', provider.cacheTag ?? '', trackId, inKey), temporalSig: sig, share: provider.share?.bind(provider), fetch: provider.fetchStage?.bind(provider) }
      : undefined;
    return runChain(img, chain, c.seed, f, fitSources([img], W, H, raster), raster, f === frame && cut === undefined ? notes : {}, history, cache);
  };

  /** A track's picture at a frame with its whole insert, once per frame (the composite and any return reading it share it). */
  const trackPic = (trackId: string, f: number, below: Frame | null) => {
    const key = `${depth}:tpic:${trackId}:${f}`;
    if (!memo.has(key)) memo.set(key, trackImage(trackId, f, undefined, below));
    return memo.get(key)!;
  };

  /** The live clip's picture on a track at frame `f`: the clip, or the transition into it with the clip before played on. */
  const clipPicture = async (track: Track, clip: Clip, f: number, below: Frame | null): Promise<Frame | null> => {
    const c = f === frame ? comp : at(f), trackId = track.id;
    const into = transitionInto(track, clip), i = f - clip.start;
    let img: Frame | null;
    if (into && i < into.t.length) {
      // A transition: the incoming clip and the outgoing one played on, mixed by the transition's rule. One with
      // memory reads its own previous frame (the track's picture a frame back, before the insert): from the
      // stage cache when a host plays in order (or another worker has it), else rendered back to the cut.
      const b = await clipImage(clip.id, f, undefined, below);
      const a = await clipImage(into.from.id, f, undefined, below, 0, false, true);
      let prev: Frame | null = null, bPrev: Frame | null = null;
      const tkey = (g: number) => stageKey('transition', provider.cacheTag ?? '', sig, trackId, g, W, H);
      if (transitionMemory(into.t.type)) {
        prev = provider.cache?.get<{ img: Frame }>(tkey(f - 1))?.img ?? null;
        if (!prev && provider.fetchStage) prev = await provider.fetchStage(tkey(f - 1));
        if (!prev) {
          const key = `${depth}:track:${trackId}:${f - 1}:0`;
          if (!memo.has(key)) memo.set(key, trackImage(trackId, f - 1, 0, below));
          prev = await memo.get(key)!;
        }
        bPrev = i === 0 ? prev : await clipImage(clip.id, f - 1, undefined, below);
      }
      img = renderTransition(into.t, a, b, prev, bPrev, i, hashStr(`${c.seed}:${trackId}:${into.from.id}:${f}`), raster.gpu);
      if (img && provider.cache && transitionMemory(into.t.type)) {
        provider.cache.set(tkey(f), { img }, img.data.length);
        provider.share?.(tkey(f), img, 'step');
      }
    } else img = await clipImage(clip.id, f, undefined, below);
    return img;
  };

  // The running composite, bottom-up. Null while nothing has been drawn (transparent).
  let acc: Frame | null = null;
  for (const track of liveTracks(comp).reverse()) {
    if (depth > 8) continue;
    const img = await trackPic(track.id, frame, acc);
    // One track's own picture (a freeze render): nothing above it, no final chain.
    if (opts.onlyTrack === track.id) return { frame: img ?? makeFrame(W, H), notes };
    const tc = trace.times ? now() : 0;
    if (img) acc = composite(acc, img, track, W, H, raster);
    if (trace.times) trace.times['_blend'] = (trace.times['_blend'] ?? 0) + now() - tc;
  }

  let out = acc ?? makeFrame(W, H);
  if (comp.finalGraph && opts.finalCut === undefined) {
    // The final graph: its composite sources read this frame's composite, or (history) another frame's.
    const composite = out;
    const env: GraphEnv = {
      W, H, raster, seed: comp.seed, notes, scope: `${depth}:final`, memo: graphMemo, cache: provider.cache, temporalSig: sig,
      local: (g) => g,
      graphAt: (g) => (g < 0 ? null : (g === frame ? comp : at(g)).finalGraph ?? null),
      source: async (src, g) => {
        if (!('composite' in src)) return null;
        if (g === frame) return { frame: composite, key: null };
        return { frame: (await renderComp(t, compId, g, raster, provider, longSide, depth, { finalCut: 0, memo })).frame, key: null };
      },
      // The linked stack runs the final chain on the composite (its one source, as before).
      linked: async (g) => {
        if (g < 0) return null;
        const c = g === frame ? comp : at(g);
        const frameAt = g === frame ? composite : (await renderComp(t, compId, g, raster, provider, longSide, depth, { finalCut: 0, memo })).frame;
        return { sources: [{ frame: frameAt, key: null }], base: MEDIA_BASE, chain: c.finalChain };
      },
    };
    return { frame: (await runGraph(env, frame)) ?? composite, notes };
  }
  const finalChain = opts.finalCut === undefined ? comp.finalChain : comp.finalChain.slice(0, opts.finalCut);
  if (finalChain.some((f) => f.on)) {
    // The final chain sees the composite as its only source.
    const sources = fitSources([out], W, H, raster);
    const history: ChainHistory = (i, n) => {
      const key = `${depth}:final:${frame - n}:${i}`;
      if (frame - n < 0) return Promise.resolve(null);
      if (!memo.has(key)) memo.set(key, renderComp(t, compId, frame - n, raster, provider, longSide, depth, { finalCut: i, memo }).then((r) => r.frame));
      return memo.get(key)!;
    };
    out = await runChain(out, finalChain, comp.seed, frame, sources, raster, notes, history);
  }
  return { frame: out, notes };
}

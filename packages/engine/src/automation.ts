// Automation: FL Studio-style automation clips on automation tracks. A curve clip plays a pattern of points
// (patterns can be shared, so linked copies change together); an audio clip follows a feature of an audio track
// through an envelope follower. Resolved per frame into plain param values before a comp renders.
import { BASE_PARAMS } from './basemix';
import type { SeedMode } from './model';
import type { NumberParam, ParamDef } from './params';
import { clipChains, compBases, compEffects, graphChains } from './graph';
import { generatorHash, GENERATORS } from './generators';
import { lfoValue, type Lfo, type LfoTime } from './lfo';
import { resolveParams } from './params';
import { EFFECTS } from './registry';
import type { Clip, Comp, GeneratorSpec, Marker, MediaItem, Tempo } from './timeline';
import { applyTriggers } from './triggers';

// Present in every engine host (workers, Electron, Chromium, Node); the engine lib has no DOM types.
declare function structuredClone<T>(v: T): T;

export type CurveShape = 'linear' | 'hold' | 'curve';

export interface CurvePoint {
  /** Frames from the pattern start. */
  t: number;
  /** 0–1 across the target's range. */
  v: number;
  /** How the segment from this point to the next moves. */
  shape: CurveShape;
  /** For 'curve': −1 (fast then slow) to 1 (slow then fast). */
  tension: number;
}

/** A shared curve. Clips reference patterns by id, so linked copies stay in step. */
export interface Pattern {
  id: string;
  /** Pattern length in frames (for looping). */
  length: number;
  points: CurvePoint[];
}

/** What an automation clip drives: an effect param, a base-mix param, a track's opacity or a send of it, a generator's setting, or a macro. */
export type AutoTarget =
  | { effect: string; param: string }
  | { base: string; param: string }
  | { track: string; prop: 'opacity' }
  /** A track's send to a return track (`to`), 0–1. */
  | { track: string; prop: 'send'; to: string }
  | { media: string; param: string }
  /** A comp macro (by id): one knob that turns several settings. */
  | { macro: string };

/** One setting a macro turns: as the macro goes 0 → 1, the setting goes `lo` → `hi` (0–1 of its own range). */
export interface MacroMap {
  target: AutoTarget;
  lo: number;
  hi: number;
}

/**
 * A macro (Ableton's rack macros): a knob of the comp, 0–1, that turns every setting mapped to it at once, each
 * over a range of its own. A macro is a target itself (curves, followers, MIDI), so one knob can be played. A
 * setting with a curve clip of its own follows the curve, not the macro; followers add on top of either.
 */
export interface Macro {
  id: string;
  name: string;
  value: number;
  maps: MacroMap[];
}

/** The macro (and the mapping) a target is turned by, if any. */
export function macroOf(comp: Comp, t: AutoTarget): { macro: Macro; map: MacroMap } | null {
  const k = targetKey(t);
  for (const macro of comp.macros ?? []) for (const map of macro.maps) if (targetKey(map.target) === k) return { macro, map };
  return null;
}

/** A track target's own value: its opacity, or its send level to the return. */
export function trackProp(comp: Comp, t: Extract<AutoTarget, { track: string }>): number | undefined {
  const tr = comp.tracks.find((x) => x.id === t.track);
  if (!tr) return undefined;
  return t.prop === 'send' ? Math.max(0, Math.min(1, tr.sends?.[t.to] ?? 0)) : tr.opacity;
}

export const AUDIO_FEATURES = ['level', 'onsets', 'flux', 'sub', 'bass', 'low mid', 'mid', 'upper mid', 'presence', 'brilliance', 'air'] as const;
export type AudioFeature = (typeof AUDIO_FEATURES)[number];

export interface AudioDrive {
  /** The audio track to follow. */
  track: string;
  feature: AudioFeature;
  /** How far the feature moves the value, as a fraction of the target's range (negative pulls down). */
  amount: number;
  /** Envelope follower attack and release, in milliseconds. */
  attack: number;
  release: number;
  invert: boolean;
}

export interface AutoClip {
  id: string;
  start: number;
  length: number;
  target: AutoTarget;
  /** 'curve' sets the value from a pattern; 'audio' adds a modulation that follows an audio track. */
  kind: 'curve' | 'audio';
  /** Curve clips: the pattern, where in it the clip starts (frames), and whether it repeats. */
  pattern?: string;
  offset?: number;
  loop?: boolean;
  audio?: AudioDrive;
}

export interface AutoTrack {
  id: string;
  name: string;
  mute: boolean;
  clips: AutoClip[];
}

// ---------- curves ----------

function ease(u: number, tension: number) {
  if (tension === 0) return u;
  const k = 1 + Math.abs(tension) * 4;
  return tension > 0 ? Math.pow(u, k) : 1 - Math.pow(1 - u, k);
}

/** A pattern's value (0–1) at frame `x`. Before the first point it holds the first value; after the last, the last. */
export function patternValue(p: Pattern, x: number): number {
  const pts = p.points;
  if (!pts.length) return 0;
  if (x <= pts[0].t) return pts[0].v;
  for (let i = 0; i < pts.length - 1; i++) {
    const a = pts[i], b = pts[i + 1];
    if (x < b.t) {
      if (a.shape === 'hold' || b.t === a.t) return a.v;
      const u = (x - a.t) / (b.t - a.t);
      return a.v + (b.v - a.v) * (a.shape === 'curve' ? ease(u, a.tension) : u);
    }
  }
  return pts[pts.length - 1].v;
}

/** Where in its pattern a curve clip is at comp frame `frame`. */
export function clipPatternFrame(c: AutoClip, p: Pattern, frame: number) {
  const x = frame - c.start + (c.offset ?? 0);
  return c.loop && p.length > 0 ? ((x % p.length) + p.length) % p.length : x;
}

// ---------- audio features ----------

/** What a host supplies for audio-driven automation: a feature of an audio track (0–1) at a comp time. */
export interface FeatureSampler {
  /** The feature's raw value (0–1) at `seconds` of comp time, sampled at 100 per second. */
  sample(track: string, feature: AudioFeature, seconds: number): number;
  /** How many onsets the track has had up to `seconds` of comp time. */
  onsetCount(track: string, seconds: number): number;
  /** Every onset on the track, in comp seconds, ascending (for triggers). */
  onsets?(track: string): number[];
}

/** An envelope follower over the feature, run deterministically from 2 s before `seconds`. */
export function followFeature(s: FeatureSampler, d: AudioDrive, seconds: number): number {
  const dt = 0.01, a = 1 - Math.exp(-dt / Math.max(0.001, d.attack / 1000)), r = 1 - Math.exp(-dt / Math.max(0.001, d.release / 1000));
  let env = 0;
  for (let t = Math.max(0, seconds - 2); t <= seconds + 1e-9; t += dt) {
    const x = s.sample(d.track, d.feature, t);
    env += (x - env) * (x > env ? a : r);
  }
  return d.invert ? 1 - env : env;
}

// ---------- resolving ----------

/**
 * The param definition an automation target drives (null if it's gone). A generator target needs the media
 * list (generators are media items, not part of a comp).
 */
export function targetDef(comp: Comp, t: AutoTarget, media?: readonly Pick<MediaItem, 'id' | 'generator'>[]): ParamDef | null {
  if ('macro' in t) {
    const m = comp.macros?.find((x) => x.id === t.macro);
    return m ? { kind: 'number', label: m.name, min: 0, max: 1, step: 0.01, default: 0, animatable: true } : null;
  }
  if ('track' in t) {
    if (t.prop === 'send') {
      const ret = comp.tracks.find((x) => x.id === t.to);
      return ret?.return ? { kind: 'number', label: `Send to ${ret.name}`, min: 0, max: 1, step: 0.01, default: 0, animatable: true } : null;
    }
    return { kind: 'number', label: 'Opacity', min: 0, max: 1, step: 0.01, default: 1, animatable: true };
  }
  if ('base' in t) return (BASE_PARAMS as Record<string, ParamDef>)[t.param] ?? null;
  if ('media' in t) {
    const g = media?.find((m) => m.id === t.media)?.generator;
    return g ? (GENERATORS[g.type]?.params[t.param] ?? null) : null;
  }
  const fx = compEffects(comp).find((f) => f.id === t.effect);
  return fx ? (EFFECTS[fx.type]?.params[t.param] ?? null) : null;
}

/** Map 0–1 onto a param: numbers across their range (stepped), enums by index, bools at the halfway mark. */
export function denormalize(def: ParamDef, v: number): unknown {
  const u = Math.max(0, Math.min(1, v));
  if (def.kind === 'number') {
    const d = def as NumberParam, raw = d.min + u * (d.max - d.min);
    return Math.max(d.min, Math.min(d.max, Math.round(raw / d.step) * d.step));
  }
  if (def.kind === 'enum') return def.options[Math.min(def.options.length - 1, Math.floor(u * def.options.length))];
  if (def.kind === 'bool') return u >= 0.5;
  return undefined;
}

/** Normalise a param's current value into 0–1 (inverse of denormalize, for numbers, enums and bools). */
export function normalize(def: ParamDef, value: unknown): number {
  if (def.kind === 'number') return (Number(value) - def.min) / (def.max - def.min || 1);
  if (def.kind === 'enum') return (def.options.indexOf(value as never) + 0.5) / def.options.length;
  if (def.kind === 'bool') return value ? 1 : 0;
  return 0;
}

const targetKey = (t: AutoTarget) =>
  'macro' in t ? `macro:${t.macro}` : 'track' in t ? (t.prop === 'send' ? `send:${t.track}:${t.to}` : `track:${t.track}`) : 'base' in t ? `base:${t.base}:${t.param}` : 'media' in t ? `gen:${t.media}:${t.param}` : `fx:${t.effect}:${t.param}`;

/** A target's own value, before automation: what its slider is set to. */
export function targetValue(comp: Comp, t: AutoTarget, media?: readonly Pick<MediaItem, 'id' | 'generator'>[]): unknown {
  if ('macro' in t) return comp.macros?.find((x) => x.id === t.macro)?.value;
  if ('track' in t) return trackProp(comp, t);
  if ('base' in t) return (compBases(comp).find((b) => b.id === t.base)?.base as Record<string, unknown> | undefined)?.[t.param];
  if ('media' in t) {
    const g = media?.find((m) => m.id === t.media)?.generator, def = g && GENERATORS[g.type];
    return def ? (resolveParams(def.params, g.params) as Record<string, unknown>)[t.param] : undefined;
  }
  return compEffects(comp).find((f) => f.id === t.effect)?.params[t.param];
}

/**
 * An LFO animator as a modulation source: what it drives, the comp frames it runs over (its clip's; the whole
 * comp for inserts, the final chain and generators), which is also the time base its cycles count from, and the
 * key prefix that makes its random shapes its own (the comp seed and the param complete it).
 */
export interface Animator {
  target: AutoTarget;
  lfo: Lfo;
  start: number;
  length: number;
  key: string;
}

/** Every LFO animator in a comp, and the generators' (shown by its clips) when `media` is given. */
export function compAnimators(comp: Comp, media?: readonly Pick<MediaItem, 'id' | 'generator'>[]): Animator[] {
  const out: Animator[] = [];
  const add = (mk: (param: string) => AutoTarget, anim: Record<string, Lfo> | undefined, start: number, length: number, key: string) => {
    for (const [p, lfo] of Object.entries(anim ?? {})) out.push({ target: mk(p), lfo, start, length, key });
  };
  for (const tr of comp.tracks)
    for (const c of tr.clips) {
      add((param) => ({ base: c.id, param }), c.baseAnim, c.start, c.length, `base:${c.id}`);
      for (const n of c.graph?.nodes ?? []) if (n.kind === 'mix') add((param) => ({ base: n.id, param }), n.baseAnim, c.start, c.length, `base:${n.id}`);
      for (const fx of clipChains(c).flat()) add((param) => ({ effect: fx.id, param }), fx.anim, c.start, c.length, fx.seedKey ?? fx.id);
    }
  // Track inserts and the final chain run on comp time.
  for (const fx of [...comp.tracks.flatMap((t) => t.chain ?? []), ...comp.finalChain, ...(comp.finalGraph ? graphChains(comp.finalGraph).flat() : [])])
    add((param) => ({ effect: fx.id, param }), fx.anim, 0, comp.frames, fx.seedKey ?? fx.id);
  if (media) {
    const shown = new Set(comp.tracks.flatMap((t) => t.clips.flatMap((c) => c.sources.flatMap((s) => ('media' in s ? [s.media] : [])))));
    for (const m of media) if (shown.has(m.id)) add((param) => ({ media: m.id, param }), m.generator?.anim, 0, comp.frames, `gen:${m.id}`);
  }
  return out;
}

/** An animator's value (0–1 of the target's range) at a comp frame, or null outside its clip or its window. */
export function animatorValue(a: Animator, comp: Comp, frame: number, tempo: Tempo): number | null {
  if (frame < a.start || frame >= a.start + a.length) return null;
  const time: LfoTime = { local: frame - a.start, length: a.length, fps: comp.fps, frame, tempo };
  return lfoValue(a.lfo, time, `${comp.seed}:${a.key}:${'param' in a.target ? a.target.param : ''}`);
}

/**
 * A generator media item as it is at a comp frame: its automation clips in this comp (curves set, audio adds)
 * and its own LFO animators (comp time; "clip" sync runs over the comp) resolved into its settings, with the
 * hash to match, so the host draws and caches that frame's picture. The same item back when nothing drives it.
 */
export function generatorAt(comp: Comp, frame: number, patterns: Record<string, Pattern>, tempo: Tempo, m: MediaItem, sampler?: FeatureSampler): MediaItem {
  const g = m.generator, def = g && GENERATORS[g.type];
  if (!g || !def) return m;
  const seconds = frame / comp.fps;
  const sets = new Map<string, number>(), adds = new Map<string, number>();
  for (const tr of comp.automation ?? []) {
    if (tr.mute) continue;
    for (const c of tr.clips) {
      if (!('media' in c.target) || c.target.media !== m.id || frame < c.start || frame >= c.start + c.length) continue;
      const p = c.target.param;
      if (c.kind === 'curve') {
        const pat = c.pattern ? patterns[c.pattern] : undefined;
        if (pat) sets.set(p, patternValue(pat, clipPatternFrame(c, pat, frame)));
      } else if (c.audio && sampler) adds.set(p, (adds.get(p) ?? 0) + followFeature(sampler, c.audio, seconds) * c.audio.amount);
    }
  }
  const time: LfoTime = { local: frame, length: comp.frames, fps: comp.fps, frame, tempo };
  for (const [p, l] of Object.entries(g.anim ?? {})) {
    if (sets.has(p)) continue;
    const v = lfoValue(l, time, `${comp.seed}:gen:${m.id}:${p}`);
    if (v !== null) sets.set(p, v);
  }
  // Macros turn the settings mapped to them (the comp given is the one applyAutomation made, so its macros are at this frame's values).
  for (const macro of comp.macros ?? [])
    for (const map of macro.maps) {
      if (!('media' in map.target) || map.target.media !== m.id || sets.has(map.target.param)) continue;
      sets.set(map.target.param, map.lo + (map.hi - map.lo) * Math.max(0, Math.min(1, macro.value)));
    }
  if (!sets.size && !adds.size) return m;
  const params = { ...g.params }, current = resolveParams(def.params, g.params) as Record<string, unknown>;
  for (const p of new Set([...sets.keys(), ...adds.keys()])) {
    const d = def.params[p];
    if (!d || !(d.kind === 'number' || d.kind === 'enum' || d.kind === 'bool')) continue;
    const base = sets.has(p) ? sets.get(p)! : normalize(d, current[p]);
    params[p] = denormalize(d, base + (adds.get(p) ?? 0));
  }
  const spec: GeneratorSpec = { ...g, params };
  return { ...m, generator: spec, hash: generatorHash(spec, m.width, m.height) };
}

/** Write a resolved value to a target in a comp (generator targets live on media items, not here). */
function writeTarget(out: Comp, target: AutoTarget, value: unknown) {
  if ('macro' in target) {
    const m = out.macros?.find((x) => x.id === target.macro);
    if (m) m.value = value as number;
  } else if ('track' in target) {
    const t = out.tracks.find((x) => x.id === target.track);
    if (t && target.prop === 'send') (t.sends ??= {})[target.to] = value as number;
    else if (t) t.opacity = value as number;
  } else if ('base' in target) {
    for (const b of compBases(out)) if (b.id === target.base) (b.base as Record<string, unknown>)[target.param] = value;
  } else if ('effect' in target) {
    for (const fx of compEffects(out)) if (fx.id === target.effect) fx.params[target.param] = value;
  }
}

/** Seed index for the musical seed modes, from comp time. */
function musicalSeed(mode: SeedMode, seconds: number, tempo: Tempo, s: FeatureSampler | undefined, comp: Comp): number | null {
  if (mode.kind === 'everyBeat' || mode.kind === 'everyBar') {
    const beat = Math.floor((seconds - tempo.offset) / (60 / tempo.bpm) + 1e-6);
    return Math.max(0, mode.kind === 'everyBar' ? Math.floor(beat / tempo.beatsPerBar) : beat) + 1;
  }
  if (mode.kind === 'onset') {
    const track = mode.track ?? comp.audio.find((a) => a.clips.length)?.id;
    return track && s ? s.onsetCount(track, seconds) + 1 : 0;
  }
  return null;
}

/** What the 'everyLoop' seed mode needs to know a clip's source lengths: the project's media and comps. */
export interface SourceLib {
  media?: readonly MediaItem[];
  comps?: readonly Comp[];
}

/**
 * Which pass of its source a clip is on at a comp frame (0 on the first): the repetitions of its first video or
 * nested comp through the clip's end behaviour (loop: the source's length from the in-point; ping-pong: there and
 * back). A clip that holds, or shows only stills, is always on pass 0.
 */
export function sourcePass(comp: Comp, clip: Clip, frame: number, lib: SourceLib): number {
  const end = clip.end ?? 'hold';
  if (end === 'hold') return 0;
  let n = 0;
  for (const s of clip.sources) {
    if ('media' in s) {
      const m = lib.media?.find((x) => x.id === s.media);
      if (!m?.video) continue;
      const total = Math.max(1, Math.floor(m.video.duration * comp.fps));
      n = total - Math.min(total - 1, Math.max(0, Math.round((s.in ?? 0) * comp.fps)));
    } else if ('comp' in s) {
      const c = lib.comps?.find((x) => x.id === s.comp);
      if (!c) continue;
      n = c.frames - Math.min(Math.max(0, c.frames - 1), Math.max(0, s.in ?? 0));
    } else continue;
    break;
  }
  if (n <= 0) return 0;
  const period = end === 'loop' ? n : Math.max(1, 2 * n - 2);
  const f = Math.round((frame - clip.start) * (clip.speed ?? 1));
  return Math.max(0, Math.floor(f / period));
}

/**
 * The comp as it is at `frame`: every live automation clip applied to its target (curve clips set the value,
 * the last one on the lowest track winning; audio clips then add their modulation; everything clamps to range),
 * and musical and per-loop seed modes turned into concrete seed indices (per-loop needs `lib` for the source
 * lengths). Returns the same comp if nothing applies.
 */
export function applyAutomation(
  comp: Comp, frame: number, patterns: Record<string, Pattern>, tempo: Tempo, sampler?: FeatureSampler, markers: Marker[] = [], lib: SourceLib = {},
): Comp {
  const seconds = frame / comp.fps;
  const sets = new Map<string, { target: AutoTarget; v: number }>();
  const adds = new Map<string, { target: AutoTarget; d: number }>();
  for (const tr of comp.automation ?? []) {
    if (tr.mute) continue;
    for (const c of tr.clips) {
      if (frame < c.start || frame >= c.start + c.length) continue;
      const key = targetKey(c.target);
      if (c.kind === 'curve') {
        const p = c.pattern ? patterns[c.pattern] : undefined;
        if (p) sets.set(key, { target: c.target, v: patternValue(p, clipPatternFrame(c, p, frame)) });
      } else if (c.audio && sampler) {
        const prev = adds.get(key)?.d ?? 0;
        adds.set(key, { target: c.target, d: prev + followFeature(sampler, c.audio, seconds) * c.audio.amount });
      }
    }
  }
  // LFO animators set a value where no curve clip does (curves win over LFOs; audio adds on top of both).
  for (const a of compAnimators(comp)) {
    const k = targetKey(a.target);
    if (sets.has(k)) continue;
    const v = animatorValue(a, comp, frame, tempo);
    if (v !== null) sets.set(k, { target: a.target, v });
  }

  const musical = (fxs: { seedMode: SeedMode }[]) => fxs.some((f) => ['everyBeat', 'everyBar', 'onset', 'everyLoop'].includes(f.seedMode.kind));
  const anySeed = musical(compEffects(comp));
  const anyTrigger = comp.triggers?.some((t) => t.on) ?? false;
  const anyMacro = comp.macros?.some((m) => m.maps.length) ?? false;
  if (!sets.size && !adds.size && !anySeed && !anyTrigger && !anyMacro) return comp;

  const out: Comp = structuredClone(comp);
  const keys = new Set([...sets.keys(), ...adds.keys()]);
  for (const key of keys) {
    const target = (sets.get(key) ?? adds.get(key))!.target;
    const def = targetDef(out, target);
    if (!def || !(def.kind === 'number' || def.kind === 'enum' || def.kind === 'bool')) continue;
    const cur = targetValue(out, target);
    const base = sets.has(key) ? sets.get(key)!.v : normalize(def, cur);
    writeTarget(out, target, denormalize(def, base + (adds.get(key)?.d ?? 0)));
    // Generator targets are resolved where the generator is drawn (generatorAt), not here.
  }
  // Macros turn the settings mapped to them (at this frame's macro values, curves on the macros included). A
  // setting with a curve of its own keeps the curve; followers add on top of the macro's value.
  for (const macro of out.macros ?? []) {
    const v = Math.max(0, Math.min(1, macro.value));
    for (const map of macro.maps) {
      const key = targetKey(map.target);
      if (sets.has(key) || 'macro' in map.target || 'media' in map.target) continue;
      const def = targetDef(out, map.target);
      if (!def || !(def.kind === 'number' || def.kind === 'enum' || def.kind === 'bool')) continue;
      writeTarget(out, map.target, denormalize(def, map.lo + (map.hi - map.lo) * v + (adds.get(key)?.d ?? 0)));
    }
  }
  if (anySeed) {
    for (const fx of compEffects(out)) {
      const i = musicalSeed(fx.seedMode, seconds, tempo, sampler, out);
      if (i !== null) fx.seedMode = { kind: 'index', i };
    }
    // Per-loop seeds count the clip's passes; off a clip (an insert, the final chain) there is no loop: pass 0.
    for (const tr of out.tracks)
      for (const k of tr.clips)
        for (const fx of clipChains(k).flat())
          if (fx.seedMode.kind === 'everyLoop') fx.seedMode = { kind: 'index', i: sourcePass(out, k, frame, lib) };
    for (const fx of compEffects(out)) if (fx.seedMode.kind === 'everyLoop') fx.seedMode = { kind: 'index', i: 0 };
  }
  // Triggers act last, so a reseed trigger wins over a musical seed mode.
  if (anyTrigger) applyTriggers(out, frame, tempo, markers, sampler);
  return out;
}

/** The audio "track" a live input (mic or interface, performance mode) appears as. */
export const LIVE_TRACK = 'live';

/** Live input features right now (0–1), and how many onsets it has had. */
export interface LiveFeatures {
  level: number;
  flux: number;
  bands: number[];
  onset: number;
  onsets: number;
}

/** The analysis data a sampler reads (the media package's AudioAnalysis has this shape). */
export interface FeatureData {
  rate: number;
  rms: number[];
  bands: number[][];
  flux: number[];
  onsets: number[];
}

const BANDS: Record<string, number> = { sub: 0, bass: 1, 'low mid': 2, mid: 3, 'upper mid': 4, presence: 5, brilliance: 6, air: 7 };

/**
 * A FeatureSampler over a timeline's audio tracks: the feature of whichever audio clip plays on the track at a
 * comp time, read from that media's analysis (by hash). Silence where no clip plays.
 */
export function makeSampler(
  comps: Comp[], media: { id: string; hash: string }[], analysis: (hash: string) => FeatureData | undefined, live?: LiveFeatures,
): FeatureSampler {
  const inner = fileSampler(comps, media, analysis);
  if (!live) return inner;
  // The live input reads the same at every time: it's now.
  return {
    sample: (track, feature, seconds) =>
      track !== LIVE_TRACK ? inner.sample(track, feature, seconds)
      : feature === 'level' ? live.level : feature === 'flux' ? live.flux : feature === 'onsets' ? live.onset : (live.bands[BANDS[feature]] ?? 0),
    onsetCount: (track, seconds) => (track === LIVE_TRACK ? live.onsets : inner.onsetCount(track, seconds)),
    onsets: (track) => (track === LIVE_TRACK ? [] : (inner.onsets?.(track) ?? [])),
  };
}

function fileSampler(comps: Comp[], media: { id: string; hash: string }[], analysis: (hash: string) => FeatureData | undefined): FeatureSampler {
  const tracks = new Map(comps.flatMap((c) => c.audio.map((t) => [t.id, { t, fps: c.fps }] as const)));
  const hashOf = new Map(media.map((m) => [m.id, m.hash]));
  const at = (track: string, seconds: number) => {
    const e = tracks.get(track);
    if (!e) return null;
    const f = seconds * e.fps;
    const clip = e.t.clips.find((k) => f >= k.start && f < k.start + k.length);
    const data = clip && analysis(hashOf.get(clip.media) ?? '');
    return clip && data ? { clip, data, fps: e.fps, inner: clip.in + seconds - clip.start / e.fps } : null;
  };
  return {
    sample(track, feature, seconds) {
      const a = at(track, seconds);
      if (!a) return 0;
      const i = Math.round(a.inner * a.data.rate);
      if (feature === 'onsets') return a.data.onsets.some((o) => Math.abs(o - a.inner) < 0.5 / a.data.rate) ? 1 : 0;
      const arr = feature === 'level' ? a.data.rms : feature === 'flux' ? a.data.flux : a.data.bands[BANDS[feature]];
      return (arr?.[i] ?? 0) / 255;
    },
    onsets(track) {
      const e = tracks.get(track);
      if (!e) return [];
      const out: number[] = [];
      for (const k of e.t.clips) {
        const data = analysis(hashOf.get(k.media) ?? '');
        if (!data) continue;
        const from = k.in, to = k.in + k.length / e.fps;
        for (const o of data.onsets) if (o >= from && o < to) out.push(o - k.in + k.start / e.fps);
      }
      return out.sort((a, b) => a - b);
    },
    onsetCount(track, seconds) {
      const e = tracks.get(track);
      if (!e) return 0;
      let n = 0;
      for (const k of e.t.clips) {
        const data = analysis(hashOf.get(k.media) ?? '');
        if (!data) continue;
        const from = k.in, to = k.in + k.length / e.fps, upTo = k.in + seconds - k.start / e.fps;
        for (const o of data.onsets) if (o >= from && o < to && o <= upTo) n++;
      }
      return n;
    },
  };
}

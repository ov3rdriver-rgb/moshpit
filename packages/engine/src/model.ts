// Web Crypto exists in every engine host (workers, Electron, Chromium); the engine lib has no DOM types.
declare const crypto: { randomUUID(): string };
import { BASE_PARAMS, type BaseParams } from './basemix';
import { resolveParams } from './params';
import { defaultLfo, type Lfo } from './lfo';
import { EFFECTS } from './registry';

/** How an instance's randomness changes over time: hold one look, or re-roll every frame or every N frames. */
export type SeedMode =
  | { kind: 'fixed' }
  | { kind: 'everyFrame' }
  | { kind: 'everyN'; n: number }
  /** Musical modes: re-roll on every beat or bar of the tempo map, or on every onset of an audio track. */
  | { kind: 'everyBeat' }
  | { kind: 'everyBar' }
  | { kind: 'onset'; track?: string }
  /**
   * Re-roll on every pass of the clip's source: each loop or ping-pong of its video or nested comp (the clip's
   * end behaviour) gets a fresh look, the first pass looking as fixed does. A still never repeats (nest it as a
   * comp to loop it). Resolved to an index per frame, like the musical modes.
   */
  | { kind: 'everyLoop' }
  /** A concrete seed index: what the musical modes resolve to for one frame (see applyAutomation). */
  | { kind: 'index'; i: number };

/** The frame seed index that goes into an instance's RNG at a given comp frame. */
export function seedIndexFor(mode: SeedMode | undefined, frame: number): number {
  switch (mode?.kind) {
    case 'everyFrame': return frame;
    case 'everyN': return Math.floor(frame / Math.max(1, Math.round(mode.n)));
    case 'index': return mode.i;
    default: return 0;
  }
}

export interface EffectInstance {
  id: string;
  type: string;
  on: boolean;
  params: Record<string, unknown>;
  seedMode: SeedMode;
  /** LFO animators by param name (see lfo.ts). */
  anim?: Record<string, Lfo>;
  /** RNG key. Absent → id. Set to "<index>:<type>" for instances imported from the prototype. */
  seedKey?: string;
}

/** A still's single clip: base mix and chain. Timeline clips (timeline.ts) add time and sources. */
export interface StillClip {
  base: BaseParams;
  chain: EffectInstance[];
}

/** A single-clip still: what the prototype edits. Becomes a one-clip comp in the M1 project file. */
export interface Still {
  version: 1;
  seed: number;
  longSide: number;
  aspect: string;
  background: 'transparent' | 'white' | 'black' | string;
  clip: StillClip;
}

export interface PresetV1 {
  app: 'moshpit';
  v: 1;
  seed?: number;
  size?: number;
  aspect?: string;
  bg?: string;
  base?: Record<string, unknown>;
  stack: { type: string; on?: boolean; p?: Record<string, unknown> }[];
}

/** Globally unique, so ids stay distinct across loaded projects (they are also the default seed key). */
export const newInstanceId = () => `fx_${crypto.randomUUID().replace(/-/g, '').slice(0, 12)}`;

/** A new effect instance with default params, keyed by its own id. */
export function makeInstance(type: string, params: Record<string, unknown> = {}): EffectInstance {
  const def = EFFECTS[type];
  if (!def) throw new Error(`Unknown effect: ${type}`);
  return { id: newInstanceId(), type, on: true, params: resolveParams(def.params, params), seedMode: { kind: 'fixed' } };
}

function legacyChain(stack: { type: string; on?: boolean; p?: Record<string, unknown>; anim?: Record<string, Partial<Lfo>> }[]): EffectInstance[] {
  return stack
    .filter((f) => EFFECTS[f.type])
    .map((f, i) => ({
      id: newInstanceId(),
      type: f.type,
      on: f.on !== false,
      params: resolveParams(EFFECTS[f.type].params, f.p ?? {}),
      seedMode: { kind: 'fixed' },
      seedKey: `${i}:${f.type}`,
      ...(f.anim ? { anim: Object.fromEntries(Object.entries(f.anim).map(([k, l]) => [k, { ...defaultLfo(), ...l }])) } : {}),
    }));
}

export const defaultStill = (): Still => ({
  version: 1, seed: 4417, longSide: 1024, aspect: 'first image', background: 'transparent',
  clip: { base: resolveParams(BASE_PARAMS), chain: [] },
});

/** Import a prototype preset (`{app:'moshpit', v:1}`), matching the prototype's applyPreset. */
export function importPresetV1(o: unknown): Still {
  const p = o as PresetV1;
  if (!p || typeof p !== 'object' || !Array.isArray(p.stack)) throw new Error('That file is not a Moshpit preset.');
  const s = defaultStill();
  s.clip = { base: resolveParams(BASE_PARAMS, p.base ?? {}), chain: legacyChain(p.stack) };
  if (Number.isFinite(p.seed)) s.seed = p.seed!;
  if ([512, 768, 1024, 1600, 2048].includes(p.size!)) s.longSide = p.size!;
  if (typeof p.aspect === 'string') s.aspect = p.aspect;
  if (['transparent', 'white', 'black'].includes(p.bg!)) s.background = p.bg!;
  return s;
}

export function exportPresetV1(s: Still): PresetV1 {
  return {
    app: 'moshpit', v: 1, seed: s.seed, size: s.longSide, aspect: s.aspect, bg: s.background,
    base: { ...s.clip.base }, stack: s.clip.chain.map((f) => ({ type: f.type, on: f.on, p: { ...f.params } })),
  };
}

/** A recipe: background, base mix and a chain. A chain entry may also carry LFO animators (by param). */
type RecipeDef = { bg: string; base: Record<string, unknown>; stack: ([string, Record<string, unknown>] | [string, Record<string, unknown>, Record<string, Partial<Lfo>>])[] };
export const RECIPES: Record<string, RecipeDef> = {
  'Mosaic drip portrait': { bg: 'white', base: { mode: 'single', a: 0 }, stack: [
    ['cutout', {}], ['quad', { min: 3, max: 56, detail: 12 }], ['drag', { dir: 'down', length: 300, step: 16, chance: 0.7 }],
    ['drag', { dir: 'left', length: 140, step: 10, chance: 0.35 }],
    ['labels', { text: '@xxxx', count: 5, size: 24, color: 'red', rot: 0, tag: true, font: 'grotesk' }], ['noise', { grain: 0.08, scan: 0 }]] },
  'Body-part collage': { bg: 'transparent', base: { mode: 'collage', count: 30, snap: 12, zoom: 1.4, rot: 0.3 }, stack: [
    ['quad', { min: 6, max: 24, detail: 28, maskOnly: false, keepFine: true }], ['labels', { count: 16, size: 20, color: 'black', rot: 0.35, font: 'grotesk' }]] },
  'Landmark mesh': { bg: 'black', base: { mode: 'single', a: 0 }, stack: [
    ['crush', { mono: true }], ['tracker', { mode: 'mesh', points: 120, link: 160, color: 'green', width: 1.4 }], ['noise', { grain: 0.1, scan: 0.15 }]] },
  'Blob tracker': { bg: 'black', base: { mode: 'layer', op: 'difference', alpha: 0.8 }, stack: [
    ['crush', { mono: true, levels: 6 }], ['tracker', { mode: 'blobs', from: 'bright', thr: 150, count: 10, invert: true, color: 'white' }], ['rgb', { rx: 6, bx: -6, by: 0 }]] },
  'Colour blob tracker': { bg: 'black', base: { mode: 'single', a: 2 }, stack: [
    ['tracker', { mode: 'blobs', from: 'every colour', groups: 7, sat: 0.4, count: 14, minSize: 8, invert: false, color: 'blob colour', width: 2 }],
    ['noise', { grain: 0.06, scan: 0.2 }]] },
  'Classic mosh': { bg: 'transparent', base: { mode: 'strips', count: 6 }, stack: [
    ['face', { action: 'melt' }], ['datamosh', {}], ['jpeg', {}], ['pixelsort', {}], ['rgb', {}], ['noise', {}]] },
  // Moshpit's own (after the prototype's six): they show off animators and the time effects, so they move.
  'Moving datamosh': { bg: 'black', base: { mode: 'single', a: 0 }, stack: [
    ['transform', { zoom: 1.05 }, { x: { shape: 'saw', min: 0.45, max: 0.55 }, rot: { shape: 'sine', min: 0.48, max: 0.52, rate: 0.5 } }],
    ['bleed', { frames: 8, block: 16, refresh: 0.03, boost: 2 }], ['rgb', { rx: 8, bx: -8 }]] },
  'Kaleido tunnel': { bg: 'black', base: { mode: 'single', a: 0 }, stack: [
    ['mirror', { mode: 'kaleido', seg: 8 }, { rot: { shape: 'saw' } }],
    ['feedback', { frames: 10, amount: 0.75, zoom: 3, rot: 2 }], ['crush', { levels: 10 }]] },
  'Slit-scan drift': { bg: 'black', base: { mode: 'single', a: 0 }, stack: [
    ['wave', { amount: 40, size: 220 }, { phase: { shape: 'saw' } }], ['slitscan', { frames: 24, dir: 'left → right' }], ['noise', { grain: 0.06, scan: 0.2 }]] },
  'Stutter cut': { bg: 'black', base: { mode: 'strips', count: 5 }, stack: [
    ['transform', {}, { y: { shape: 'step', rate: 4, min: 0.4, max: 0.6 } }],
    ['stutter', { length: 6, chance: 0.6, mode: 'rewind' }], ['slices', { prob: 0.4 }], ['rgb', {}]] },
  'VHS melt': { bg: 'black', base: { mode: 'single', a: 0 }, stack: [
    ['wave', { amount: 12, size: 90 }, { phase: { shape: 'saw', rate: 2 } }], ['drag', { dir: 'down', length: 120, chance: 0.4 }],
    ['rgb', { rx: 12, bx: -12 }], ['feedback', { frames: 4, amount: 0.5, zoom: 0.5, op: 'screen' }], ['noise', { grain: 0.18, scan: 0.45 }]] },
  'Motion map': { bg: 'black', base: { mode: 'single', a: 0 }, stack: [
    ['transform', {}, { x: { shape: 'sine', min: 0.4, max: 0.6 }, zoom: { shape: 'triangle', min: 0.2, max: 0.3 } }],
    ['vectors', { block: 20, scale: 3, color: 'motion', bg: 'black' }], ['echo', { copies: 3, op: 'screen', alpha: 0.4 }]] },
};

/** Apply a recipe to a still: replaces background, base and chain, keeps seed/size/aspect. */
export function applyRecipe(s: Still, name: string): Still {
  const r = RECIPES[name];
  if (!r) throw new Error(`Unknown recipe: ${name}`);
  return {
    ...s,
    background: r.bg,
    clip: { base: resolveParams(BASE_PARAMS, r.base), chain: legacyChain(r.stack.map(([type, p, anim]) => ({ type, p, anim }))) },
  };
}

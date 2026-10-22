// LFO animators: a per-setting oscillator, as on Mosh Pro's wave button. Each animated setting sweeps between
// min and max (0–1 of its range) at a rate in cycles per clip, beat, bar or second. Everything is a function of
// the frame and the seed, so any frame renders the same on its own.
import { hashStr, mulberry32 } from './rng';
import type { Tempo } from './timeline';

export const LFO_SHAPES = ['sine', 'triangle', 'saw', 'ramp down', 'square', 'step', 'noise', 'random'] as const;
export type LfoShape = (typeof LFO_SHAPES)[number];
export const LFO_SYNCS = ['clip', 'beat', 'bar', 'second'] as const;
export type LfoSync = (typeof LFO_SYNCS)[number];
/** The rates the UI offers (cycles per unit), as on Mosh Pro's speed menu plus slower ones. */
export const LFO_RATES = [0.125, 0.25, 0.5, 1, 2, 3, 4, 8, 16] as const;

export interface Lfo {
  shape: LfoShape;
  /** Cycles per `sync` unit. */
  rate: number;
  sync: LfoSync;
  /** The sweep, 0–1 of the setting's range. min > max runs it upside down. */
  min: number;
  max: number;
  /** Start point in the cycle, 0–1. */
  phase: number;
  /** Step and random: the chance (0–1) that the value changes at each step. */
  chance: number;
  /** The part of the clip it runs in, 0–1. Outside it the slider's own value applies. */
  from: number;
  to: number;
}

export const defaultLfo = (): Lfo => ({ shape: 'sine', rate: 1, sync: 'clip', min: 0, max: 1, phase: 0, chance: 1, from: 0, to: 1 });

/** Where an LFO's timing comes from: the frame within its clip, the clip's length, and comp time. */
export interface LfoTime {
  local: number;
  length: number;
  fps: number;
  /** Comp frame, for tempo-synced rates. */
  frame: number;
  tempo: Tempo;
}

const rand = (key: string, n: number) => mulberry32(hashStr(`${key}:${n}`))();

/** Most recent step at or before `n` where the value changed (step/random with chance below 1). */
function lastChange(key: string, n: number, chance: number) {
  if (chance >= 1) return n;
  for (let j = n; j > n - 256; j--) if (rand(key + ':c', j) < chance) return j;
  return n - 256;
}

/** The LFO's raw output (0–1) at cycle position `x`. `frame` drives the per-frame 'random' shape. */
function wave(l: Lfo, x: number, frame: number, key: string): number {
  const n = Math.floor(x), f = x - n;
  switch (l.shape) {
    case 'sine': return 0.5 - 0.5 * Math.cos(2 * Math.PI * f);
    case 'triangle': return f < 0.5 ? 2 * f : 2 - 2 * f;
    case 'saw': return f;
    case 'ramp down': return 1 - f;
    case 'square': return f < 0.5 ? 0 : 1;
    case 'step': return rand(key, lastChange(key, n, l.chance));
    case 'noise': {
      const a = rand(key, n), b = rand(key, n + 1), s = f * f * (3 - 2 * f);
      return a + (b - a) * s;
    }
    case 'random': return rand(key, lastChange(key, frame, l.chance));
  }
}

/** Cycle position at a time: phase plus rate × (clip fraction, beats, bars or seconds). */
function cycles(l: Lfo, t: LfoTime) {
  const seconds = t.frame / t.fps;
  const units =
    l.sync === 'clip' ? t.local / Math.max(1, t.length)
    : l.sync === 'second' ? t.local / t.fps
    : ((seconds - t.tempo.offset) * t.tempo.bpm) / 60 / (l.sync === 'bar' ? t.tempo.beatsPerBar : 1);
  return l.phase + l.rate * units;
}

/**
 * The value (0–1 of the setting's range) an LFO gives at a time, or null outside its window.
 * `key` makes the random shapes differ per setting: seed, effect and param.
 */
export function lfoValue(l: Lfo, t: LfoTime, key: string): number | null {
  const u = t.local / Math.max(1, t.length);
  if (u < l.from || (l.to < 1 && u >= l.to)) return null;
  return l.min + (l.max - l.min) * wave(l, cycles(l, t), t.frame, key);
}

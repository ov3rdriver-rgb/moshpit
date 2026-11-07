// Reference renders of whole comps over time for the native timeline (native/crates/timeline): tracks and clip
// timing, transitions, returns and freezes, node graphs, automation (curves, LFOs, followers, macros, seed
// modes), triggers, generators, and temporal effects played in order (one stage cache across the run) and cold.
// Video comes from a synthetic source (an integer pattern of the media, frame index and size) that the Rust test
// draws the same way, and audio features from synthetic analysis data, so nothing depends on a decoder.
import { test } from 'vitest';
import { commands } from 'vitest/browser';
import { newProject, toFile, type Project } from '../../project/src';
import { offscreenRaster } from '../host/offscreen';
import {
  BASE_PARAMS, drawGenerator, makeSampler, renderComp, resolveParams, StageCache,
  type Comp, type EffectInstance, type FeatureData, type Frame, type MediaItem, type SourceProvider, type Track,
} from '../src';
import { loadPng } from '../test/image';
import { b64, png } from './png';

const OUT = '../../native/crates/timeline/tests/oracle';
const urls = import.meta.glob('../test/goldens/sources/*.png', { query: '?url', import: 'default', eager: true }) as Record<string, string>;

// ---------- synthetic media (mirrored in native/crates/timeline/tests/support) ----------

/** A video frame: an integer pattern of the media's salt, the frame index and the size, with a moving disc. */
export function synthVideo(salt: number, index: number, w: number, h: number): Frame {
  const d = new Uint8ClampedArray(w * h * 4);
  const cx = (index * 7 + salt * 50) % w, cy = (index * 5 + salt * 30) % h, rr = Math.floor(h / 5) * Math.floor(h / 5);
  for (let y = 0; y < h; y++)
    for (let x = 0; x < w; x++) {
      const u = Math.floor((x * 256) / w), v = Math.floor((y * 256) / h), j = (y * w + x) * 4;
      let r = (u + index * 6 + salt * 40) & 255, b = ((u ^ v) + index * 9 + salt * 77) & 255;
      const g = (v * 2 + ((u >> 4) & 1) * 60 + index * 3) & 255;
      if ((x - cx) * (x - cx) + (y - cy) * (y - cy) < rr) { r = 255 - r; b = 40; }
      d[j] = r; d[j + 1] = g; d[j + 2] = b; d[j + 3] = 255;
    }
  return { width: w, height: h, data: d };
}

/** Analysis data for the synthetic song: 10 s at 100 per second. */
export function synthAnalysis(): FeatureData {
  const n = 1000, a = (f: (i: number) => number) => Array.from({ length: n }, (_, i) => f(i));
  return {
    rate: 100,
    rms: a((i) => (i * 37 + (i >> 3) * 11) % 256),
    bands: Array.from({ length: 8 }, (_, b) => a((i) => (i * (b + 3) * 7 + b * 50) % 256)),
    flux: a((i) => (i * 13) % 256),
    onsets: [0.25, 0.61, 1, 1.37, 1.92, 2.5, 3.1, 3.6, 4.4],
  };
}

const SALT: Record<string, number> = { vidA: 0, vidB: 1, frz: 2 };
const img = (i: number): MediaItem => ({
  id: `img${i}`, name: `src${i}.png`, hash: `h${i}`, width: [900, 1200, 1000][i], height: [1125, 900, 1000][i], origin: 'file', path: `/goldens/sources/src${i}.png`,
});
const vid = (id: string, w: number, h: number, duration: number): MediaItem => ({
  id, name: `${id}.mp4`, hash: `q-${id}`, width: w, height: h, origin: 'file', path: `/synthetic/${id}.mp4`,
  video: { fps: 25, duration, frames: duration * 25, hasAudio: false },
});
const gen = (id: string, w: number, h: number, type: string, params: Record<string, unknown>, anim?: Record<string, unknown>): MediaItem => ({
  id, name: id, hash: `gen-${id}`, width: w, height: h, origin: 'generator', generator: { type, params, ...(anim ? { anim: anim as never } : {}) },
});
const MEDIA: MediaItem[] = [
  img(0), img(1), img(2),
  vid('vidA', 320, 240, 4), vid('vidB', 240, 320, 2), vid('frz', 160, 120, 3),
  gen('solid', 160, 120, 'solid', { color: '#2040ff', alpha: 0.6 }, { alpha: { shape: 'triangle', rate: 2, sync: 'second', min: 0.2, max: 1, phase: 0, chance: 1, from: 0, to: 1 } }),
  gen('grad', 160, 120, 'gradient', { from: '#13163a', to: '#ff8a5b', angle: 30 }),
  gen('radial', 200, 100, 'gradient', { shape: 'radial', cx: 0.3, cy: 0.6, radius: 0.5, mid: 0.3 }),
  gen('words', 160, 120, 'text', { text: 'MOSH\nPIT', size: 300, color: '#ffee00', bgAlpha: 0.3, bg: '#400000', align: 'left', x: 0.1 }),
  { id: 'song', name: 'song.wav', hash: 'songhash', width: 0, height: 0, origin: 'file', path: '/synthetic/song.wav', audio: { duration: 10, sampleRate: 44100, channels: 2 } },
];

// ---------- building comps ----------

const lfo = (o: Record<string, unknown>) => ({ shape: 'sine', rate: 1, sync: 'clip', min: 0, max: 1, phase: 0, chance: 1, from: 0, to: 1, ...o });
const fx = (id: string, type: string, params: Record<string, unknown> = {}, more: Partial<EffectInstance> = {}): EffectInstance =>
  ({ id, type, on: true, params, seedMode: { kind: 'fixed' }, ...more }) as EffectInstance;
const base = (o: Record<string, unknown> = {}) => resolveParams(BASE_PARAMS, o);
type ClipIn = Partial<Comp['tracks'][number]['clips'][number]> & { id: string; start: number; length: number };
const clip = (c: ClipIn) => ({ kind: 'mosh', sources: [], chain: [], ...c, base: base((c.base ?? {}) as Record<string, unknown>) });
const track = (id: string, clips: ClipIn[], more: Partial<Track> = {}): Track =>
  ({ id, name: id, blend: 'normal', opacity: 1, mute: false, solo: false, ...more, clips: clips.map(clip) }) as Track;
const comp = (id: string, tracks: Track[], more: Partial<Comp> = {}): Comp =>
  ({ id, name: id, fps: 25, frames: 60, longSide: 160, aspect: '4:3', background: 'black', seed: 4417, tracks, finalChain: [], audio: [], automation: [], ...more }) as Comp;
const SONG_TRACK = { id: 'aud', name: 'Song', gain: 1, mute: false, solo: false, clips: [{ id: 'ac', start: 0, length: 250, media: 'song', in: 0, gain: 1 }] };

interface Case {
  id: string;
  comps: Comp[];
  patterns?: Record<string, unknown>;
  markers?: unknown[];
  tempo?: { bpm: number; offset: number; beatsPerBar: number };
  /** Frames rendered cold (a fresh render each, no cache). */
  cold?: number[];
  /** Frames rendered in order from 0 to the last one, with one stage cache; the listed ones are saved. */
  inOrder?: number[];
}

const CASES: Case[] = [
  {
    id: 'tracks',
    comps: [
      comp('main', [
        track('top', [
          { id: 'c-top', kind: 'media', start: 2, length: 30, sources: [{ media: 'vidA', in: 3.5 }], base: { scale: 0.6, turn: 10, px: 0.1 }, speed: 1.5, end: 'ping-pong', chain: [fx('t1', 'rgb', { rx: 6 })] },
          { id: 'c-off', kind: 'media', start: 32, length: 10, sources: [{ media: 'img2' }], disabled: true },
        ], { blend: 'difference', opacity: 0.8 }),
        track('nest', [{ id: 'c-nest', kind: 'media', start: 0, length: 40, sources: [{ comp: 'inner', in: 2 }], end: 'loop', base: { fit: 'contain' } }], { blend: 'screen', opacity: 0.7 }),
        track('mid', [{ id: 'c-mid', start: 0, length: 40, sources: [{ media: 'vidB', in: 0.2 }, { media: 'img1' }, { below: true }], base: { mode: 'strips', count: 4 }, reverse: true, chain: [fx('m1', 'mirror', { mode: 'quad' })] }], { blend: 'multiply' }),
        track('muted', [{ id: 'c-mute', kind: 'media', start: 0, length: 40, sources: [{ media: 'img0' }] }], { mute: true }),
        track('bottom', [{ id: 'c-bot', kind: 'media', start: 0, length: 40, sources: [{ media: 'vidA', in: 0.4 }], chain: [fx('b1', 'glitch', { count: 12 }, { seedMode: { kind: 'everyN', n: 3 } })] }]),
      ], { finalChain: [fx('f1', 'noise', { grain: 0.15 }, { seedMode: { kind: 'everyFrame' } })] }),
      comp('inner', [track('in', [{ id: 'c-in', kind: 'media', start: 0, length: 10, sources: [{ media: 'vidB' }], chain: [fx('i1', 'pixelsort', {})] }])], { frames: 10, aspect: '1:1', longSide: 200, background: 'transparent' }),
    ],
    cold: [0, 7, 19, 33],
  },
  {
    id: 'transitions',
    comps: [
      comp('main', [
        track('t', [
          { id: 'k1', kind: 'media', start: 0, length: 8, sources: [{ media: 'vidA' }], transition: { type: 'dissolve', length: 4 } },
          { id: 'k2', kind: 'media', start: 8, length: 8, sources: [{ media: 'img1' }], transition: { type: 'wipe', length: 5, dir: 'left' } },
          { id: 'k3', kind: 'media', start: 16, length: 8, sources: [{ media: 'vidB' }], transition: { type: 'stutter', length: 6 } },
          { id: 'k4', kind: 'media', start: 24, length: 8, sources: [{ media: 'vidA', in: 1 }], transition: { type: 'bleed', length: 6 } },
          { id: 'k5', kind: 'media', start: 32, length: 8, sources: [{ media: 'vidB', in: 0.5 }], transition: { type: 'slitscan', length: 5, dir: 'up' } },
          { id: 'k6', kind: 'media', start: 40, length: 8, sources: [{ media: 'img0' }], transition: { type: 'wipe', length: 3 } },
          { id: 'k7', kind: 'media', start: 48, length: 4, sources: [{ media: 'vidA' }] },
        ], { chain: [fx('ti', 'rgb', { rx: 4 })] }),
      ], { frames: 52 }),
    ],
    inOrder: [1, 3, 8, 10, 12, 16, 18, 20, 24, 26, 29, 32, 34, 36, 40, 42, 48],
    cold: [27, 35],
  },
  {
    id: 'returns',
    comps: [
      comp('main', [
        track('fx', [], { return: true, chain: [fx('r1', 'blur', { size: 12 })], blend: 'screen', opacity: 0.9 }),
        track('a', [{ id: 'ca', kind: 'media', start: 0, length: 30, sources: [{ media: 'vidA' }] }], { sends: { fx: 0.6 }, blend: 'lighter', opacity: 0.5 }),
        track('frozen', [{ id: 'cf', kind: 'media', start: 0, length: 30, sources: [{ media: 'img0' }] }], { frozen: { media: 'frz', from: 5, to: 25 } }),
        track('b', [{ id: 'cb', start: 0, length: 30, sources: [{ media: 'img2' }, { below: true }], base: { mode: 'blocks', count: 5 } }], { sends: { fx: 0.5 } }),
        track('c', [{ id: 'cc', kind: 'media', start: 0, length: 30, sources: [{ media: 'vidB' }] }], { sends: { fx: 1 }, chain: [fx('cc1', 'crush', { bits: 3 })] }),
      ], { frames: 30 }),
    ],
    cold: [0, 10, 24],
  },
  {
    id: 'graphs',
    comps: [
      comp('main', [
        track('g', [{
          id: 'cg', start: 0, length: 20, sources: [{ media: 'vidA' }, { media: 'img1' }], base: { mode: 'blocks', count: 4 }, chain: [fx('g1', 'slices', {})],
          graph: {
            nodes: [
              { id: 'mix', kind: 'mix', linked: true, x: 0, y: 0 },
              { id: 'stk', kind: 'stack', linked: true, x: 0, y: 0 },
              { id: 's2', kind: 'source', source: { media: 'img2' }, x: 0, y: 0 },
              { id: 'sv', kind: 'source', source: { media: 'vidB', in: 0.3 }, x: 0, y: 0 },
              { id: 'own', kind: 'mix', base: base({ mode: 'strips', dir: 'vertical', count: 5 }), x: 0, y: 0 },
              { id: 'st2', kind: 'stack', chain: [fx('g2', 'pixelsort', { key: 'red' })], x: 0, y: 0 },
              { id: 'bl', kind: 'blend', blend: 'difference', opacity: 0.7, x: 0, y: 0 },
              { id: 'dl', kind: 'delay', frames: 2, x: 0, y: 0 },
              { id: 'ky', kind: 'key', key: 'luma', x: 0, y: 0 },
              { id: 'out', kind: 'output', x: 0, y: 0 },
            ],
            edges: [
              { from: 'mix', to: 'stk', port: 0 },
              { from: 's2', to: 'own', port: 0 }, { from: 'sv', to: 'own', port: 1 },
              { from: 'own', to: 'st2', port: 0 }, { from: 'sv', to: 'st2', port: 1 },
              { from: 'stk', to: 'bl', port: 0 }, { from: 'st2', to: 'dl', port: 0 }, { from: 'dl', to: 'bl', port: 1 },
              { from: 'bl', to: 'ky', port: 0 }, { from: 'sv', to: 'ky', port: 1 },
              { from: 'ky', to: 'out', port: 0 },
            ],
          },
        }]),
      ], {
        frames: 20, background: 'transparent',
        finalChain: [fx('fc', 'crush', { bits: 4 })],
        finalGraph: {
          nodes: [
            { id: 'comp', kind: 'source', source: { composite: true }, x: 0, y: 0 },
            { id: 'lst', kind: 'stack', linked: true, x: 0, y: 0 },
            { id: 'fd', kind: 'delay', frames: 3, x: 0, y: 0 },
            { id: 'fb', kind: 'blend', blend: 'screen', opacity: 0.5, x: 0, y: 0 },
            { id: 'fo', kind: 'output', x: 0, y: 0 },
          ],
          edges: [{ from: 'lst', to: 'fb', port: 0 }, { from: 'comp', to: 'fd', port: 0 }, { from: 'fd', to: 'fb', port: 1 }, { from: 'fb', to: 'fo', port: 0 }],
        },
      }),
    ],
    inOrder: [0, 1, 2, 5, 6],
    cold: [6, 13],
  },
  {
    id: 'automation',
    tempo: { bpm: 100, offset: 0.12, beatsPerBar: 3 },
    patterns: {
      p1: { id: 'p1', length: 20, points: [{ t: 0, v: 0, shape: 'linear', tension: 0 }, { t: 6, v: 1, shape: 'curve', tension: 0.6 }, { t: 12, v: 0.3, shape: 'hold', tension: 0 }, { t: 16, v: 0.8, shape: 'curve', tension: -0.5 }] },
      p2: { id: 'p2', length: 30, points: [{ t: 0, v: 0.2, shape: 'linear', tension: 0 }, { t: 30, v: 0.9, shape: 'linear', tension: 0 }] },
      p3: { id: 'p3', length: 10, points: [{ t: 0, v: 1, shape: 'linear', tension: 0 }, { t: 10, v: 0, shape: 'linear', tension: 0 }] },
    },
    comps: [
      comp('main', [
        track('gens', [{ id: 'cgen', start: 0, length: 60, sources: [{ media: 'solid' }, { media: 'grad' }, { media: 'radial' }], base: { mode: 'layer', op: 'screen', alpha: 0.8 } }], { blend: 'overlay', opacity: 0.6 }),
        track('a', [{
          id: 'ca', start: 0, length: 60, sources: [{ media: 'vidA' }, { media: 'img1' }], base: { mode: 'strips', count: 5 }, end: 'loop',
          baseAnim: { count: lfo({ shape: 'square', rate: 2 }) },
          chain: [
            fx('rgb', 'rgb', { rx: 10 }, { anim: { ry: lfo({ shape: 'saw', rate: 3 }), rx: lfo({ shape: 'sine', sync: 'beat', rate: 0.5 }) } as never }),
            fx('sl', 'slices', {}, { seedMode: { kind: 'everyBeat' } }),
            fx('gl', 'glitch', { count: 10 }, { seedMode: { kind: 'everyBar' }, anim: { size: lfo({ shape: 'step', rate: 4, sync: 'second', chance: 0.5 }), count: lfo({ shape: 'noise', rate: 2, sync: 'bar' }) } as never }),
            fx('sh', 'shake', {}, { seedMode: { kind: 'onset' }, anim: { amount: lfo({ shape: 'random', chance: 0.4, from: 0.2, to: 0.8 }) } as never }),
            fx('wv', 'wave', {}, { seedMode: { kind: 'everyLoop' }, anim: { phase: lfo({ shape: 'triangle', rate: 2, phase: 0.25 }), amount: lfo({ shape: 'ramp down', min: 0.9, max: 0.1 }) } as never }),
          ],
        }], { sends: { ret: 0.2 } }),
        track('ret', [], { return: true, chain: [fx('rb', 'blur', { size: 8 })] }),
        track('b', [{ id: 'cb', kind: 'media', start: 0, length: 60, sources: [{ media: 'vidB' }], chain: [fx('cr', 'color', { hue: 20 })] }]),
      ], {
        audio: [SONG_TRACK] as never,
        automation: [
          { id: 'at1', name: 'A', mute: false, clips: [
            { id: 'ak1', start: 0, length: 40, kind: 'curve', target: { effect: 'rgb', param: 'rx' }, pattern: 'p1', loop: true, offset: 3 },
            { id: 'ak2', start: 5, length: 50, kind: 'curve', target: { base: 'ca', param: 'count' }, pattern: 'p2' },
            { id: 'ak3', start: 0, length: 60, kind: 'curve', target: { track: 'b', prop: 'opacity' }, pattern: 'p3', loop: true },
            { id: 'ak4', start: 0, length: 60, kind: 'curve', target: { track: 'a', prop: 'send', to: 'ret' }, pattern: 'p2' },
            { id: 'ak5', start: 0, length: 60, kind: 'curve', target: { macro: 'm1' }, pattern: 'p3', loop: true },
            { id: 'ak6', start: 0, length: 60, kind: 'curve', target: { media: 'grad', param: 'angle' }, pattern: 'p2' },
          ] },
          { id: 'at2', name: 'B', mute: false, clips: [
            { id: 'ak7', start: 0, length: 60, kind: 'audio', target: { effect: 'cr', param: 'hue' }, audio: { track: 'aud', feature: 'bass', amount: 0.5, attack: 10, release: 200, invert: false } },
            { id: 'ak8', start: 10, length: 40, kind: 'audio', target: { effect: 'rgb', param: 'rx' }, audio: { track: 'aud', feature: 'level', amount: -0.3, attack: 50, release: 50, invert: true } },
            { id: 'ak9', start: 0, length: 60, kind: 'curve', target: { effect: 'rgb', param: 'rx' }, pattern: 'p3' },
          ] },
          { id: 'at3', name: 'Muted', mute: true, clips: [{ id: 'ak10', start: 0, length: 60, kind: 'curve', target: { effect: 'cr', param: 'sat' }, pattern: 'p2' }] },
        ] as never,
        macros: [{ id: 'm1', name: 'Drive', value: 0.3, maps: [
          { target: { effect: 'cr', param: 'sat' }, lo: 0.1, hi: 0.9 },
          { target: { base: 'cgen', param: 'alpha' }, lo: 1, hi: 0.2 },
          { target: { effect: 'gl', param: 'count' }, lo: 0, hi: 1 },
        ] }],
      }),
    ],
    cold: [0, 3, 8, 13, 17, 22, 29, 36, 44, 57],
  },
  {
    id: 'triggers',
    tempo: { bpm: 150, offset: 0, beatsPerBar: 4 },
    markers: [{ id: 'mk1', frame: 6, name: 'a' }, { id: 'mk2', frame: 14, name: 'b' }],
    comps: [
      comp('main', [
        track('a', [
          { id: 'ka', kind: 'media', start: 0, length: 40, sources: [{ media: 'vidA' }], chain: [fx('ra', 'slices', {}), fx('tg', 'rgb', { rx: 15 }), fx('gt', 'mirror', {})] },
        ], { blend: 'screen', opacity: 0.8 }),
        track('b', [{ id: 'kb', start: 0, length: 40, sources: [{ media: 'img1' }, { media: 'vidB' }], base: { mode: 'blocks', count: 4 }, chain: [fx('kbn', 'noise', {})], takes: [11, 22, 33] }]),
        track('c', [{ id: 'kc', kind: 'media', start: 0, length: 40, sources: [{ media: 'img2' }] }], { blend: 'difference', opacity: 0.6 }),
        track('d', [{ id: 'kd', kind: 'media', start: 0, length: 40, sources: [{ media: 'vidB' }], chain: [fx('kdx', 'transform', { zoom: 1.1, rot: 5 })] }], { blend: 'lighter', opacity: 0.4 }),
      ], {
        audio: [SONG_TRACK] as never,
        triggers: [
          { id: 'tr1', on: true, source: 'beat', every: 1, chance: 1, action: 'reseed', effect: 'ra' },
          { id: 'tr2', on: true, source: 'bar', every: 1, chance: 1, action: 'toggle', effect: 'tg' },
          { id: 'tr3', on: true, source: 'onset', every: 1, chance: 1, action: 'gate', effect: 'gt', hold: 3 },
          { id: 'tr4', on: true, source: 'marker', every: 1, chance: 1, action: 'recipe', clip: 'kc', recipes: ['Classic mosh', 'Kaleido tunnel', 'nope'] },
          { id: 'tr5', on: true, source: 'beat', every: 2, chance: 0.7, action: 'take', clip: 'kb' },
          { id: 'tr6', on: true, source: 'beat', every: 3, chance: 1, action: 'resample', clip: 'kd' },
          { id: 'tr7', on: false, source: 'beat', every: 1, chance: 1, action: 'toggle', effect: 'kbn' },
        ] as never,
      }),
    ],
    cold: [0, 5, 9, 13, 16, 22, 31],
  },
  {
    id: 'temporal',
    comps: [
      comp('main', [
        track('fb', [{ id: 'cfb', kind: 'media', start: 0, length: 20, sources: [{ media: 'vidA' }], chain: [fx('fb1', 'feedback', { frames: 3, zoom: 4, rot: 2 }), fx('fb2', 'rgb', { rx: 3 })] }], { blend: 'screen', opacity: 0.6 }),
        track('bl', [{ id: 'cbl', kind: 'media', start: 2, length: 18, sources: [{ media: 'vidB' }], chain: [fx('bl1', 'bleed', { frames: 3, refresh: 0.1 })] }], { blend: 'difference', opacity: 0.7 }),
        track('st', [{ id: 'cst', kind: 'media', start: 0, length: 20, sources: [{ media: 'vidA', in: 1 }], chain: [fx('st1', 'stutter', { length: 4, chance: 1, mode: 'rewind' }), fx('st2', 'slitscan', { frames: 5 })] }], { opacity: 0.5, chain: [fx('ins', 'feedback', { frames: 2, zoom: -3 })] }),
        track('bot', [{ id: 'cbo', kind: 'media', start: 0, length: 20, sources: [{ media: 'vidB', in: 0.6 }], chain: [fx('vc', 'vectors', {}), fx('fs', 'flowsort', {})] }]),
      ], { frames: 20, finalChain: [fx('fe', 'echo', { copies: 2 }), fx('ffb', 'feedback', { frames: 2, amount: 0.5 })] }),
    ],
    inOrder: [0, 1, 2, 3, 5, 8, 9, 12, 15],
    cold: [5, 9, 15],
  },
  // Carrying effects alone on the picture: played in order they continue from their own output past their window,
  // cold they replay it, and the two differ a lot.
  {
    id: 'carry-feedback',
    comps: [comp('main', [track('t', [{ id: 'cf', kind: 'media', start: 0, length: 16, sources: [{ media: 'vidA' }], chain: [fx('cf1', 'feedback', { frames: 2, amount: 0.95, zoom: 6, rot: 5 })] }])], { frames: 16 })],
    inOrder: [4, 8, 12],
    cold: [8, 12],
  },
  {
    id: 'carry-bleed',
    comps: [comp('main', [track('t', [{ id: 'cb', kind: 'media', start: 0, length: 16, sources: [{ media: 'vidB' }], chain: [fx('cb1', 'bleed', { frames: 2, refresh: 0 })] }])], { frames: 16 })],
    inOrder: [6, 10],
    cold: [10],
  },
];

test('timeline oracle', async () => {
  const images = Object.fromEntries(await Promise.all([0, 1, 2].map(async (i) => [`img${i}`, await loadPng(urls[`../test/goldens/sources/src${i}.png`])] as const)));
  const analysis = synthAnalysis();
  const manifest: unknown[] = [];
  for (const c of CASES) {
    const p: Project = { ...newProject([]), media: MEDIA, comps: c.comps, mainComp: 'main', patterns: (c.patterns ?? {}) as never, markers: (c.markers ?? []) as never, tempo: c.tempo ?? { bpm: 120, offset: 0, beatsPerBar: 4 } };
    await commands.writeFile(`${OUT}/${c.id}.mosh`, JSON.stringify(toFile(p, (a) => (a.startsWith('/goldens') ? '../../../../../packages/engine/test' + a : a)), null, 1));
    const features = makeSampler(p.comps, p.media, (h) => (h === 'songhash' ? analysis : undefined));
    const provider = (cache?: StageCache): SourceProvider => ({
      async image(m) {
        if (m.generator) {
          const cv = new OffscreenCanvas(m.width, m.height), x = cv.getContext('2d', { willReadFrequently: true })!;
          drawGenerator(x as never, m.width, m.height, m.generator);
          return offscreenRaster.toFrame(cv as never);
        }
        return images[m.id];
      },
      video(key) {
        const [id, index, size] = key.split('@'), [w, h] = size.split('x').map(Number);
        return synthVideo(SALT[id], Number(index), w, h);
      },
      features,
      cache,
    });
    const frames: { frame: number; mode: string; file: string }[] = [];
    for (const f of c.cold ?? []) {
      const { frame } = await renderComp(p, 'main', f, offscreenRaster, provider());
      const file = `${c.id}-cold-${f}.png`;
      await commands.writeFile(`${OUT}/${file}`, b64(await png(frame)), 'base64');
      frames.push({ frame: f, mode: 'cold', file });
    }
    if (c.inOrder) {
      const pv = provider(new StageCache(1 << 30));
      for (let f = 0; f <= Math.max(...c.inOrder); f++) {
        const { frame } = await renderComp(p, 'main', f, offscreenRaster, pv);
        if (!c.inOrder.includes(f)) continue;
        const file = `${c.id}-order-${f}.png`;
        await commands.writeFile(`${OUT}/${file}`, b64(await png(frame)), 'base64');
        frames.push({ frame: f, mode: 'order', file });
      }
    }
    manifest.push({ id: c.id, project: `${c.id}.mosh`, frames });
  }
  await commands.writeFile(`${OUT}/manifest.json`, JSON.stringify({ cases: manifest }, null, 1));
});

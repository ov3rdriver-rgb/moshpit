// Reference renders for the native (Rust) engine: every effect, base mix and recipe, rendered by this engine on
// the CPU (no GPU host), written to native/crates/engine/tests/oracle/ with a manifest the Rust tests read.
// The prototype goldens (test/goldens) cover the prototype's 15 effects; these cover the rest, more modes,
// seeds and seed modes, temporal effects over a synthetic history, and every recipe.
import { test } from 'vitest';
import { commands } from 'vitest/browser';
import { offscreenRaster } from '../host/offscreen';
import {
  applyRecipe, defaultStill, EFFECT_LIST, fitSources, frameSize, importPresetV1, RECIPES, renderStill, resolveParams, BASE_PARAMS,
  type Frame, type Still,
} from '../src';
import { loadPng } from '../test/image';

const OUT = '../../native/crates/engine/tests/oracle';
const LONG = 384;
const SEED = 4417;

const urls = import.meta.glob('../test/goldens/sources/*.png', { query: '?url', import: 'default', eager: true }) as Record<string, string>;

// ---------- PNG writing (zlib through CompressionStream) ----------
const CRC = new Uint32Array(256).map((_, n) => {
  let c = n;
  for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
  return c >>> 0;
});
const crc32 = (b: Uint8Array) => {
  let c = 0xffffffff;
  for (const v of b) c = CRC[(c ^ v) & 255] ^ (c >>> 8);
  return (c ^ 0xffffffff) >>> 0;
};
async function deflate(b: Uint8Array) {
  const s = new Blob([b as BlobPart]).stream().pipeThrough(new CompressionStream('deflate'));
  return new Uint8Array(await new Response(s).arrayBuffer());
}
async function png(f: Frame) {
  const raw = new Uint8Array((f.width * 4 + 1) * f.height);
  for (let y = 0; y < f.height; y++) raw.set(f.data.subarray(y * f.width * 4, (y + 1) * f.width * 4), y * (f.width * 4 + 1) + 1);
  const chunk = (type: string, data: Uint8Array) => {
    const o = new Uint8Array(12 + data.length), dv = new DataView(o.buffer);
    dv.setUint32(0, data.length);
    for (let i = 0; i < 4; i++) o[4 + i] = type.charCodeAt(i);
    o.set(data, 8);
    dv.setUint32(8 + data.length, crc32(o.subarray(4, 8 + data.length)));
    return o;
  };
  const ihdr = new Uint8Array(13), dv = new DataView(ihdr.buffer);
  dv.setUint32(0, f.width); dv.setUint32(4, f.height);
  ihdr.set([8, 6, 0, 0, 0], 8);
  const parts = [new Uint8Array([137, 80, 78, 71, 13, 10, 26, 10]), chunk('IHDR', ihdr), chunk('IDAT', await deflate(raw)), chunk('IEND', new Uint8Array())];
  const out = new Uint8Array(parts.reduce((n, p) => n + p.length, 0));
  let o = 0;
  for (const p of parts) { out.set(p, o); o += p.length; }
  return out;
}
const b64 = (b: Uint8Array) => {
  let s = '';
  for (let i = 0; i < b.length; i += 0x8000) s += String.fromCharCode(...b.subarray(i, i + 0x8000));
  return btoa(s);
};
const save = async (name: string, bytes: Uint8Array) => commands.writeFile(`${OUT}/${name}`, b64(bytes), 'base64');

// ---------- cases ----------
type Fx = [string, Record<string, unknown>] | [string, Record<string, unknown>, { seedMode?: unknown; seedKey?: string }];
interface Case {
  id: string;
  base?: Record<string, unknown>;
  chain?: Fx[];
  recipe?: string;
  seed?: number;
  frame?: number;
  /** Temporal cases: history n frames back is the chain's input wrap-shifted by (dx·n, dy·n) pixels. */
  history?: { dx: number; dy: number };
}
const SINGLE = { mode: 'single', a: 0 };
const PROTOTYPE = new Set(['cutout', 'quad', 'drag', 'tracker', 'labels', 'face', 'datamosh', 'jpeg', 'pixelsort', 'rgb', 'slices', 'mirror', 'echo', 'crush', 'noise']);
const HIST = { dx: 6, dy: 3 };
const CASES: Case[] = [
  // Every effect the prototype goldens don't cover, alone at defaults.
  ...EFFECT_LIST.filter((e) => !PROTOTYPE.has(e.type)).map((e) => ({ id: `fx-${e.type}`, chain: [[e.type, {}]] as Fx[] })),
  // More modes.
  { id: 'transform-move', chain: [['transform', { x: 0.2, y: -0.1, zoom: 1.3, rot: 20 }]] },
  { id: 'transform-clear', chain: [['transform', { x: -0.1, zoom: 0.6, rot: -15, edge: 'clear' }]] },
  { id: 'wave-vertical', chain: [['wave', { dir: 'vertical', amount: 40, size: 90, phase: 0.3 }]] },
  { id: 'feedback-history', frame: 12, history: HIST, chain: [['feedback', { frames: 6 }]] },
  { id: 'feedback-screen', frame: 12, history: HIST, chain: [['feedback', { frames: 4, op: 'screen', zoom: -3, rot: 4, dx: 10 }]] },
  { id: 'bleed-history', frame: 12, history: HIST, chain: [['bleed', { frames: 5, refresh: 0.2 }]] },
  { id: 'stutter-rewind', frame: 13, history: HIST, chain: [['stutter', { length: 8, chance: 1, mode: 'rewind' }]] },
  { id: 'stutter-hold', frame: 13, history: HIST, chain: [['stutter', { length: 8, chance: 1, mode: 'hold' }]] },
  { id: 'stutter-slow', frame: 13, history: HIST, chain: [['stutter', { length: 8, chance: 1, mode: 'slow' }]] },
  { id: 'slitscan-history', frame: 20, history: HIST, chain: [['slitscan', { frames: 8 }]] },
  { id: 'slitscan-across', frame: 20, history: HIST, chain: [['slitscan', { frames: 12, dir: 'right → left' }]] },
  { id: 'flowsort-history', frame: 4, history: HIST, chain: [['flowsort', { thr: 0.5 }]] },
  { id: 'vectors-history', frame: 4, history: HIST, chain: [['vectors', {}]] },
  { id: 'vectors-motion', frame: 4, history: { dx: -5, dy: 7 }, chain: [['vectors', { color: 'motion', bg: 'black', block: 16 }]] },
  { id: 'tracker-trail', frame: 6, history: HIST, base: { mode: 'single', a: 2 }, chain: [['tracker', { mode: 'blobs', from: 'every colour', color: 'blob colour', trail: 3 }]] },
  { id: 'track-colour', base: { mode: 'single', a: 1 }, chain: [['track', { what: 'colour', target: '#ff45d6', action: 'centre' }]] },
  { id: 'track-bright-zoom', chain: [['track', { what: 'brightest', action: 'zoom in', zoom: 2.5 }]] },
  { id: 'track-dark-mark', chain: [['track', { what: 'darkest', action: 'mark' }]] },
  { id: 'track-pin', chain: [['track', { what: 'face', action: 'hold still', edge: 'wrap', x: 0.3, pinOn: true, pin: 2, pinSize: 0.3 }]] },
  { id: 'lens-pinch', chain: [['lens', { amount: -0.6, zoom: 1.2, edge: 'wrap' }]] },
  { id: 'splitter-horizontal', chain: [['splitter', { dir: 'horizontal', count: 5, shift: -0.15, spread: 0.4 }]] },
  { id: 'smear-blur', chain: [['smear', { mode: 'blur', angle: 30, length: 60 }]] },
  { id: 'stretch-up', chain: [['stretch', { dir: 'up', from: 0.3, wave: 30, jag: 10 }]] },
  { id: 'stretch-left', chain: [['stretch', { dir: 'left', from: 0.6, amount: 0.2 }]] },
  { id: 'melt-left-clear', chain: [['melt', { dir: 'left', edge: 'clear', phase: 2.5 }]] },
  { id: 'shake-vertical', chain: [['shake', { dir: 'vertical', edge: 'clear', amount: 60 }]] },
  { id: 'strobe-black', chain: [['strobe', { mode: 'black', amount: 0.6 }]] },
  { id: 'strobe-invert', chain: [['strobe', { mode: 'invert', amount: 0.8 }]] },
  { id: 'strobe-transparent', chain: [['strobe', { mode: 'transparent', amount: 0.5 }]] },
  { id: 'strobe-off', frame: 2, chain: [['strobe', {}, { seedMode: { kind: 'everyFrame' } }]] },
  { id: 'ascii-blocks', chain: [['ascii', { chars: 'blocks', bg: 'transparent', cell: 10 }]] },
  { id: 'ascii-picture', chain: [['ascii', { chars: 'binary', bg: 'picture', colorize: false, invert: true }]] },
  { id: 'color-grade', chain: [['color', { bright: 0.1, contrast: 0.4, sat: 1.6, hue: 40 }]] },
  { id: 'color-invert', chain: [['color', { contrast: -0.3, sat: 0.3, hue: -120, invert: true }]] },
  { id: 'glow-tint', chain: [['glow', { amount: 1.5, thr: 0.3, size: 60, tint: '#ff8800' }]] },
  { id: 'blur-hard', chain: [['blur', { size: 20, soft: false }]] },
  { id: 'solarize-mono', chain: [['solarize', { mono: true, centre: 0.4, curve: 2 }]] },
  { id: 'duotone-half', chain: [['duotone', { dark: '#102030', light: '#ffee88', gamma: 0.7, amount: 0.6 }]] },
  { id: 'dither-colour', chain: [['dither', { mono: false, levels: 4, cell: 3 }]] },
  { id: 'edges-keep', chain: [['edges', { passthru: 0.5, gain: 4, line: '#00ffcc' }]] },
  // Prototype effects in modes the goldens don't reach.
  { id: 'cutout-brights', chain: [['cutout', { key: 'brights', thr: 80, keep: 'largest 3', block: 6 }]] },
  { id: 'cutout-darks', chain: [['cutout', { key: 'darks', thr: 90, keep: 'everything', holes: false, inv: true }]] },
  { id: 'cutout-skin', chain: [['cutout', { key: 'non-skin' }]] },
  { id: 'cutout-dull', base: { mode: 'single', a: 1 }, chain: [['cutout', { key: 'dull colours', thr: 40 }]] },
  { id: 'quad-everywhere', chain: [['quad', { maskOnly: false, keepFine: false, detail: 8 }]] },
  { id: 'drag-bright', chain: [['drag', { from: 'bright areas', thr: 160, dir: 'down + left' }]] },
  { id: 'drag-dark-up', chain: [['drag', { from: 'dark areas', thr: 80, dir: 'up' }]] },
  { id: 'face-melt-outline', chain: [['face', { action: 'melt', outline: true, pad: 30 }]] },
  { id: 'echo-screen', chain: [['echo', { op: 'screen', copies: 6, scale: -4, rot: -3, dy: 12 }]] },
  { id: 'echo-hue', chain: [['echo', { op: 'hue', copies: 3, alpha: 0.9 }]] },
  { id: 'echo-dodge', chain: [['echo', { op: 'color-dodge', copies: 2 }]] },
  { id: 'echo-overlay', chain: [['echo', { op: 'overlay', copies: 3 }]] },
  { id: 'echo-exclusion', chain: [['echo', { op: 'exclusion', copies: 3 }]] },
  { id: 'echo-lighter', chain: [['echo', { op: 'lighter', copies: 3, alpha: 0.4 }]] },
  { id: 'labels-serif', chain: [['labels', { font: 'serif', size: 40, count: 6, rot: 0.6 }]] },
  { id: 'mirror-quad', chain: [['mirror', { mode: 'quad' }]] },
  { id: 'mirror-bottom', chain: [['mirror', { mode: 'bottom → top' }]] },
  { id: 'pixelsort-red', chain: [['pixelsort', { key: 'red', lo: 30, hi: 240 }]] },
  { id: 'noise-colour', chain: [['noise', { mono: false, grain: 0.3, scan: 0.5, spacing: 5 }]] },
  { id: 'tracker-bright-blobs', base: { mode: 'single', a: 1 }, chain: [['tracker', { mode: 'blobs', from: 'bright', thr: 150 }]] },
  { id: 'tracker-faces-only', chain: [['tracker', { region: 'faces only', mode: 'points + lines', points: 60 }]] },
  // Base mixes with other settings.
  { id: 'base-strips-vertical', base: { mode: 'strips', dir: 'vertical', count: 9 }, chain: [] },
  { id: 'base-blocks-many', base: { mode: 'blocks', count: 14 }, chain: [] },
  { id: 'base-layer-screen', base: { mode: 'layer', op: 'screen', alpha: 0.5 }, chain: [] },
  { id: 'base-layer-multiply', base: { mode: 'layer', op: 'multiply', alpha: 0.9 }, chain: [] },
  { id: 'base-layer-hue', base: { mode: 'layer', op: 'hue', alpha: 0.8 }, chain: [] },
  { id: 'base-layer-lighter', base: { mode: 'layer', op: 'lighter', alpha: 0.6 }, chain: [] },
  { id: 'base-layer-overlay', base: { mode: 'layer', op: 'overlay', alpha: 0.7 }, chain: [] },
  { id: 'base-layer-hardlight', base: { mode: 'layer', op: 'hard-light', alpha: 0.7 }, chain: [] },
  { id: 'base-layer-exclusion', base: { mode: 'layer', op: 'exclusion', alpha: 0.7 }, chain: [] },
  { id: 'base-layer-dodge', base: { mode: 'layer', op: 'color-dodge', alpha: 0.7 }, chain: [] },
  { id: 'base-luma-inverted', base: { mode: 'luma key', a: 2, b: 0, thr: 90, inv: true }, chain: [] },
  { id: 'base-collage-turns', base: { mode: 'collage', count: 20, rot: 0.8, zoom: 2, snap: 20 }, chain: [] },
  { id: 'fit-contain', base: { mode: 'single', a: 1, fit: 'contain' }, chain: [] },
  { id: 'fit-stretch', base: { mode: 'single', a: 2, fit: 'stretch' }, chain: [] },
  { id: 'fit-placed', base: { mode: 'single', a: 0, fit: 'cover', px: 0.1, py: -0.2, scale: 0.7, turn: 25 }, chain: [] },
  // Seeds and seed modes: the same chain at other project seeds, re-rolled per frame, and keyed by an instance id.
  { id: 'seed-1', seed: 1, chain: [['slices', {}], ['noise', {}]] },
  { id: 'seed-987654', seed: 987654, chain: [['slices', {}], ['noise', {}]] },
  { id: 'seed-every-frame', frame: 7, chain: [['slices', {}, { seedMode: { kind: 'everyFrame' } }], ['glitch', {}, { seedMode: { kind: 'everyN', n: 3 } }]] },
  { id: 'seed-instance-key', chain: [['glitch', { count: 30 }, { seedKey: 'fx_3f9a1c22b0de' }], ['melt', {}, { seedKey: 'fx_77aa00bb11cc' }]] },
  { id: 'seed-index', chain: [['shake', {}, { seedMode: { kind: 'index', i: 42 } }]] },
  // Every recipe (LFO animators are not applied: a plain still render of each chain).
  ...Object.keys(RECIPES).map((r) => ({ id: 'recipe-' + r.toLowerCase().replace(/[^a-z]+/g, '-'), recipe: r })),
];

function stillOf(c: Case): Still {
  if (c.recipe) return { ...applyRecipe(defaultStill(), c.recipe), seed: c.seed ?? SEED };
  const s = importPresetV1({ app: 'moshpit', v: 1, seed: c.seed ?? SEED, aspect: 'first image', base: c.base ?? SINGLE, stack: (c.chain ?? []).map(([type, p]) => ({ type, on: true, p })) });
  s.clip.chain.forEach((fx, i) => {
    const o = c.chain![i][2];
    if (o?.seedMode) fx.seedMode = o.seedMode as never;
    if (o?.seedKey) fx.seedKey = o.seedKey;
  });
  return s;
}

/** Wrap-shift a frame by (dx, dy) pixels. */
function shifted(f: Frame, dx: number, dy: number): Frame {
  const W = f.width, H = f.height, s = new Uint32Array(f.data.buffer.slice(0)), o = new Uint32Array(W * H);
  const w = (v: number, n: number) => ((v % n) + n) % n;
  for (let y = 0; y < H; y++) for (let x = 0; x < W; x++) o[y * W + x] = s[w(y - dy, H) * W + w(x - dx, W)];
  return { width: W, height: H, data: new Uint8ClampedArray(o.buffer) };
}

test('native oracle', async () => {
  const sources = await Promise.all([0, 1, 2].map((i) => loadPng(urls[`../test/goldens/sources/src${i}.png`])));
  const manifest: unknown[] = [];
  for (const c of CASES) {
    const still = stillOf(c);
    const frame = c.frame ?? 0;
    let history;
    if (c.history) {
      // The chain's first step reads the mix: the fitted source (single mode).
      const [W, H] = frameSize(LONG, still.aspect, sources[0]);
      const base = resolveParams(BASE_PARAMS, still.clip.base);
      const mix = fitSources(sources, W, H, offscreenRaster, base)[Math.round(Number(base.a))].frame;
      const h = c.history;
      history = async (_i: number, n: number) => (n <= frame ? shifted(mix, h.dx * n, h.dy * n) : null);
    }
    const { frame: out } = await renderStill(still, sources, offscreenRaster, LONG, frame, history);
    await save(`${c.id}.png`, await png(out));
    manifest.push({ id: c.id, frame, history: c.history ?? null, recipe: c.recipe ?? null, still });
  }
  // Every effect's schema, for the Rust port to match key for key.
  const schema = Object.fromEntries(EFFECT_LIST.map((e) => [e.type, {
    label: e.label, temporal: !!e.temporal, carries: !!e.carries, maxHistory: e.maxHistory ?? null,
    params: Object.fromEntries(Object.entries(e.params).map(([k, d]) => [k, { ...d, visibleWhen: undefined }])),
  }]));
  const baseSchema = Object.fromEntries(Object.entries(BASE_PARAMS).map(([k, d]) => [k, { ...d, visibleWhen: undefined }]));
  // Chrome's JPEG of the fitted first source at quality 0.45, and how Chrome decodes it (for the JPEG effect).
  const [W, H] = frameSize(LONG, 'first image', sources[0]);
  const fitted = fitSources(sources, W, H, offscreenRaster)[0].canvas;
  const jpg = (await offscreenRaster.encodeJpeg(fitted, 0.45))!;
  await save('jpeg-q45.jpg', jpg);
  const bm = await offscreenRaster.decodeImage(jpg), dc = offscreenRaster.canvas(W, H);
  offscreenRaster.ctx(dc).drawImage(bm, 0, 0);
  await save('jpeg-q45-decoded.png', await png(offscreenRaster.toFrame(dc)));
  const text = JSON.stringify({ seed: SEED, longSide: LONG, cases: manifest, schema, baseSchema }, null, 1);
  await commands.writeFile(`${OUT}/manifest.json`, text);
});

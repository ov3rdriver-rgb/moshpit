// The look and glitch effects (not in the prototype): each changes the picture, is deterministic for a seed,
// keeps alpha where it should, and its GPU version (where it has one) matches the CPU within a tolerance.
import { describe, expect, test } from 'vitest';
import { offscreenRaster } from '../host/offscreen';
import { createWebglGpu } from '../host/webgl';
import { GLITCH_EFFECTS } from '../src/effects/glitch';
import { LOOK_EFFECTS } from '../src/effects/look';
import { hueMatrix } from '../src/effects/look';
import { vnoise } from '../src/effects/glitch';
import { EFFECTS, makeInstance, runChain, type Frame } from '../src';

function img(W: number, H: number): Frame {
  const data = new Uint8ClampedArray(W * H * 4);
  for (let y = 0; y < H; y++)
    for (let x = 0; x < W; x++) data.set([(x * 255) / W, (y * 255) / H, ((x ^ y) * 7) & 255, 255], (y * W + x) * 4);
  return { width: W, height: H, data };
}
const diff = (a: Frame, b: Frame) => a.data.reduce((s, v, i) => s + Math.abs(v - b.data[i]), 0) / a.data.length;
const runFx = (fx: ReturnType<typeof makeInstance>, raster = offscreenRaster, frame = 3) => runChain(img(160, 120), [fx], 4417, frame, [], raster, {});
const run = (type: string, params: Record<string, unknown> = {}, raster = offscreenRaster, frame = 3) => runFx(makeInstance(type, params), raster, frame);
const gpu = createWebglGpu();

const ALL = [...GLITCH_EFFECTS, ...LOOK_EFFECTS];
// Settings that visibly change the test picture (the defaults of a few are identities or off at frame 3).
const VISIBLE: Record<string, Record<string, unknown>> = { color: { hue: 90, sat: 2 }, strobe: { every: 1 } };

describe('look and glitch effects', () => {
  test('every one is registered with help', () => {
    for (const e of ALL) expect(EFFECTS[e.type], e.type).toBe(e);
  });

  for (const e of ALL)
    test(`${e.type} changes the picture, deterministically`, async () => {
      // The same instance twice (an instance's id seeds its randomness).
      const fx = makeInstance(e.type, VISIBLE[e.type] ?? {});
      const a = await runFx(fx), b = await runFx(fx);
      expect(a.data).toEqual(b.data);
      expect(diff(a, img(160, 120))).toBeGreaterThan(0.2);
      expect(a.width).toBe(160);
      expect(a.height).toBe(120);
    });

  test('colour: identity settings leave the picture alone; hue 360 is a full turn', async () => {
    expect(diff(await run('color'), img(160, 120))).toBeLessThan(0.6);
    const m = hueMatrix(360);
    expect(m[0]).toBeCloseTo(1, 5);
    expect(m[1]).toBeCloseTo(0, 5);
  });

  test('strobe flashes on its count only', async () => {
    const off = await run('strobe', { every: 4, hold: 1 }, offscreenRaster, 2), on = await run('strobe', { every: 4, hold: 1 }, offscreenRaster, 4);
    expect(diff(off, img(160, 120))).toBe(0);
    expect(on.data[0]).toBe(255);
  });

  test('shake and glitch re-roll with the seed index', async () => {
    const fx = makeInstance('shake');
    const a = await runFx(fx, offscreenRaster, 1), b = await runFx(fx, offscreenRaster, 1);
    expect(a.data).toEqual(b.data);
    fx.seedMode = { kind: 'everyFrame' };
    const f1 = await runChain(img(160, 120), [fx], 1, 1, [], offscreenRaster, {}), f2 = await runChain(img(160, 120), [fx], 1, 2, [], offscreenRaster, {});
    expect(diff(f1, f2)).toBeGreaterThan(0.5);
  });

  test('value noise is smooth and in range', () => {
    for (let i = 0; i < 50; i++) {
      const v = vnoise(i * 0.37, i * 0.11, 7);
      expect(v).toBeGreaterThanOrEqual(0);
      expect(v).toBeLessThanOrEqual(1);
    }
    expect(Math.abs(vnoise(3.5, 2.5, 7) - vnoise(3.51, 2.5, 7))).toBeLessThan(0.05);
  });

  test('alpha: lens with clear edges leaves the corners transparent; colour keeps alpha', async () => {
    const l = await run('lens', { amount: 0.8, edge: 'clear' });
    expect(l.data[3]).toBe(0);
    const c = await run('color', { invert: true });
    expect(c.data[3]).toBe(255);
  });
});

describe.skipIf(!gpu)('GPU versions match the CPU', () => {
  const cases: [string, Record<string, unknown>, number][] = [
    ['color', { bright: 0.1, contrast: 0.3, sat: 1.5, hue: 60 }, 1],
    ['color', { invert: true }, 0.5],
    ['solarize', { centre: 0.4, curve: 1.5 }, 1],
    ['duotone', {}, 1],
    ['dither', { cell: 3, levels: 3 }, 1],
    ['dither', { mono: false, levels: 4 }, 1],
    ['edges', { gain: 3, passthru: 0.3 }, 2],
    ['lens', { amount: 0.5 }, 3],
    ['lens', { amount: -0.4, edge: 'wrap' }, 3],
    ['splitter', { count: 6, shift: 0.15, spread: 0.3 }, 0.5],
    ['melt', { amount: 60, scale: 80 }, 3],
    ['shake', {}, 0.01],
    ['strobe', { every: 1 }, 0.01],
    ['smear', { length: 60, angle: 30 }, 3],
    ['smear', { mode: 'blur', length: 40 }, 3],
    ['blur', { size: 20 }, 6],
    ['glow', { size: 30 }, 6],
  ];
  for (const [type, params, tol] of cases)
    test(`${type} ${JSON.stringify(params)}`, async () => {
      const fx = makeInstance(type, params);
      const cpu = await runFx(fx), g = await runFx(fx, { ...offscreenRaster, gpu: gpu! });
      expect(diff(cpu, g)).toBeLessThan(tol);
    });
});

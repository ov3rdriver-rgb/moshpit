// GPU versions of effects against the CPU reference: close, not necessarily identical (DECISIONS.md, M5).
import { describe, expect, test } from 'vitest';
import { offscreenRaster } from '../host/offscreen';
import { createWebglGpu } from '../host/webgl';
import { gpuComposite, makeInstance, renderTransition, runChain, type Frame, type Transition } from '../src';

function img(W: number, H: number): Frame {
  const data = new Uint8ClampedArray(W * H * 4);
  for (let y = 0; y < H; y++)
    for (let x = 0; x < W; x++) data.set([(x * 255) / W, (y * 255) / H, ((x ^ y) * 7) & 255, 255], (y * W + x) * 4);
  return { width: W, height: H, data };
}
const gpu = createWebglGpu();
const diff = (a: Frame, b: Frame) => a.data.reduce((s, v, i) => s + Math.abs(v - b.data[i]), 0) / a.data.length;
const run = (fx: ReturnType<typeof makeInstance>, raster = offscreenRaster) => runChain(img(256, 160), [fx], 4417, 3, [], raster, {});

describe.skipIf(!gpu)('GPU effects match the CPU', () => {
  const cases: [string, Record<string, unknown>, number][] = [
    ['rgb', {}, 0.01],
    ['rgb', { rx: -40, ry: 9, bx: 33, by: -7 }, 0.01],
    ['slices', {}, 0.01],
    ['slices', { mode: 'rgb split', prob: 0.8 }, 0.01],
    ['slices', { mode: 'smear', prob: 0.8 }, 0.01],
    ['mirror', {}, 0.01],
    ['mirror', { mode: 'quad' }, 0.01],
    ['mirror', { mode: 'kaleido', seg: 7, rot: 30 }, 3],
    ['crush', { levels: 6, mono: true }, 1],
    ['crush', { block: 12 }, 4],
    ['noise', {}, 12],
    ['wave', { amount: 40, size: 60, phase: 0.3 }, 0.5],
    ['transform', { x: 0.2, y: -0.1, zoom: 1.3, rot: 20 }, 6],
    ['datamosh', {}, 0.01],
    ['datamosh', { block: 8, amount: 0.9, drift: 20, frames: 12, swirl: 0.7 }, 0.01],
  ];
  for (const [type, params, tol] of cases)
    test(`${type} ${JSON.stringify(params)}`, async () => {
      const fx = makeInstance(type, params), cpu = await run(fx), g = await run(fx, { ...offscreenRaster, gpu: gpu! });
      expect(diff(cpu, g)).toBeLessThan(tol);
    });

  test('a GPU step that reads its input (datamosh after a GPU step) matches the CPU chain', async () => {
    const chain = ['rgb', 'datamosh', 'mirror'].map((t) => makeInstance(t));
    const cpu = await runChain(img(256, 160), chain, 1, 0, [], offscreenRaster, {});
    const g = await runChain(img(256, 160), chain, 1, 0, [], { ...offscreenRaster, gpu: gpu! }, {});
    expect(diff(cpu, g)).toBeLessThan(0.05);
  });

  test('a run of GPU effects stays on the GPU and matches the CPU chain', async () => {
    const chain = ['rgb', 'mirror', 'wave'].map((t) => makeInstance(t));
    const cpu = await runChain(img(256, 160), chain, 1, 0, [], offscreenRaster, {});
    const g = await runChain(img(256, 160), chain, 1, 0, [], { ...offscreenRaster, gpu: gpu! }, {});
    expect(diff(cpu, g)).toBeLessThan(0.5);
  });
});

describe.skipIf(!gpu)('GPU track compositing matches the canvas', () => {
  const back = img(256, 160);
  const layer: Frame = { width: 256, height: 160, data: new Uint8ClampedArray(256 * 160 * 4) };
  for (let i = 0; i < layer.data.length; i += 4) layer.data.set([(i * 13) & 255, 255 - ((i >> 2) & 255), (i >> 4) & 255, i % 7 === 0 ? 90 : 255], i);
  const canvasBlend = (blend: string, opacity: number) => {
    const c = offscreenRaster.canvas(256, 160), x = offscreenRaster.ctx(c);
    x.drawImage(offscreenRaster.fromFrame(back), 0, 0);
    x.globalAlpha = opacity;
    x.globalCompositeOperation = (blend === 'normal' ? 'source-over' : blend) as GlobalCompositeOperation;
    x.drawImage(offscreenRaster.fromFrame(layer), 0, 0);
    return offscreenRaster.toFrame(c);
  };
  for (const [blend, opacity, tol] of [['normal', 1, 1], ['normal', 0.4, 2], ['screen', 1, 2], ['multiply', 0.7, 2], ['difference', 1, 2], ['exclusion', 1, 2], ['overlay', 1, 2.5], ['hard-light', 1, 2.5], ['lighter', 1, 2], ['hue', 1, 3], ['color-dodge', 1, 3]] as [string, number, number][])
    test(`${blend} at ${opacity}`, () => {
      const g = gpuComposite(gpu!, back, layer, blend as never, opacity);
      expect(diff(canvasBlend(blend, opacity), g)).toBeLessThan(tol);
    });
});

describe.skipIf(!gpu)('GPU transitions match the CPU', () => {
  const a = img(256, 160);
  const b: Frame = { width: 256, height: 160, data: new Uint8ClampedArray(256 * 160 * 4) };
  for (let i = 0; i < b.data.length; i += 4) b.data.set([255 - ((i >> 2) & 255), (i * 13) & 255, (i >> 4) & 255, i % 5 === 0 ? 40 : 255], i);
  const cases: [Transition, number][] = [
    [{ type: 'dissolve', length: 10 }, 0], [{ type: 'dissolve', length: 10 }, 4], [{ type: 'dissolve', length: 10 }, 9],
    [{ type: 'wipe', length: 12 }, 3], [{ type: 'wipe', length: 12, dir: 'left' }, 6], [{ type: 'wipe', length: 12, dir: 'down' }, 1], [{ type: 'wipe', length: 12, dir: 'up' }, 10],
  ];
  for (const [tr, i] of cases)
    test(`${tr.type} ${tr.dir ?? ''} at ${i}/${tr.length}`, () => {
      const cpu = renderTransition(tr, a, b, null, null, i, 1)!, g = renderTransition(tr, a, b, null, null, i, 1, gpu!)!;
      expect(diff(cpu, g)).toBeLessThan(0.6);
    });
});

test('WebGL2 is available to the engine tests', () => {
  // Headless Chromium has a software WebGL2; if this fails, the GPU tests above were skipped.
  expect(gpu).not.toBeNull();
});

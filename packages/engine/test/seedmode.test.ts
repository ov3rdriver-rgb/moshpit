import { describe, expect, test } from 'vitest';
import { offscreenRaster } from '../host/offscreen';
import { defaultStill, makeInstance, renderStill, seedIndexFor, type Frame, type SeedMode, type Still } from '../src';

function source(): Frame {
  const W = 96, H = 64, data = new Uint8ClampedArray(W * H * 4);
  for (let i = 0; i < W * H; i++) data.set([(i * 7) % 255, (i * 3) % 255, (i % W) * 2, 255], i * 4);
  return { width: W, height: H, data };
}

const still = (mode: SeedMode): Still => {
  const fx = makeInstance('noise', { grain: 0.5 });
  fx.seedMode = mode;
  return { ...defaultStill(), longSide: 96, clip: { ...defaultStill().clip, chain: [fx] } };
};
const at = async (s: Still, frame: number) => (await renderStill(s, [source()], offscreenRaster, 96, frame)).frame.data;

describe('seed modes', () => {
  test('seed index per mode', () => {
    expect([0, 1, 7].map((f) => seedIndexFor({ kind: 'fixed' }, f))).toEqual([0, 0, 0]);
    expect([0, 1, 7].map((f) => seedIndexFor({ kind: 'everyFrame' }, f))).toEqual([0, 1, 7]);
    expect([0, 3, 4, 7, 8].map((f) => seedIndexFor({ kind: 'everyN', n: 4 }, f))).toEqual([0, 0, 1, 1, 2]);
    expect(seedIndexFor(undefined, 9)).toBe(0);
  });

  test('fixed holds one look; every frame re-rolls; every N holds for N frames', async () => {
    const fixed = still({ kind: 'fixed' });
    expect(await at(fixed, 5)).toEqual(await at(fixed, 0));
    const every = still({ kind: 'everyFrame' });
    expect(await at(every, 1)).not.toEqual(await at(every, 2));
    const n = still({ kind: 'everyN', n: 3 });
    expect(await at(n, 3)).toEqual(await at(n, 5));
    expect(await at(n, 5)).not.toEqual(await at(n, 6));
  });

  test('the same frame gives the same pixels', async () => {
    const s = still({ kind: 'everyFrame' });
    expect(await at(s, 42)).toEqual(await at(s, 42));
  });
});

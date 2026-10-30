// The Track effect: finds a colour blob (or a face through the host), then holds it still, centres it, punches
// in, marks it, and pins a source to it. Stateless per frame.
import { describe, expect, test } from 'vitest';
import { offscreenRaster } from '../host/offscreen';
import { findBlob } from '../src/effects/track';
import { makeInstance, runChain, type Frame, type Source } from '../src';

/** 160×120, dark grey, with a red 20×16 block whose centre is (100, 40). */
function scene(): Frame {
  const W = 160, H = 120, data = new Uint8ClampedArray(W * H * 4);
  for (let i = 0; i < W * H; i++) data.set([40, 40, 48, 255], i * 4);
  for (let y = 32; y < 48; y++) for (let x = 90; x < 110; x++) data.set([230, 30, 30, 255], (y * W + x) * 4);
  return { width: W, height: H, data };
}
const px = (f: Frame, x: number, y: number) => [...f.data.subarray((y * f.width + x) * 4, (y * f.width + x) * 4 + 3)];
const isRed = (c: number[]) => c[0] > 180 && c[1] < 80;
const run = (params: Record<string, unknown>, sources: Source[] = []) => runChain(scene(), [makeInstance('track', { what: 'colour', target: '#ff2020', ...params })], 1, 0, sources, offscreenRaster, {});

describe('track', () => {
  test('finds the red blob', () => {
    const b = findBlob(scene(), 'colour', '#ff2020', 22)!;
    expect(Math.abs(b.x - 100)).toBeLessThan(3);
    expect(Math.abs(b.y - 40)).toBeLessThan(3);
    expect(findBlob(scene(), 'colour', '#2020ff', 22)).toBeNull();
  });

  test('hold still moves the blob to the anchor; centre puts it in the middle', async () => {
    const held = await run({ x: 0.25, y: 0.75, action: 'hold still' });
    expect(isRed(px(held, 40, 90))).toBe(true);
    expect(isRed(px(held, 100, 40))).toBe(false);
    const centred = await run({ action: 'centre' });
    expect(isRed(px(centred, 80, 60))).toBe(true);
  });

  test('zoom in and mark change the picture around the blob; nothing found leaves it alone', async () => {
    const z = await run({ action: 'zoom in', zoom: 3 });
    expect(isRed(px(z, 100, 40))).toBe(true);
    expect(isRed(px(z, 100 + 25, 40))).toBe(true); // the block grew
    const m = await run({ action: 'mark' });
    // A ring around it: some pixel straight below the centre, just outside the block, is no longer background.
    expect([8, 9, 10, 11, 12, 13, 14].some((dy) => JSON.stringify(px(m, 100, 40 + dy)) !== JSON.stringify([40, 40, 48]))).toBe(true);
    const none = await run({ target: '#2020ff', action: 'hold still' });
    expect(none.data).toEqual(scene().data);
  });

  test('pins a source to the tracked point', async () => {
    const W = 16, H = 8, sticker: Frame = { width: W, height: H, data: new Uint8ClampedArray(W * H * 4) };
    for (let i = 0; i < W * H; i++) sticker.data.set([20, 240, 20, 255], i * 4);
    const sources: Source[] = [{ frame: scene(), canvas: offscreenRaster.fromFrame(scene()) }, { frame: sticker, canvas: offscreenRaster.fromFrame(sticker) }];
    const out = await run({ action: 'nothing', pinOn: true, pin: 1, pinSize: 0.25 }, sources);
    const c = px(out, 100, 40);
    expect(c[1]).toBeGreaterThan(200);
    expect(c[0]).toBeLessThan(80);
  });
});

// Carrying effects (Feedback, Datamosh bleed) continue from their own last output when a worker has it, replaying
// only the frames since; cold, they replay their window. cachedStill is how a host asks the stage cache for that output.
import { describe, expect, it } from 'vitest';
import { offscreenRaster } from '../host/offscreen';
import { feedback } from '../src/effects/motion';
import { BASE_PARAMS, cachedStill, makeFrame, makeInstance, renderStill, resolveParams, StageCache, stageKey, type EffectContext, type Frame, type Still } from '../src';

const solid = (v: number, w = 64, h = 48) => {
  const f = makeFrame(w, h);
  f.data.fill(v);
  for (let i = 3; i < f.data.length; i += 4) f.data[i] = 255;
  return f;
};
const mean = (f: Frame) => {
  let s = 0;
  for (let i = 0; i < f.data.length; i += 4) s += f.data[i];
  return s / (f.data.length / 4);
};
const ctx = (previous?: EffectContext['previous']): EffectContext => ({
  rng: () => 0.5, k: 1, sources: [], raster: offscreenRaster, frame: 10, history: async () => solid(0), previous, note() {},
});

describe('carrying effects', () => {
  it('Feedback continues from its last output when one is cached, else replays its window', async () => {
    const p = resolveParams(feedback.params, { frames: 4, amount: 0.8, zoom: 0 });
    // Cold: a window of black inputs gives black.
    expect(mean(await feedback.run(solid(0), p, ctx()))).toBe(0);
    // The previous output (white) carries on under the black input at `amount`.
    const warm = await feedback.run(solid(0), p, ctx(async (n) => (n === 1 ? solid(255) : null)));
    expect(mean(warm)).toBeGreaterThan(190);
    // Two frames back: the missed frame is replayed in between, so the trail has faded twice.
    const gap = await feedback.run(solid(0), p, ctx(async (n) => (n === 2 ? solid(255) : null)));
    expect(mean(gap)).toBeLessThan(mean(warm));
    expect(mean(gap)).toBeGreaterThan(120);
  });

  it('cachedStill finds a rendered frame in the stage cache and nothing else', async () => {
    const cache = new StageCache(64 * 1024 ** 2);
    const still: Still = { version: 1, seed: 1, longSide: 64, aspect: '4:3', background: 'transparent', clip: { base: resolveParams(BASE_PARAMS, { mode: 'single' }), chain: [makeInstance('feedback')] } };
    const cc = { cache, key: stageKey('t', 'src'), temporalSig: 'sig' };
    expect(cachedStill(still, [solid(128)], 64, 0, cc)).toBeNull();
    const r = await renderStill(still, [solid(128)], offscreenRaster, 64, 0, undefined, cc);
    expect(cachedStill(still, [solid(128)], 64, 0, cc)?.data).toEqual(r.frame.data);
    // Another frame of a temporal step: not rendered, so not found (nothing is rendered to answer).
    expect(cachedStill(still, [solid(128)], 64, 1, cc)).toBeNull();
  });
});

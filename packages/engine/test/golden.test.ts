import { describe, expect, test } from 'vitest';
import { offscreenRaster } from '../host/offscreen';
import { applyRecipe, importPresetV1, renderStill } from '../src';
import manifest from './goldens/manifest.json';
import { compare, loadPng } from './image';

// Acceptance thresholds from docs/ROADMAP.md (M0).
const MAX_DELTA = 1.5, MIN_SSIM = 0.97;
/** Intentional deviations, each listed in docs/DECISIONS.md. */
const KNOWN: Record<string, { delta?: number; ssim?: number; why: string }> = {};

const urls = import.meta.glob('./goldens/**/*.png', { query: '?url', import: 'default', eager: true }) as Record<string, string>;
const sources = Promise.all([0, 1, 2].map((i) => loadPng(urls[`./goldens/sources/src${i}.png`])));

describe('golden parity with prototype', () => {
  for (const c of manifest.cases as { id: string; preset: unknown; recipe?: string }[]) {
    test(c.id, async () => {
      let still = importPresetV1(c.preset);
      if (c.recipe) still = { ...applyRecipe(still, c.recipe), seed: manifest.seed };
      const { frame } = await renderStill(still, await sources, offscreenRaster, manifest.longSide);
      const r = compare(frame, await loadPng(urls[`./goldens/${c.id}.png`]));
      console.log(`${c.id.padEnd(30)} delta ${r.delta.toFixed(3).padStart(7)}  ssim ${r.ssim.toFixed(4)}`);
      const k = KNOWN[c.id];
      expect(r.delta).toBeLessThan(k?.delta ?? MAX_DELTA);
      expect(r.ssim).toBeGreaterThan(k?.ssim ?? MIN_SSIM);
    });
  }
});

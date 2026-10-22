// M0 bench: still render times against the ARCHITECTURE.md budget
// ("image editing at 1024px with the prototype's default chain: under 120 ms per change").
import { test } from 'vitest';
import { offscreenRaster } from '../host/offscreen';
import { EFFECTS, importPresetV1, renderStill } from '../src';
import { loadPng } from '../test/image';

const urls = import.meta.glob('../test/goldens/sources/*.png', { query: '?url', import: 'default', eager: true }) as Record<string, string>;
const DEFAULT_CHAIN = ['face', 'datamosh', 'jpeg', 'pixelsort', 'rgb', 'noise'];

test('bench', async () => {
  const srcs = await Promise.all(Object.values(urls).map(loadPng));
  const time = async (label: string, chain: string[], runs = 5) => {
    const still = importPresetV1({ app: 'moshpit', v: 1, seed: 4417, size: 1024, stack: chain.map((type) => ({ type })) });
    await renderStill(still, srcs, offscreenRaster);
    const t: number[] = [];
    for (let i = 0; i < runs; i++) { const t0 = performance.now(); await renderStill(still, srcs, offscreenRaster); t.push(performance.now() - t0); }
    t.sort((a, b) => a - b);
    console.log(`${label.padEnd(26)} median ${t[runs >> 1].toFixed(1).padStart(7)} ms`);
  };
  await time('default chain @1024', DEFAULT_CHAIN);
  for (const type of Object.keys(EFFECTS)) await time(`  ${type}`, [type], 3);
}, 300_000);

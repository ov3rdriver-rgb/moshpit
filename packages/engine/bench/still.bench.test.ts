// M0 bench: still render times against the ARCHITECTURE.md budget
// ("image editing at 1024px with the prototype's default chain: under 120 ms per change").
import { test } from 'vitest';
import { offscreenRaster } from '../host/offscreen';
import { createWebglGpu } from '../host/webgl';
import { defaultLfo, EFFECTS, importPresetV1, makeInstance, renderComp, renderStill, StageCache, type Frame, type Timeline } from '../src';
import { loadPng } from '../test/image';

const urls = import.meta.glob('../test/goldens/sources/*.png', { query: '?url', import: 'default', eager: true }) as Record<string, string>;
const DEFAULT_CHAIN = ['face', 'datamosh', 'jpeg', 'pixelsort', 'rgb', 'noise'];
const GPU_CHAIN = ['rgb', 'slices', 'mirror', 'crush', 'noise'];
const still0 = importPresetV1({ app: 'moshpit', v: 1, stack: [] });

test('bench', async () => {
  const srcs = await Promise.all(Object.values(urls).map(loadPng));
  const gpuRaster = { ...offscreenRaster, gpu: createWebglGpu() ?? undefined };
  const time = async (label: string, chain: string[], runs = 5, size = 1024, raster = offscreenRaster) => {
    const still = importPresetV1({ app: 'moshpit', v: 1, seed: 4417, size: 1024, stack: chain.map((type) => ({ type })) });
    await renderStill(still, srcs, raster, size);
    const t: number[] = [];
    for (let i = 0; i < runs; i++) { const t0 = performance.now(); await renderStill(still, srcs, raster, size); t.push(performance.now() - t0); }
    t.sort((a, b) => a - b);
    console.log(`${label.padEnd(26)} median ${t[runs >> 1].toFixed(1).padStart(7)} ms`);
  };
  {
    const gl = new OffscreenCanvas(1, 1).getContext('webgl2'), ext = gl?.getExtension('WEBGL_debug_renderer_info');
    console.log(`WebGL renderer: ${gl && ext ? gl.getParameter(ext.UNMASKED_RENDERER_WEBGL) : 'none'}`);
  }
  await time('empty chain @1024 (fit + mix)', []);
  await time('empty chain @1920 (fit + mix)', [], 3, 1920);
  await time('default chain @1024', DEFAULT_CHAIN);
  // Editing: change the last effect's setting with a warm stage cache (only that step re-runs).
  {
    const still = importPresetV1({ app: 'moshpit', v: 1, seed: 4417, size: 1024, stack: DEFAULT_CHAIN.map((type) => ({ type })) });
    const cache = { cache: new StageCache(512e6), key: 'bench' };
    await renderStill(still, srcs, offscreenRaster, 1024, 0, undefined, cache);
    const t: number[] = [];
    for (let i = 0; i < 5; i++) {
      still.clip.chain[5].params.grain = 0.1 + i * 0.05;
      const t0 = performance.now();
      await renderStill(still, srcs, offscreenRaster, 1024, 0, undefined, cache);
      t.push(performance.now() - t0);
    }
    t.sort((a, b) => a - b);
    console.log(`${'edit last effect, cached'.padEnd(26)} median ${t[2].toFixed(1).padStart(7)} ms`);
  }
  await time('default chain @1920', DEFAULT_CHAIN, 3, 1920);
  await time('GPU-suitable chain @1024', GPU_CHAIN);
  await time('GPU-suitable chain @1920', GPU_CHAIN, 3, 1920);
  if (gpuRaster.gpu) {
    await time('default chain @1024, GPU', DEFAULT_CHAIN, 5, 1024, gpuRaster);
    await time('default chain @1920, GPU', DEFAULT_CHAIN, 3, 1920, gpuRaster);
    await time('GPU chain @1024, GPU', GPU_CHAIN, 5, 1024, gpuRaster);
    await time('GPU chain @1920, GPU', GPU_CHAIN, 3, 1920, gpuRaster);
  }
  // Playback of an animated still through a temporal effect: consecutive frames, as one worker renders them.
  for (const type of ['feedback', 'bleed']) {
    const tf = makeInstance('transform');
    tf.anim = { x: { ...defaultLfo(), shape: 'saw' } };
    const t: Timeline = {
      media: [{ id: 'm', name: 'm', hash: 'm', width: srcs[0].width, height: srcs[0].height, origin: 'file' }],
      comps: [{ id: 'c', name: 'c', fps: 30, frames: 60, longSide: 960, aspect: '16:9', background: 'transparent', seed: 1, finalChain: [], audio: [], automation: [],
        tracks: [{ id: 't', name: 't', blend: 'normal', opacity: 1, mute: false, solo: false,
          clips: [{ id: 'k', kind: 'media', start: 0, length: 60, sources: [{ media: 'm' }], base: still0.clip.base, chain: [tf, makeInstance(type, { frames: 8 })] }] }] }],
      tempo: { bpm: 120, offset: 0, beatsPerBar: 4 }, markers: [], patterns: {},
    };
    const provider = { image: async () => srcs[0] as Frame, video: () => undefined, cache: new StageCache(512e6) };
    const ts: number[] = [];
    for (let f = 10; f < 16; f++) { const t0 = performance.now(); await renderComp(t, 'c', f, offscreenRaster, provider); ts.push(performance.now() - t0); }
    ts.sort((a, b) => a - b);
    console.log(`${(type + ' playback @960, mem 8').padEnd(26)} median ${ts[ts.length >> 1].toFixed(1).padStart(7)} ms/frame`);
  }
  for (const type of Object.keys(EFFECTS)) await time(`  ${type}`, [type], 3);
}, 300_000);

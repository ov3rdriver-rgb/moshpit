// Engine worker: decodes media once, renders stills off the UI thread.
import { drawGenerator, flatten, makeSampler, renderComp, StageCache, trace, type Ctx2D, type FeatureData, type Frame, type MediaItem } from '@moshpit/engine';
import { offscreenRaster } from '@moshpit/engine/host-offscreen';
import { createWebglGpu } from '@moshpit/engine/host-webgl';
import { createMediapipeVision } from '@moshpit/engine/host-vision';
import type { FromWorker, RenderRequest, ToWorker } from './protocol';

const scope = self as unknown as {
  onmessage: ((e: MessageEvent<ToWorker>) => void) | null;
  postMessage(m: FromWorker, transfer?: Transferable[]): void;
};

const media = new Map<string, ArrayBuffer>();
const analyses = new Map<string, FeatureData>();
/** Decoded frames by `hash@cap`, least recently used first. */
const frames = new Map<string, Frame>();
const FRAME_CACHE = 12;
/** The canvas host, plus the GPU when WebGL2 is available (per-pixel effects then run as shaders) and vision. */
// Vision models (face mesh, segmentation) load from the app's model files on first use.
const raster = { ...offscreenRaster, gpu: createWebglGpu() ?? undefined, vision: createMediapipeVision('moshpit-media://models') };
/** Stages asked of the pool ('need'), by request id, resolved by its 'stage' answer. */
const needs = new Map<number, (f: Frame | null) => void>();
let needId = 0;
function needStage(key: string): Promise<Frame | null> {
  const id = ++needId;
  return new Promise((res) => {
    needs.set(id, res);
    scope.postMessage({ t: 'need', id, key });
  });
}

/** Render stages kept between jobs (sized by the pool's 'config' message). */
const stages = new StageCache(256 * 1024 ** 2);

async function decode(m: MediaItem, cap: number): Promise<Frame> {
  const key = `${m.hash}@${cap}`,
    hit = frames.get(key);
  if (hit) {
    frames.delete(key);
    frames.set(key, hit);
    return hit;
  }
  let c: OffscreenCanvas, x: OffscreenCanvasRenderingContext2D;
  if (m.generator) {
    // A generator is drawn, not decoded: straight at the capped size, so text stays sharp at every preview size.
    const sc = Math.min(1, cap / Math.max(m.width, m.height));
    c = new OffscreenCanvas(Math.max(1, Math.round(m.width * sc)), Math.max(1, Math.round(m.height * sc)));
    x = c.getContext('2d', { willReadFrequently: true })!;
    drawGenerator(x as unknown as Ctx2D, c.width, c.height, m.generator);
  } else {
    const bytes = media.get(m.hash);
    if (!bytes) throw new Error(`Media ${m.hash.slice(0, 8)} is not loaded.`);
    const bm = await createImageBitmap(new Blob([bytes]));
    const sc = Math.min(1, cap / Math.max(bm.width, bm.height));
    c = new OffscreenCanvas(Math.round(bm.width * sc), Math.round(bm.height * sc));
    x = c.getContext('2d', { willReadFrequently: true })!;
    x.drawImage(bm, 0, 0, c.width, c.height);
    bm.close();
  }
  const d = x.getImageData(0, 0, c.width, c.height),
    f = { width: d.width, height: d.height, data: d.data };
  frames.set(key, f);
  while (frames.size > FRAME_CACHE) frames.delete(frames.keys().next().value!);
  return f;
}

async function render(req: RenderRequest) {
  const t0 = performance.now(), h0 = stages.hits, m0 = stages.misses;
  const videos = new Map(Object.entries(req.videos).map(([k, v]) => [k, { width: v.width, height: v.height, data: new Uint8ClampedArray(v.data) }]));
  trace.times = {};
  const { frame, notes } = await renderComp(req.timeline, req.comp, req.frame, raster, {
    image: (m) => decode(m, req.sourceCap),
    video: (key) => videos.get(key),
    features: makeSampler(req.timeline.comps, req.timeline.media, (h) => analyses.get(h), req.live),
    cache: stages,
    cacheTag: String(req.sourceCap),
    ...(req.shareHistory
      ? {
          // Shared the moment it exists: a later frame may be waiting on it, mid-render, on another worker.
          share: (key, img, kind, note) => {
            const data = img.data.slice().buffer;
            scope.postMessage({ t: 'share', seed: { key, kind, width: img.width, height: img.height, data, note } }, [data]);
          },
          fetchStage: (key) => needStage(key),
        }
      : {}),
  }, req.longSide, 0, { prerender: !!req.prerender, onlyTrack: req.onlyTrack });
  const bg = req.timeline.comps.find((c) => c.id === req.comp)?.background ?? 'transparent';
  const tf = performance.now();
  const out = req.flatten ? flatten(frame, bg) : frame;
  if (trace.times) Object.assign(trace.times, { _flatten: performance.now() - tf, _total: performance.now() - t0 });
  let data: ArrayBuffer;
  if (req.png) {
    const c = offscreenRaster.fromFrame(out) as unknown as OffscreenCanvas;
    data = await (await c.convertToBlob({ type: 'image/png' })).arrayBuffer();
  } else {
    // A copy: the frame may live on in the stage cache, so its buffer can't be handed over.
    data = out.data.slice().buffer;
  }
  const times = trace.times;
  trace.times = null;
  return { width: out.width, height: out.height, data, notes, times, ms: performance.now() - t0, cache: { hits: stages.hits - h0, misses: stages.misses - m0 } };
}

scope.onmessage = async (e) => {
  const m = e.data;
  if (m.t === 'media') {
    media.set(m.hash, m.bytes);
    return;
  }
  if (m.t === 'stage') {
    const res = needs.get(m.id);
    needs.delete(m.id);
    res?.(m.seed ? { width: m.seed.width, height: m.seed.height, data: new Uint8ClampedArray(m.seed.data) } : null);
    return;
  }
  if (m.t === 'config') {
    stages.maxBytes = m.cacheBytes;
    return;
  }
  if (m.t === 'analysis') {
    analyses.set(m.hash, m.data);
    return;
  }
  try {
    const r = await render(m.req);
    scope.postMessage({ t: 'done', id: m.id, ...r }, [r.data]);
  } catch (err) {
    scope.postMessage({ t: 'error', id: m.id, message: err instanceof Error ? err.message : String(err) });
  }
};

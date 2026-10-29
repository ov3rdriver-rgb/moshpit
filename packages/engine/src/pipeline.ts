import { baseMix, BASE_PARAMS, fitIsCover, type FitParams } from './basemix';
import { seedIndexFor, type EffectInstance, type Still } from './model';
import { resolveParams } from './params';
import { EFFECTS } from './registry';
import { baseMixRng, instanceRng } from './rng';
import { stageKey, type StageCache } from './cache';
import type { Frame, GpuImage, Raster, Source } from './types';
import { cloneFrame, makeFrame } from './util';

export function frameSize(longSide: number, aspect: string, first?: Frame): [number, number] {
  let ar: number;
  if (aspect === 'first image') ar = first ? first.width / first.height : 4 / 3;
  else { const [a, b] = aspect.split(':').map(Number); ar = a / b; }
  return ar >= 1 ? [longSide, Math.max(8, Math.round(longSide / ar))] : [Math.max(8, Math.round(longSide * ar)), longSide];
}

const COVER: FitParams = { fit: 'cover', px: 0, py: 0, scale: 1, turn: 0 };

/**
 * The placed rectangle of a sw×sh source in a W×H frame under a fit: centre, size and rotation (radians).
 * cover fills the frame (cropping), contain shows all of it (letterboxing), stretch ignores the aspect.
 */
export function fitRect(sw: number, sh: number, W: number, H: number, f: FitParams) {
  const sc = f.fit === 'cover' ? Math.max(W / sw, H / sh) : f.fit === 'contain' ? Math.min(W / sw, H / sh) : 0;
  const w = (sc ? sw * sc : W) * f.scale, h = (sc ? sh * sc : H) * f.scale;
  return { cx: W / 2 + f.px * W, cy: H / 2 + f.py * H, w, h, rot: (f.turn * Math.PI) / 180 };
}

/** Fit each source to W×H: a centre-crop "cover" by default, or placed by the clip's fit params. */
export function fitSources(frames: Frame[], W: number, H: number, raster: Raster, fit: FitParams = COVER): Source[] {
  const plain = fitIsCover(fit);
  return frames.map((f) => {
    // Already the frame's size (video decoded to fit, a nested comp): no scaling pass, and the pixels stay exact.
    if (plain && f.width === W && f.height === H) return { canvas: raster.fromFrame(f), frame: f };
    const c = raster.canvas(W, H), x = raster.ctx(c);
    if (plain) {
      const sc = Math.max(W / f.width, H / f.height), cw = W / sc, ch = H / sc;
      x.drawImage(raster.fromFrame(f), (f.width - cw) / 2, (f.height - ch) / 2, cw, ch, 0, 0, W, H);
    } else {
      const r = fitRect(f.width, f.height, W, H, fit);
      x.translate(r.cx, r.cy);
      x.rotate(r.rot);
      x.drawImage(raster.fromFrame(f), -r.w / 2, -r.h / 2, r.w, r.h);
    }
    return { canvas: c, frame: raster.toFrame(c) };
  });
}

export interface RenderResult {
  frame: Frame;
  notes: Record<string, string>;
}

/**
 * Render one frame: fit sources, base mix, then the effect chain. `frame` is the comp frame index;
 * it only matters to instances whose seed mode re-rolls over time (a still is frame 0).
 */
export async function renderStill(
  still: Still, sourceFrames: Frame[], raster: Raster, longSide = still.longSide, frame = 0, history?: ChainHistory, cache?: ChainCache, previous?: ChainPrevious,
): Promise<RenderResult> {
  const [W, H] = frameSize(longSide, still.aspect, sourceFrames[0]);
  const k = Math.max(W, H) / 1024, notes: Record<string, string> = {};
  // The fitted sources are a stage (keyed by the sources' identity and size), and the base mix another on top
  // (seed and base params): automating the mix re-mixes, but never refits the sources.
  const base = resolveParams(BASE_PARAMS, still.clip.base);
  const fitKey = cache && stageKey(cache.key, 'fit', W, H, base.fit, base.px, base.py, base.scale, base.turn);
  const mixKey = cache && stageKey(cache.key, W, H, still.seed, base);
  let mixed = mixKey ? cache!.cache.get<{ sources: Source[]; img: Frame }>(mixKey) : undefined;
  // A temporal step's input may already exist: rendered here, or by another worker (a host's pre-render of this
  // frame's chain up to the temporal step). Then the mix and the steps before it are skipped.
  if (!mixed && mixKey) {
    const chain = still.clip.chain, ti = chain.findIndex((fx) => fx.on && EFFECTS[fx.type]?.temporal);
    if (ti >= 0) {
      const keys = chainKeys({ ...cache!, key: mixKey }, chain, frame), inputKey = ti ? keys[ti - 1] : mixKey, kind = ti ? 'step' : 'mix';
      let hit = cache!.cache.get<{ img: Frame }>(inputKey)?.img;
      if (!hit && cache!.fetch) {
        const got = await cache!.fetch(inputKey);
        if (trace.times) trace.times[got ? '_inputHit' : '_inputMiss'] = (trace.times[got ? '_inputHit' : '_inputMiss'] ?? 0) + 1;
        if (got) {
          cache!.cache.set(inputKey, kind === 'mix' ? { sources: [], img: got } : { img: got }, got.data.length);
          hit = got;
        }
      }
      if (hit) mixed = { sources: cache!.cache.get<{ sources: Source[] }>(fitKey!)?.sources ?? [], img: hit };
    }
  }
  if (!mixed) {
    const t0 = trace.times ? now() : 0;
    let fitted = fitKey ? cache!.cache.get<{ sources: Source[] }>(fitKey) : undefined;
    if (!fitted) {
      fitted = { sources: fitSources(sourceFrames, W, H, raster, base) };
      if (fitKey) cache!.cache.set(fitKey, fitted, fitted.sources.reduce((n, s) => n + s.frame.data.length * 2, 1));
    }
    const sources = fitted.sources;
    const img = !sources.length
      ? makeFrame(W, H)
      : base.mode === 'single'
        ? sources[((Math.round(Number(base.a)) % sources.length) + sources.length) % sources.length].frame
        : baseMix(sources, W, H, baseMixRng(still.seed), base, k, raster);
    mixed = { sources, img };
    if (mixKey) cache!.cache.set(mixKey, mixed, img.data.length);
    if (trace.times) trace.times['_mix'] = (trace.times['_mix'] ?? 0) + now() - t0;
  }
  const chainCache = mixKey ? { ...cache!, key: mixKey } : undefined;
  return { frame: await runChain(mixed.img, still.clip.chain, still.seed, frame, mixed.sources, raster, notes, history, chainCache, previous), notes };
}

/**
 * Stage caching for a chain: the cache, the key of the chain's input, and (for temporal effects, whose output
 * depends on earlier frames) a signature of everything those earlier frames depend on.
 */
export interface ChainCache {
  cache: StageCache;
  key: string;
  temporalSig?: string;
  /** Receives the stages temporal effects read back later (see SourceProvider.share). */
  share?(key: string, img: Frame, kind: 'mix' | 'step', note?: string): void;
  /** A stage another worker may have (see SourceProvider.fetchStage). */
  fetch?(key: string): Promise<Frame | null>;
}

/** Where temporal effects get earlier frames: the input of chain step `index`, `n` frames back. */
export type ChainHistory = (index: number, n: number) => Promise<Frame | null>;
/** The output of chain step `index`, `n` frames back, only if it's already in a stage cache (else null). */
export type ChainPrevious = (index: number, n: number) => Promise<Frame | null>;

/** The stage key after each step of a chain (an off or unknown step keeps its input's key). */
function chainKeys(cache: ChainCache, chain: EffectInstance[], frame: number) {
  const keys: string[] = [];
  let key = cache.key;
  for (const fx of chain) {
    const def = EFFECTS[fx.type];
    key = !fx.on || !def ? key : stageKey(key, fx.type, fx.seedKey ?? fx.id, fx.params, seedIndexFor(fx.seedMode, frame), def.temporal ? [frame, cache.temporalSig] : null);
    keys.push(key);
  }
  return keys;
}

/** The stage key of a still's chain output (the mix when the chain is empty), and which kind of stage it is. */
export function stillKey(still: Still, sourceFrames: Frame[], longSide: number, frame: number, cache: ChainCache): { key: string; kind: 'mix' | 'step' } {
  const [W, H] = frameSize(longSide, still.aspect, sourceFrames[0]);
  const base = resolveParams(BASE_PARAMS, still.clip.base);
  const mixKey = stageKey(cache.key, W, H, still.seed, base);
  const chain = still.clip.chain;
  if (!chain.length) return { key: mixKey, kind: 'mix' };
  const keys = chainKeys({ ...cache, key: mixKey }, chain, frame);
  return { key: keys[keys.length - 1], kind: 'step' };
}

/** A still's chain output as already cached (every step a hit), or null. Nothing is rendered. */
export function cachedStill(still: Still, sourceFrames: Frame[], longSide: number, frame: number, cache: ChainCache): Frame | null {
  const { key } = stillKey(still, sourceFrames, longSide, frame, cache);
  return cache.cache.get<{ img: Frame }>(key)?.img ?? null;
}

/**
 * A timing trace: while `times` is set, runChain adds each step's milliseconds to it (by effect instance id).
 * A host sets it around one render (a worker renders one job at a time) and shows the numbers in its UI.
 */
export const trace: { times: Record<string, number> | null } = { times: null };
/** A clock for the trace: performance.now() where there is one (workers, Node), else Date.now(). */
export const now = () => (globalThis as { performance?: { now(): number } }).performance?.now() ?? Date.now();

/** Run an effect chain over a frame. `frame` is the frame index seed modes count from. */
export async function runChain(
  img: Frame, chain: EffectInstance[], seed: number, frame: number, sources: Source[], raster: Raster, notes: Record<string, string>,
  history?: ChainHistory, cache?: ChainCache, previous?: ChainPrevious,
): Promise<Frame> {
  const k = Math.max(img.width, img.height) / 1024;
  // Each step's key chains its input's key with the step's type, params and seed index (and, for temporal
  // effects, the frame and what history depends on). Start after the last step already cached.
  const keys: string[] = cache ? chainKeys(cache, chain, frame) : [];
  let start = 0;
  if (cache) {
    for (let i = chain.length - 1; i >= 0; i--) {
      const hit = cache.cache.get<{ img: Frame; note?: string }>(keys[i]);
      if (hit) {
        img = hit.img;
        start = i + 1;
        break;
      }
    }
    // Notes from cached steps: whatever each one said when it ran.
    for (let i = 0; i < start; i++) {
      const fx = chain[i], n = fx.on && EFFECTS[fx.type] ? cache.cache.get<{ note?: string }>(keys[i])?.note : undefined;
      if (n) notes[fx.id] = n;
    }
  }
  const gpu = raster.gpu;
  let tex: GpuImage | null = null;
  /** Whether `img` still holds the pixels of `tex` (no GPU step has run since it was uploaded). */
  let imgCurrent = true;
  const settle = () => {
    if (!tex) return;
    if (!imgCurrent) img = gpu!.download(tex);
    gpu!.release(tex);
    tex = null;
    imgCurrent = true;
  };
  let last = -1;
  chain.forEach((fx, i) => { if (fx.on && EFFECTS[fx.type]) last = i; });
  for (const [i, fx] of chain.entries()) {
    const def = EFFECTS[fx.type];
    if (i < start || !fx.on || !def) continue;
    const ctx = {
      rng: instanceRng(seed, fx.seedKey ?? fx.id, seedIndexFor(fx.seedMode, frame)),
      k, sources, raster, frame,
      ...(def.temporal && history ? { history: (n: number) => history(i, n) } : {}),
      ...(def.temporal && previous ? { previous: (n: number) => previous(i, n) } : {}),
      note: (m: string) => { notes[fx.id] = m; },
    };
    const params = resolveParams(def.params, fx.params);
    // A temporal step's input is read back by later frames: share it (the mix when it's the first step).
    if (def.temporal && cache?.share) {
      settle();
      if (i === 0) cache.share(cache.key, img, 'mix');
      else cache.share(keys[i - 1], img, 'step', notes[chain[i - 1].id]);
    }
    const t0 = trace.times ? now() : 0;
    const timed = () => {
      if (trace.times) trace.times[fx.id] = (trace.times[fx.id] ?? 0) + now() - t0;
    };
    // GPU effects run back to back on the GPU; the image only comes back for a CPU effect or the end.
    if (gpu && def.gpu && !def.temporal) {
      if (!tex) {
        tex = gpu.upload(img);
        imgCurrent = true;
      }
      if (def.gpu.needsInput && !imgCurrent) {
        img = gpu.download(tex);
        imgCurrent = true;
      }
      const { uniforms, data } = def.gpu.setup(params, ctx, img.width, img.height, def.gpu.needsInput ? img : undefined);
      for (let pass = 0, n = Math.max(1, Math.round(def.gpu.passes?.(params) ?? 1)); pass < n; pass++) {
        const next = gpu.run(tex, { id: fx.type, frag: def.gpu.frag }, uniforms, data);
        gpu.release(tex);
        tex = next;
        imgCurrent = false;
      }
      // Cache the end of a GPU run (intermediate GPU steps aren't read back just to be cached).
      if (cache && i === last) {
        settle();
        cache.cache.set(keys[i], { img, note: notes[fx.id] }, img.data.length);
      }
      timed();
      continue;
    }
    settle();
    img = await def.run(cloneFrame(img), params, ctx);
    if (cache) cache.cache.set(keys[i], { img, note: notes[fx.id] }, img.data.length);
    // A carrying effect's own output is what the next frame continues from.
    if (def.carries && cache?.share) cache.share(keys[i], img, 'step', notes[fx.id]);
    timed();
  }
  settle();
  return img;
}

/** Composite over the background colour (the prototype's export "flatten"). */
export function flatten(f: Frame, bg: string): Frame {
  if (bg === 'transparent') return f;
  const v = bg === 'white' ? 255 : 0, o = cloneFrame(f), d = o.data;
  for (let i = 0; i < d.length; i += 4) {
    const a = d[i + 3] / 255;
    d[i] = d[i] * a + v * (1 - a); d[i + 1] = d[i + 1] * a + v * (1 - a); d[i + 2] = d[i + 2] * a + v * (1 - a); d[i + 3] = 255;
  }
  return o;
}

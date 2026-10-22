import { baseMix, BASE_PARAMS } from './basemix';
import { seedIndexFor, type EffectInstance, type Still } from './model';
import { resolveParams } from './params';
import { EFFECTS } from './registry';
import { baseMixRng, instanceRng } from './rng';
import type { Frame, Raster, Source } from './types';
import { cloneFrame, makeFrame } from './util';

export function frameSize(longSide: number, aspect: string, first?: Frame): [number, number] {
  let ar: number;
  if (aspect === 'first image') ar = first ? first.width / first.height : 4 / 3;
  else { const [a, b] = aspect.split(':').map(Number); ar = a / b; }
  return ar >= 1 ? [longSide, Math.max(8, Math.round(longSide / ar))] : [Math.max(8, Math.round(longSide * ar)), longSide];
}

/** Centre-crop "cover" fit of each source to W×H. */
export function fitSources(frames: Frame[], W: number, H: number, raster: Raster): Source[] {
  return frames.map((f) => {
    const sc = Math.max(W / f.width, H / f.height), cw = W / sc, ch = H / sc;
    const c = raster.canvas(W, H);
    raster.ctx(c).drawImage(raster.fromFrame(f), (f.width - cw) / 2, (f.height - ch) / 2, cw, ch, 0, 0, W, H);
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
  still: Still, sourceFrames: Frame[], raster: Raster, longSide = still.longSide, frame = 0, history?: ChainHistory,
): Promise<RenderResult> {
  const [W, H] = frameSize(longSide, still.aspect, sourceFrames[0]);
  const k = Math.max(W, H) / 1024, notes: Record<string, string> = {};
  const sources = fitSources(sourceFrames, W, H, raster);
  const img = sources.length
    ? baseMix(sources, W, H, baseMixRng(still.seed), resolveParams(BASE_PARAMS, still.clip.base), k, raster)
    : makeFrame(W, H);
  return { frame: await runChain(img, still.clip.chain, still.seed, frame, sources, raster, notes, history), notes };
}

/** Where temporal effects get earlier frames: the input of chain step `index`, `n` frames back. */
export type ChainHistory = (index: number, n: number) => Promise<Frame | null>;

/** Run an effect chain over a frame. `frame` is the frame index seed modes count from. */
export async function runChain(
  img: Frame, chain: EffectInstance[], seed: number, frame: number, sources: Source[], raster: Raster, notes: Record<string, string>,
  history?: ChainHistory,
): Promise<Frame> {
  const k = Math.max(img.width, img.height) / 1024;
  for (const [i, fx] of chain.entries()) {
    const def = EFFECTS[fx.type];
    if (!fx.on || !def) continue;
    const ctx = {
      rng: instanceRng(seed, fx.seedKey ?? fx.id, seedIndexFor(fx.seedMode, frame)),
      k, sources, raster, frame,
      ...(def.temporal && history ? { history: (n: number) => history(i, n) } : {}),
      note: (m: string) => { notes[fx.id] = m; },
    };
    img = await def.run(cloneFrame(img), resolveParams(def.params, fx.params), ctx);
  }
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

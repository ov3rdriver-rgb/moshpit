import { bool, enumP, num, source, type Resolved } from './params';
import type { Frame, Raster, Rng, Source } from './types';
import { cloneFrame, wrap } from './util';

const isMode = (...m: string[]) => (p: Record<string, unknown>) => m.includes(p.mode as string);

export const BASE_PARAMS = {
  mode: enumP('Mode', ['strips', 'blocks', 'collage', 'layer', 'luma key', 'single'], 'strips'),
  count: num('Pieces', 2, 60, 6, 1, { when: isMode('strips', 'blocks', 'collage') }),
  snap: num('Grid snap', 2, 64, 12, 1, { when: isMode('collage') }),
  zoom: num('Crop zoom', 0, 4, 1.2, 0.05, { when: isMode('collage') }),
  rot: num('Rotate chance', 0, 1, 0.3, 0.01, { when: isMode('collage') }),
  dir: enumP('Direction', ['horizontal', 'vertical'], 'horizontal', { when: isMode('strips') }),
  op: enumP('Blend', ['difference', 'screen', 'multiply', 'exclusion', 'overlay', 'hard-light', 'lighter', 'hue', 'color-dodge'], 'difference', { when: isMode('layer') }),
  alpha: num('Opacity', 0, 1, 0.7, 0.01, { when: isMode('layer') }),
  a: source('Source A', 0, false, { when: isMode('single', 'luma key') }),
  b: source('Source B', 1, false, { when: isMode('luma key') }),
  thr: num('Key level', 0, 255, 120, 1, { when: isMode('luma key') }),
  inv: bool('Invert key', false, { when: isMode('luma key') }),
  // Fit: how each source lands in the frame before the mix. These apply to the whole, uncropped source, so
  // zooming out shows its edges (the Transform effect, by contrast, moves the already-fitted frame).
  fit: enumP('Fit', ['cover', 'contain', 'stretch'], 'cover'),
  px: num('Position X', -1, 1, 0, 0.005),
  py: num('Position Y', -1, 1, 0, 0.005),
  scale: num('Scale', 0.05, 8, 1, 0.01),
  turn: num('Rotate°', -180, 180, 0, 0.5),
};
export type BaseParams = Resolved<typeof BASE_PARAMS>;

/** The base params that place a source in the frame (shown as the clip's Fit panel, not in the base mix). */
export const FIT_KEYS = ['fit', 'px', 'py', 'scale', 'turn'] as const;
export type FitParams = Pick<BaseParams, (typeof FIT_KEYS)[number]>;
/** True when the fit is the plain centre-crop (so an exact-size source needs no scaling pass). */
export const fitIsCover = (f: FitParams) => f.fit === 'cover' && f.px === 0 && f.py === 0 && f.scale === 1 && f.turn === 0;

/** Combine a clip's sources (already fitted to W×H) into one frame. Collage gaps stay transparent. */
export function baseMix(srcs: Source[], W: number, H: number, rng: Rng, b: BaseParams, k: number, raster: Raster): Frame {
  const c = raster.canvas(W, H), x = raster.ctx(c), n = srcs.length, S = (i: number) => srcs[wrap(i, n)].canvas;
  const pick = (prev: number) => {
    if (n < 2) return 0;
    let i;
    do i = Math.floor(rng() * n);
    while (i === prev);
    return i;
  };
  if (b.mode === 'strips') {
    const ws: number[] = [];
    let tot = 0;
    for (let i = 0; i < b.count; i++) { const w = 0.3 + rng(); ws.push(w); tot += w; }
    const len = b.dir === 'horizontal' ? H : W;
    let pos = 0, prev = -1;
    for (const w of ws) {
      const sz = (w / tot) * len, si = pick(prev);
      prev = si;
      if (b.dir === 'horizontal') x.drawImage(S(si), 0, pos, W, sz + 1, 0, pos, W, sz + 1);
      else x.drawImage(S(si), pos, 0, sz + 1, H, pos, 0, sz + 1, H);
      pos += sz;
    }
  } else if (b.mode === 'blocks') {
    const cols = b.count, rows = Math.max(1, Math.round((cols * H) / W)), cw = W / cols, ch = H / rows;
    for (let r = 0; r < rows; r++)
      for (let q = 0; q < cols; q++) {
        const si = Math.floor(rng() * n);
        x.drawImage(S(si), q * cw, r * ch, cw + 1, ch + 1, q * cw, r * ch, cw + 1, ch + 1);
      }
  } else if (b.mode === 'collage') {
    const sn = Math.max(2, Math.round(b.snap * k)), snap = (v: number) => Math.max(sn, Math.round(v / sn) * sn);
    for (let i = 0; i < b.count; i++) {
      const tw = snap((0.08 + rng() * 0.38) * W), th = snap((0.08 + rng() * 0.38) * H);
      const dx = Math.floor(rng() * Math.max(1, (W - tw) / sn + 1)) * sn, dy = Math.floor(rng() * Math.max(1, (H - th) / sn + 1)) * sn;
      const si = Math.floor(rng() * n), z = 1 + rng() * b.zoom, turn = rng() < b.rot;
      const cw = (turn ? th : tw) / z, ch = (turn ? tw : th) / z, cx = rng() * Math.max(0, W - cw), cy = rng() * Math.max(0, H - ch);
      x.save();
      x.translate(dx + tw / 2, dy + th / 2);
      if (turn) x.rotate(rng() < 0.5 ? Math.PI / 2 : -Math.PI / 2);
      const ow = turn ? th : tw, oh = turn ? tw : th;
      x.drawImage(S(si), cx, cy, Math.min(cw, W), Math.min(ch, H), -ow / 2, -oh / 2, ow, oh);
      x.restore();
    }
  } else if (b.mode === 'layer') {
    x.drawImage(S(0), 0, 0);
    x.globalCompositeOperation = b.op;
    x.globalAlpha = b.alpha;
    for (let i = 1; i < n; i++) x.drawImage(S(i), 0, 0);
  } else if (b.mode === 'luma key') {
    const A = cloneFrame(srcs[wrap(b.a, n)].frame), Bd = srcs[wrap(b.b, n)].frame.data, d = A.data;
    for (let i = 0; i < d.length; i += 4) {
      const l = d[i] * 0.299 + d[i + 1] * 0.587 + d[i + 2] * 0.114;
      if (l > b.thr !== b.inv) { d[i] = Bd[i]; d[i + 1] = Bd[i + 1]; d[i + 2] = Bd[i + 2]; }
    }
    return A;
  } else x.drawImage(S(b.a), 0, 0);
  return raster.toFrame(c);
}

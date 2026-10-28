// Pure pixel-maths effects, ported from prototype/moshpit.html.
import { bool, defineEffect, enumP, num, source } from '../params';
import type { Frame, Rng, Source } from '../types';
import { clamp, makeFrame, reflect, u32, wrap } from '../util';

/* --- pixel sort --- */
type SortKey = 'brightness' | 'hue' | 'red' | 'blue';
function keyOf(v: number, key: SortKey) {
  const r = v & 255, g = (v >>> 8) & 255, b = (v >>> 16) & 255;
  if (key === 'hue') {
    const mx = Math.max(r, g, b), mn = Math.min(r, g, b), d = mx - mn;
    if (!d) return 0;
    let h;
    if (mx === r) h = ((g - b) / d) % 6;
    else if (mx === g) h = (b - r) / d + 2;
    else h = (r - g) / d + 4;
    h *= 42.5;
    if (h < 0) h += 255;
    return h | 0;
  }
  if (key === 'red') return r;
  if (key === 'blue') return b;
  return (r * 77 + g * 150 + b * 29) >> 8;
}
/** Scratch for sortRuns: a key histogram and a run's values, so no run allocates. */
export interface SortScratch {
  counts: Int32Array;
  starts: Int32Array;
  tmp: Uint32Array;
}
export const sortScratch = (L: number): SortScratch => ({ counts: new Int32Array(257), starts: new Int32Array(257), tmp: new Uint32Array(L) });

/**
 * Sort each run of pixels whose key is within [lo, hi]: by key, ties by pixel value (ascending; `rev` flips the
 * run). A counting sort on the 8-bit key places the run, then each key's few values sort natively.
 */
export function sortRuns(
  u: Uint32Array, idx: Int32Array, keys: Uint8Array, L: number, lo: number, hi: number,
  maxRun: number, rng: Rng, rev: boolean, scratch: SortScratch,
) {
  const { counts, starts, tmp } = scratch;
  let i = 0;
  while (i < L) {
    if (keys[i] < lo || keys[i] > hi) { i++; continue; }
    const lim = maxRun === Infinity ? L : i + Math.max(2, Math.floor(maxRun * (0.3 + rng() * 0.7)));
    let j = i;
    while (j < L && j < lim && keys[j] >= lo && keys[j] <= hi) j++;
    const len = j - i;
    if (len > 1) {
      counts.fill(0, lo, hi + 2);
      for (let t = 0; t < len; t++) counts[keys[i + t] + 1]++;
      starts[lo] = 0;
      for (let q = lo; q <= hi; q++) starts[q + 1] = starts[q] + counts[q + 1];
      counts.set(starts.subarray(lo, hi + 2), lo);
      for (let t = 0; t < len; t++) tmp[counts[keys[i + t]]++] = u[idx[i + t]];
      for (let q = lo; q <= hi; q++) {
        const a = starts[q], b = starts[q + 1], n = b - a;
        if (n < 2) continue;
        // Small buckets (nearly all of them) sort in place; big ones natively. No allocation per bucket.
        if (n <= 24) {
          for (let x = a + 1; x < b; x++) {
            const v = tmp[x];
            let y = x - 1;
            while (y >= a && tmp[y] > v) { tmp[y + 1] = tmp[y]; y--; }
            tmp[y + 1] = v;
          }
        } else tmp.subarray(a, b).sort();
      }
      for (let t = 0; t < len; t++) u[idx[i + t]] = tmp[rev ? len - 1 - t : t];
    }
    i = j;
  }
}
export const pixelsort = defineEffect({
  type: 'pixelsort', label: 'Pixel sort', backend: 'cpu',
  params: {
    dir: enumP('Direction', ['vertical', 'horizontal'], 'vertical'),
    key: enumP('Sort by', ['brightness', 'hue', 'red', 'blue'], 'brightness'),
    lo: num('Threshold low', 0, 255, 70),
    hi: num('Threshold high', 0, 255, 205),
    chunk: num('Max streak', 0, 800, 0),
    rev: bool('Reverse', false),
  },
  run(img, p, { rng, k }) {
    const W = img.width, H = img.height, u = u32(img);
    const lo = Math.min(p.lo, p.hi), hi = Math.max(p.lo, p.hi);
    const vert = p.dir === 'vertical', L = vert ? H : W, N = vert ? W : H;
    const keys = new Uint8Array(L), idx = new Int32Array(L), scratch = sortScratch(L);
    const maxRun = p.chunk > 0 ? Math.max(2, Math.round(p.chunk * k)) : Infinity;
    const bright = p.key === 'brightness', step = vert ? W : 1;
    for (let n = 0; n < N; n++) {
      let id = vert ? n : n * W;
      for (let i = 0; i < L; i++, id += step) {
        idx[i] = id;
        const v = u[id];
        keys[i] = bright ? ((v & 255) * 77 + ((v >>> 8) & 255) * 150 + ((v >>> 16) & 255) * 29) >> 8 : keyOf(v, p.key);
      }
      sortRuns(u, idx, keys, L, lo, hi, maxRun, rng, p.rev, scratch);
    }
    return img;
  },
});

/* --- datamosh: macroblocks dragged along a motion field taken from another image --- */
export const datamosh = defineEffect({
  type: 'datamosh', label: 'Datamosh', backend: 'cpu',
  params: {
    block: num('Macroblock', 4, 64, 16),
    amount: num('Blocks hit', 0, 1, 0.4, 0.01),
    drift: num('Motion', 0, 40, 7),
    frames: num('Frames', 1, 14, 6),
    swirl: num('Chaos', 0, 1, 0.35, 0.01),
    motion: source('Motion from', -1, true),
  },
  run(img, p, { rng, k, sources }) {
    const W = img.width, H = img.height;
    const { B, bw, bh, vx, vy, act } = moshField(img, p, k, rng, sources);
    let cur: Uint32Array = u32(img), nxt: Uint32Array = new Uint32Array(cur.length);
    for (let f = 0; f < p.frames; f++) {
      nxt.set(cur);
      for (let by = 0; by < bh; by++)
        for (let bx = 0; bx < bw; bx++) {
          const i = by * bw + bx;
          if (!act[i]) continue;
          const dx = vx[i], dy = vy[i];
          if (!dx && !dy) continue;
          const x0 = bx * B, y0 = by * B, x1 = Math.min(W, x0 + B), y1 = Math.min(H, y0 + B);
          for (let y = y0; y < y1; y++) {
            const sy = wrap(y - dy, H) * W, row = y * W;
            for (let x = x0; x < x1; x++) nxt[row + x] = cur[sy + wrap(x - dx, W)];
          }
        }
      const t = cur; cur = nxt; nxt = t;
    }
    return makeFrame(W, H, new Uint8ClampedArray(cur.buffer, cur.byteOffset, cur.length * 4));
  },
});

/** Datamosh's per-block motion (whole pixels) and which blocks are hit; the RNG is read in a fixed order. */
export function moshField(img: Frame, p: { block: number; amount: number; drift: number; swirl: number; motion: number }, k: number, rng: Rng, sources: Source[]) {
  const W = img.width, H = img.height;
  const B = Math.max(4, Math.round(p.block * k)), bw = Math.ceil(W / B), bh = Math.ceil(H / B), nb = bw * bh;
  const md = p.motion < 0 || !sources.length ? img.data : sources[wrap(p.motion, sources.length)].frame.data;
  {
    const lum = (x: number, y: number) => {
      x = clamp(x | 0, 0, W - 1); y = clamp(y | 0, 0, H - 1);
      const o = (y * W + x) * 4;
      return md[o] * 0.299 + md[o + 1] * 0.587 + md[o + 2] * 0.114;
    };
    const gs = 4, gxn = Math.ceil(bw / gs) + 2, gyn = Math.ceil(bh / gs) + 2;
    const nX = new Float32Array(gxn * gyn), nY = new Float32Array(gxn * gyn);
    for (let i = 0; i < nX.length; i++) { nX[i] = rng() * 2 - 1; nY[i] = rng() * 2 - 1; }
    const noise = (arr: Float32Array, fx: number, fy: number) => {
      const ix = fx | 0, iy = fy | 0, tx = fx - ix, ty = fy - iy;
      const a = arr[iy * gxn + ix], b = arr[iy * gxn + ix + 1], c = arr[(iy + 1) * gxn + ix], d = arr[(iy + 1) * gxn + ix + 1];
      return (a * (1 - tx) + b * tx) * (1 - ty) + (c * (1 - tx) + d * tx) * ty;
    };
    const gx = new Float32Array(nb), gy = new Float32Array(nb);
    let mg = 1e-3;
    for (let by = 0; by < bh; by++)
      for (let bx = 0; bx < bw; bx++) {
        const cx = bx * B + B / 2, cy = by * B + B / 2, h = B / 2, i = by * bw + bx;
        gx[i] = lum(cx + h, cy) - lum(cx - h, cy);
        gy[i] = lum(cx, cy + h) - lum(cx, cy - h);
        mg = Math.max(mg, Math.hypot(gx[i], gy[i]));
      }
    const drift = p.drift * k, sw = p.swirl;
    const vx = new Int16Array(nb), vy = new Int16Array(nb), act = new Uint8Array(nb);
    for (let by = 0; by < bh; by++)
      for (let bx = 0; bx < bw; bx++) {
        const i = by * bw + bx;
        vx[i] = Math.round(((1 - sw) * gx[i] / mg + sw * noise(nX, bx / gs, by / gs)) * drift);
        vy[i] = Math.round(((1 - sw) * gy[i] / mg + sw * noise(nY, bx / gs, by / gs)) * drift);
        act[i] = rng() < p.amount ? 1 : 0;
      }
    return { B, bw, bh, vx, vy, act };
  }
}

/* --- RGB channel split --- */
export const rgb = defineEffect({
  type: 'rgb', label: 'RGB split', backend: 'cpu',
  params: {
    rx: num('Red X', -120, 120, 14), ry: num('Red Y', -120, 120, 0),
    bx: num('Blue X', -120, 120, -10), by: num('Blue Y', -120, 120, 4),
  },
  run(img, p, { k }) {
    const W = img.width, H = img.height, s = img.data, o = new Uint8ClampedArray(s.length);
    const rx = Math.round(p.rx * k), ry = Math.round(p.ry * k), bx = Math.round(p.bx * k), by = Math.round(p.by * k);
    for (let y = 0; y < H; y++) {
      const yr = wrap(y - ry, H) * W, yb = wrap(y - by, H) * W;
      for (let x = 0; x < W; x++) {
        const i = (y * W + x) * 4;
        o[i] = s[(yr + wrap(x - rx, W)) * 4];
        o[i + 1] = s[i + 1];
        o[i + 2] = s[(yb + wrap(x - bx, W)) * 4 + 2];
        o[i + 3] = s[i + 3];
      }
    }
    return makeFrame(W, H, o);
  },
});

/* --- horizontal slice displacement --- */
export const slices = defineEffect({
  type: 'slices', label: 'Slice shift', backend: 'cpu',
  params: {
    mode: enumP('Mode', ['shift', 'rgb split', 'smear'], 'shift'),
    prob: num('Bands hit', 0, 1, 0.35, 0.01),
    shift: num('Max shift', 0, 500, 90),
    height: num('Band height', 2, 160, 26),
  },
  run(img, p, { rng, k }) {
    const W = img.width, H = img.height;
    const u = u32(img), src = u.slice(), s8 = new Uint8Array(src.buffer), d8 = img.data;
    const maxH = Math.max(1, p.height * k), maxS = p.shift * k;
    let y = 0;
    while (y < H) {
      const h = Math.max(1, Math.round((0.15 + rng() * 0.85) * maxH)), hit = rng() < p.prob, sh = Math.round((rng() * 2 - 1) * maxS);
      if (hit) {
        const ye = Math.min(H, y + h);
        for (let yy = y; yy < ye; yy++) {
          const row = yy * W;
          if (p.mode === 'shift') { for (let x = 0; x < W; x++) u[row + x] = src[row + wrap(x - sh, W)]; }
          else if (p.mode === 'rgb split') {
            for (let x = 0; x < W; x++) {
              const i = (row + x) * 4;
              d8[i] = s8[(row + wrap(x - sh, W)) * 4];
              d8[i + 2] = s8[(row + wrap(x + sh, W)) * 4 + 2];
            }
          } else { const r0 = y * W; for (let x = 0; x < W; x++) u[row + x] = src[r0 + wrap(x - sh, W)]; }
        }
      }
      y += h;
    }
    return img;
  },
});

/* --- mirror and kaleidoscope --- */
export const mirror = defineEffect({
  type: 'mirror', label: 'Mirror / kaleido', backend: 'cpu',
  params: {
    mode: enumP('Mode', ['left → right', 'right → left', 'top → bottom', 'bottom → top', 'quad', 'kaleido'], 'left → right'),
    seg: num('Segments', 2, 16, 6, 1, { when: (p) => p.mode === 'kaleido' }),
    rot: num('Rotate°', 0, 360, 0, 1, { when: (p) => p.mode === 'kaleido' }),
    zoom: num('Zoom', 0.4, 2.5, 1, 0.01, { when: (p) => p.mode === 'kaleido' }),
  },
  run(img, p) {
    const W = img.width, H = img.height, u = u32(img), s = u.slice(), m = p.mode;
    if (m === 'kaleido') {
      const cx = W / 2, cy = H / 2, wedge = (Math.PI * 2) / p.seg, rot = (p.rot * Math.PI) / 180, z = 1 / p.zoom;
      for (let y = 0; y < H; y++)
        for (let x = 0; x < W; x++) {
          const dx = x - cx, dy = y - cy, r = Math.hypot(dx, dy) * z;
          let a = Math.atan2(dy, dx) + rot;
          a = ((a % wedge) + wedge) % wedge;
          if (a > wedge / 2) a = wedge - a;
          u[y * W + x] = s[reflect(cy + r * Math.sin(a), H) * W + reflect(cx + r * Math.cos(a), W)];
        }
      return img;
    }
    const hw = W / 2, hh = H / 2;
    for (let y = 0; y < H; y++)
      for (let x = 0; x < W; x++) {
        let sx = x, sy = y;
        if (m === 'left → right') { if (x >= hw) sx = W - 1 - x; }
        else if (m === 'right → left') { if (x < hw) sx = W - 1 - x; }
        else if (m === 'top → bottom') { if (y >= hh) sy = H - 1 - y; }
        else if (m === 'bottom → top') { if (y < hh) sy = H - 1 - y; }
        else if (m === 'quad') { if (x >= hw) sx = W - 1 - x; if (y >= hh) sy = H - 1 - y; }
        u[y * W + x] = s[sy * W + sx];
      }
    return img;
  },
});

/* --- crush --- */
export const crush = defineEffect({
  type: 'crush', label: 'Crush', backend: 'cpu',
  params: {
    block: num('Pixel size', 1, 48, 1),
    levels: num('Colour levels', 2, 64, 64),
    mono: bool('Black and white', false),
  },
  run(img, p, { k }) {
    const W = img.width, H = img.height, d = img.data, B = Math.max(1, Math.round(p.block * k));
    if (B > 1) {
      for (let y0 = 0; y0 < H; y0 += B)
        for (let x0 = 0; x0 < W; x0 += B) {
          const x1 = Math.min(W, x0 + B), y1 = Math.min(H, y0 + B);
          let r = 0, g = 0, b = 0, n = 0;
          for (let y = y0; y < y1; y++) for (let x = x0; x < x1; x++) { const i = (y * W + x) * 4; r += d[i]; g += d[i + 1]; b += d[i + 2]; n++; }
          r /= n; g /= n; b /= n;
          for (let y = y0; y < y1; y++) for (let x = x0; x < x1; x++) { const i = (y * W + x) * 4; d[i] = r; d[i + 1] = g; d[i + 2] = b; }
        }
    }
    if (p.mono) for (let i = 0; i < d.length; i += 4) { const l = d[i] * 0.299 + d[i + 1] * 0.587 + d[i + 2] * 0.114; d[i] = d[i + 1] = d[i + 2] = l; }
    if (p.levels < 64) {
      const st = 255 / (p.levels - 1);
      for (let i = 0; i < d.length; i += 4) {
        d[i] = Math.round(d[i] / st) * st; d[i + 1] = Math.round(d[i + 1] / st) * st; d[i + 2] = Math.round(d[i + 2] / st) * st;
      }
    }
    return img;
  },
});

/* --- grain and scanlines --- */
export const noise = defineEffect({
  type: 'noise', label: 'Grain + scanlines', backend: 'cpu',
  params: {
    grain: num('Grain', 0, 1, 0.12, 0.01),
    scan: num('Scanlines', 0, 1, 0.25, 0.01),
    spacing: num('Line spacing', 2, 10, 3),
    mono: bool('Mono grain', true),
  },
  run(img, p, { rng, k }) {
    const W = img.width, H = img.height, d = img.data, sp = Math.max(2, Math.round(p.spacing * k)), g = p.grain * 140;
    for (let y = 0; y < H; y++) {
      const dark = y % sp === 0 ? 1 - p.scan : 1;
      for (let x = 0; x < W; x++) {
        const i = (y * W + x) * 4;
        if (p.mono) { const n = (rng() - 0.5) * g; d[i] = (d[i] + n) * dark; d[i + 1] = (d[i + 1] + n) * dark; d[i + 2] = (d[i + 2] + n) * dark; }
        else { d[i] = (d[i] + (rng() - 0.5) * g) * dark; d[i + 1] = (d[i + 1] + (rng() - 0.5) * g) * dark; d[i + 2] = (d[i + 2] + (rng() - 0.5) * g) * dark; }
      }
    }
    return img;
  },
});

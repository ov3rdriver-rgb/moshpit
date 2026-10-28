// Time effects (SPEC section 3's "later" list): stutter, slit-scan, flow sort and a motion-vector overlay. All read
// earlier frames through ctx.history, so any frame renders the same on its own.
import { defineEffect, enumP, num } from '../params';
import type { Frame } from '../types';
import { COLOR_NAMES, COLORS, lumOf, makeFrame, u32 } from '../util';
import { motionField } from './motion';
import { sortRuns, sortScratch } from './pixel';

/** A per-window number in 0–1 (a hash of the window, so every frame of it agrees). */
function windowRoll(w: number, salt: number) {
  let h = Math.imul(w ^ salt ^ 0x9e3779b9, 0x85ebca6b);
  h = Math.imul(h ^ (h >>> 13), 0xc2b2ae35);
  return ((h ^ (h >>> 16)) >>> 0) / 4294967296;
}

/* --- stutter: hold, rewind or slow down windows of frames --- */
export const stutter = defineEffect({
  type: 'stutter', label: 'Stutter', backend: 'cpu', temporal: true, maxHistory: 32,
  historyFor: (p) => Math.min(32, Math.max(2, Math.round(Number(p.length) || 2))),
  params: {
    length: num('Window', 2, 32, 8),
    mode: enumP('Mode', ['hold', 'rewind', 'slow'], 'hold'),
    chance: num('Chance', 0, 1, 0.5, 0.01),
  },
  async run(img, p, { frame, history, rng }) {
    // Each window of `length` frames stutters (or not) by its own roll, seeded by the effect's seed.
    const L = Math.max(2, Math.round(p.length)), w = Math.floor(frame / L), o = frame - w * L;
    if (o === 0 || !history || windowRoll(w, Math.floor(rng() * 2 ** 31)) >= p.chance) return img;
    // hold: the window's first frame; rewind: backwards from it; slow: half speed from it. Always the past.
    const target = p.mode === 'hold' ? w * L : p.mode === 'rewind' ? w * L - o : w * L + Math.floor(o / 2);
    const back = frame - target;
    return back > 0 ? ((await history(back)) ?? img) : img;
  },
});

/* --- slit-scan: each row (or column) from a little further back in time --- */
export const slitscan = defineEffect({
  type: 'slitscan', label: 'Slit-scan', backend: 'cpu', temporal: true, maxHistory: 32,
  params: {
    frames: num('Depth', 2, 32, 16),
    dir: enumP('Direction', ['top → bottom', 'bottom → top', 'left → right', 'right → left'], 'top → bottom'),
  },
  async run(img, p, { history }) {
    const W = img.width, H = img.height, D = Math.max(2, Math.round(p.frames));
    const past: (Frame | null)[] = [img];
    for (let n = 1; n < D; n++) past.push(history ? await history(n) : null);
    const out = u32(img).slice(), across = p.dir === 'left → right' || p.dir === 'right → left';
    const rev = p.dir === 'bottom → top' || p.dir === 'right → left', N = across ? W : H;
    for (let i = 0; i < N; i++) {
      const t = rev ? N - 1 - i : i, n = Math.min(D - 1, Math.floor((t / N) * D)), src = past[n];
      if (!src || n === 0) continue;
      const s = u32(src);
      if (across) for (let y = 0; y < H; y++) out[y * W + i] = s[y * W + i];
      else out.set(s.subarray(i * W, i * W + W), i * W);
    }
    return makeFrame(W, H, new Uint8ClampedArray(out.buffer));
  },
});

/* --- flow sort: pixel-sort where things move, along the motion --- */
export const flowsort = defineEffect({
  type: 'flowsort', label: 'Flow sort', backend: 'cpu', temporal: true, maxHistory: 1,
  historyFor: () => 1,
  params: {
    block: num('Block', 8, 96, 32),
    thr: num('Motion threshold', 0, 16, 1, 0.5),
    lo: num('Low', 0, 255, 40),
    hi: num('High', 0, 255, 220),
  },
  async run(img, p, { k, rng, history }) {
    const prev = history ? await history(1) : null;
    if (!prev) return img;
    const W = img.width, H = img.height, B = Math.max(4, Math.round(p.block * k)), s = Math.max(1, Math.round(B / 4));
    const field = motionField(prev, img, B, Math.max(2, Math.round(B / 2)), s), u = u32(img);
    const idx = new Int32Array(Math.max(W, H)), keys = new Uint8Array(idx.length), buf = sortScratch(idx.length);
    let bi = 0;
    for (let by = 0; by < H; by += B)
      for (let bx = 0; bx < W; bx += B, bi++) {
        const vx = field[bi * 2], vy = field[bi * 2 + 1];
        if (Math.hypot(vx, vy) * s < p.thr * k) continue;
        // Sort along the motion: rows for sideways motion, columns for up and down.
        const x1 = Math.min(W, bx + B), y1 = Math.min(H, by + B), rows = Math.abs(vx) >= Math.abs(vy);
        const lines = rows ? y1 - by : x1 - bx, len = rows ? x1 - bx : y1 - by;
        for (let l = 0; l < lines; l++) {
          for (let i = 0; i < len; i++) {
            idx[i] = rows ? (by + l) * W + bx + i : (by + i) * W + bx + l;
            keys[i] = lumOf(u[idx[i]]);
          }
          sortRuns(u, idx, keys, len, p.lo, p.hi, len, rng, rows ? vx < 0 : vy < 0, buf);
        }
      }
    return img;
  },
});

/* --- motion vectors: the block-motion field drawn as arrows --- */
export const vectors = defineEffect({
  type: 'vectors', label: 'Motion vectors', backend: 'cpu', temporal: true, maxHistory: 1,
  historyFor: () => 1,
  params: {
    block: num('Block', 8, 96, 24),
    scale: num('Arrow scale', 0.5, 8, 2, 0.1),
    color: enumP('Colour', [...COLOR_NAMES, 'motion'], 'green'),
    width: num('Line width', 0.5, 6, 1.2, 0.1),
    bg: enumP('Background', ['image', 'black'], 'image'),
  },
  async run(img, p, { k, raster, history }) {
    const prev = history ? await history(1) : null;
    const W = img.width, H = img.height, B = Math.max(4, Math.round(p.block * k)), s = Math.max(1, Math.round(B / 4));
    const c = raster.canvas(W, H), x = raster.ctx(c);
    if (p.bg === 'image') x.drawImage(raster.fromFrame(img), 0, 0);
    else {
      x.fillStyle = '#000';
      x.fillRect(0, 0, W, H);
    }
    if (!prev) return raster.toFrame(c);
    const field = motionField(prev, img, B, Math.max(2, Math.round(B / 2)), s);
    x.lineWidth = Math.max(0.5, p.width * k);
    x.lineCap = 'round';
    let bi = 0;
    for (let by = 0; by < H; by += B)
      for (let bx = 0; bx < W; bx += B, bi++) {
        // The field says where each block came from; the arrow points where it's going.
        const vx = -field[bi * 2] * s * p.scale, vy = -field[bi * 2 + 1] * s * p.scale, cx = bx + B / 2, cy = by + B / 2;
        const m = Math.hypot(vx, vy);
        if (m < 0.5) continue;
        const a = Math.atan2(vy, vx), h = Math.min(6 * k, m / 2);
        x.strokeStyle = p.color === 'motion' ? `hsl(${Math.round(((a * 180) / Math.PI + 360) % 360)}, 90%, 60%)` : COLORS[p.color as keyof typeof COLORS];
        x.beginPath();
        x.moveTo(cx, cy);
        x.lineTo(cx + vx, cy + vy);
        x.moveTo(cx + vx, cy + vy);
        x.lineTo(cx + vx - h * Math.cos(a - 0.5), cy + vy - h * Math.sin(a - 0.5));
        x.moveTo(cx + vx, cy + vy);
        x.lineTo(cx + vx - h * Math.cos(a + 0.5), cy + vy - h * Math.sin(a + 0.5));
        x.stroke();
      }
    return raster.toFrame(c);
  },
});

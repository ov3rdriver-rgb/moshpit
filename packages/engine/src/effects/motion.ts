// Effects added for animating stills (not in the prototype): Transform and Wave make an image move (animate
// their settings with LFOs); Feedback and Datamosh bleed are temporal, smearing that motion across frames.
import { defineEffect, enumP, num } from '../params';
import { hashStr, mulberry32 } from '../rng';
import type { Frame, Raster } from '../types';
import { makeFrame, wrap } from '../util';

/* --- transform: move, zoom and rotate the frame --- */
export const transform = defineEffect({
  type: 'transform', label: 'Transform', backend: 'cpu',
  params: {
    x: num('Move X', -1, 1, 0, 0.01),
    y: num('Move Y', -1, 1, 0, 0.01),
    zoom: num('Zoom', 0.25, 4, 1, 0.01),
    rot: num('Rotate°', -180, 180, 0, 0.5),
    edge: enumP('Edges', ['wrap', 'clear'], 'wrap'),
  },
  run(img, p, { raster }) {
    const W = img.width, H = img.height, src = raster.fromFrame(img), c = raster.canvas(W, H), x = raster.ctx(c);
    // Wrap: tile the frame so moving it never shows an empty edge.
    const tiles = p.edge === 'wrap' ? Math.ceil(Math.max(1, 1 / p.zoom)) + 1 : 0;
    x.translate(W / 2, H / 2);
    x.rotate((p.rot * Math.PI) / 180);
    x.scale(p.zoom, p.zoom);
    const ox = tiles ? wrap(p.x * W, W) : p.x * W, oy = tiles ? wrap(p.y * H, H) : p.y * H;
    for (let ty = -tiles; ty <= tiles; ty++)
      for (let tx = -tiles; tx <= tiles; tx++) x.drawImage(src, -W / 2 + ox + tx * W, -H / 2 + oy + ty * H);
    return raster.toFrame(c);
  },
});

/* --- wave: sine displacement of rows or columns --- */
export const wave = defineEffect({
  type: 'wave', label: 'Wave', backend: 'cpu',
  params: {
    amount: num('Amount', 0, 300, 30),
    size: num('Wavelength', 4, 1024, 160),
    phase: num('Phase', 0, 1, 0, 0.01),
    dir: enumP('Direction', ['horizontal', 'vertical'], 'horizontal'),
  },
  run(img, p, { k }) {
    const W = img.width, H = img.height, s = new Uint32Array(img.data.buffer.slice(0)), o = new Uint32Array(W * H);
    const amp = p.amount * k, len = Math.max(1, p.size * k), ph = p.phase * 2 * Math.PI;
    if (p.dir === 'horizontal') {
      for (let y = 0; y < H; y++) {
        const d = Math.round(amp * Math.sin((2 * Math.PI * y) / len + ph));
        for (let x = 0; x < W; x++) o[y * W + x] = s[y * W + wrap(x - d, W)];
      }
    } else {
      for (let x = 0; x < W; x++) {
        const d = Math.round(amp * Math.sin((2 * Math.PI * x) / len + ph));
        for (let y = 0; y < H; y++) o[y * W + x] = s[wrap(y - d, H) * W + x];
      }
    }
    return makeFrame(W, H, new Uint8ClampedArray(o.buffer));
  },
});

/** Earlier inputs, oldest first, ending with the current one (skipping frames before the clip starts). */
async function inputs(img: Frame, back: number, history: ((n: number) => Promise<Frame | null>) | undefined) {
  const out: Frame[] = [];
  for (let n = back; n >= 1 && history; n--) {
    const f = await history(n);
    if (f) out.push(f);
  }
  out.push(img);
  return out;
}

const FB_BLENDS = ['trails', 'screen', 'lighter', 'difference'] as const;

/* --- feedback: the previous output, zoomed, turned and drifted, under the current frame --- */
export const feedback = defineEffect({
  type: 'feedback', label: 'Feedback', backend: 'cpu', temporal: true, maxHistory: 16,
  params: {
    frames: num('Memory', 1, 16, 8),
    amount: num('Amount', 0, 0.98, 0.8, 0.01),
    zoom: num('Zoom %/frame', -10, 10, 1.5, 0.1),
    rot: num('Rotate°/frame', -10, 10, 0, 0.1),
    dx: num('Drift X', -40, 40, 0),
    dy: num('Drift Y', -40, 40, 0),
    op: enumP('Blend', FB_BLENDS, 'trails'),
  },
  async run(img, p, { k, raster, history }) {
    const W = img.width, H = img.height, steps = await inputs(img, p.frames, history);
    // Replay the loop over the window: each step draws the last output (transformed) and the new input.
    let out = raster.fromFrame(steps[0]);
    for (let j = 1; j < steps.length; j++) {
      const c = raster.canvas(W, H), x = raster.ctx(c), cur = raster.fromFrame(steps[j]);
      const prev = () => {
        x.save();
        x.translate(W / 2 + p.dx * k, H / 2 + p.dy * k);
        x.rotate((p.rot * Math.PI) / 180);
        const s = 1 + p.zoom / 100;
        x.scale(s, s);
        x.globalAlpha = p.amount;
        x.drawImage(out, -W / 2, -H / 2);
        x.restore();
      };
      if (p.op === 'trails') {
        // Classic video feedback: each frame is the new input with the last output laid over it at `amount`.
        x.drawImage(cur, 0, 0);
        prev();
      } else {
        x.drawImage(cur, 0, 0);
        x.globalCompositeOperation = p.op;
        prev();
      }
      out = c;
    }
    return raster.toFrame(out as ReturnType<Raster['canvas']>);
  },
});

/** Luma at 1/`s` size, for block matching. */
function smallLuma(f: Frame, s: number) {
  const w = Math.max(1, Math.floor(f.width / s)), h = Math.max(1, Math.floor(f.height / s)), o = new Float32Array(w * h), d = f.data;
  for (let y = 0; y < h; y++)
    for (let x = 0; x < w; x++) {
      const i = (y * s * f.width + x * s) * 4;
      o[y * w + x] = d[i] * 0.3 + d[i + 1] * 0.59 + d[i + 2] * 0.11;
    }
  return { w, h, o };
}

/**
 * Block motion from frame `a` to `b`: for each B×B block of `b`, the offset (in steps of `s` px) of its best match
 * in `a`. Memoised by the frames' content, so replaying a window only searches the newest pair.
 */
const fields = new Map<string, Int16Array>();
const prints = new WeakMap<Frame, string>();

/** A quick content fingerprint: size plus ~4k sampled pixels (copies of a frame get the same one). */
function fingerprint(f: Frame) {
  let fp = prints.get(f);
  if (fp) return fp;
  const u = new Uint32Array(f.data.buffer, f.data.byteOffset, f.width * f.height), step = Math.max(1, Math.floor(u.length / 4096));
  let h1 = 2166136261, h2 = 5381;
  for (let i = 0; i < u.length; i += step) {
    h1 = Math.imul(h1 ^ u[i], 16777619);
    h2 = (Math.imul(h2, 33) + u[i]) | 0;
  }
  fp = `${f.width}x${f.height}:${(h1 >>> 0).toString(36)}${(h2 >>> 0).toString(36)}`;
  prints.set(f, fp);
  return fp;
}

function motionField(a: Frame, b: Frame, B: number, R: number, s: number) {
  const key = `${fingerprint(a)}>${fingerprint(b)}:${B}:${R}:${s}`;
  const hit = fields.get(key);
  if (hit) {
    fields.delete(key);
    fields.set(key, hit);
    return hit;
  }
  const W = b.width, H = b.height, la = smallLuma(a, s), lb = smallLuma(b, s);
  const bw = Math.max(1, Math.round(B / s)), r = Math.max(1, Math.round(R / s));
  const field = new Int16Array(Math.ceil(W / B) * Math.ceil(H / B) * 2);
  let bi = 0;
  for (let by = 0; by < H; by += B)
    for (let bx = 0; bx < W; bx += B, bi++) {
      const cx = Math.floor(bx / s), cy = Math.floor(by / s);
      let best = Infinity, vx = 0, vy = 0;
      for (let dy = -r; dy <= r; dy++)
        for (let dx = -r; dx <= r; dx++) {
          let e = 0;
          for (let y = 0; y < bw && e < best; y++)
            for (let x = 0; x < bw; x++) {
              const px = cx + x, py = cy + y;
              if (px >= lb.w || py >= lb.h) continue;
              e += Math.abs(lb.o[py * lb.w + px] - la.o[wrap(py + dy, la.h) * la.w + wrap(px + dx, la.w)]);
            }
          if (e < best || (e === best && dx * dx + dy * dy < vx * vx + vy * vy)) { best = e; vx = dx; vy = dy; }
        }
      field[bi * 2] = vx;
      field[bi * 2 + 1] = vy;
    }
  fields.set(key, field);
  if (fields.size > 64) fields.delete(fields.keys().next().value!);
  return field;
}

/* --- datamosh bleed: the previous output moves along the new frame's motion, without the new picture --- */
export const bleed = defineEffect({
  type: 'bleed', label: 'Datamosh bleed', backend: 'cpu', temporal: true, maxHistory: 16,
  params: {
    frames: num('Memory', 2, 16, 8),
    block: num('Macroblock', 4, 64, 16),
    search: num('Search', 2, 64, 16),
    refresh: num('Refresh', 0, 1, 0.04, 0.01),
    boost: num('Motion boost', 0, 4, 1.5, 0.05),
  },
  async run(img, p, { k, rng, history, frame }) {
    const W = img.width, H = img.height, steps = await inputs(img, p.frames, history);
    const B = Math.max(2, Math.round(p.block * k)), R = Math.max(1, Math.round(p.search * k)), s = Math.max(1, Math.round(B / 4));
    const seed = Math.floor(rng() * 2 ** 31);
    let out = new Uint32Array(steps[0].data.buffer.slice(steps[0].data.byteOffset, steps[0].data.byteOffset + W * H * 4));
    for (let j = 1; j < steps.length; j++) {
      const cur = new Uint32Array(steps[j].data.buffer, steps[j].data.byteOffset, W * H);
      const field = motionField(steps[j - 1], steps[j], B, R, s);
      // Seeded by the absolute frame, so the same step refreshes the same blocks whichever frame replays it.
      const pick = mulberry32(hashStr(`${seed}:${frame - (steps.length - 1 - j)}`));
      const next = new Uint32Array(W * H);
      let bi = 0;
      for (let by = 0; by < H; by += B)
        for (let bx = 0; bx < W; bx += B, bi++) {
          const fresh = pick() < p.refresh;
          const mx = Math.round(field[bi * 2] * s * p.boost), my = Math.round(field[bi * 2 + 1] * s * p.boost);
          const bw = Math.min(B, W - bx), sx = wrap(bx + mx, W), split = Math.min(bw, W - sx);
          // Whole block rows at a time: a fresh block copies the new frame, the rest move the old output.
          for (let y = by; y < Math.min(H, by + B); y++) {
            const d = y * W + bx;
            if (fresh) next.set(cur.subarray(d, d + bw), d);
            else {
              const row = wrap(y + my, H) * W;
              next.set(out.subarray(row + sx, row + sx + split), d);
              if (split < bw) next.set(out.subarray(row, row + bw - split), d + split);
            }
          }
        }
      out = next;
    }
    return makeFrame(W, H, new Uint8ClampedArray(out.buffer));
  },
});

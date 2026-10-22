// Cut-out, detail mosaic and pixel drip, ported from prototype/moshpit.html.
import { bool, defineEffect, enumP, num } from '../params';
import { components, fillHoles, isSkin, lumOf, u32 } from '../util';

/* --- cut-out: key the background away to transparency --- */
/** The AI keys: the segmentation class each keeps (−1: everything but the background). */
const AI_KEYS: Record<string, number | undefined> = { 'person (AI)': -1, 'face (AI)': 3, 'hair (AI)': 1, 'clothes (AI)': 4 };

export const cutout = defineEffect({
  type: 'cutout', label: 'Cut-out subject', backend: 'cpu',
  // Temporal only for the AI keys with smoothing: the matte averages over earlier frames.
  temporal: true, maxHistory: 8,
  historyFor: (p) => (AI_KEYS[p.key as string] !== undefined ? Number(p.smooth) || 0 : 0),
  params: {
    key: enumP('Remove', ['background colour', 'brights', 'darks', 'non-skin', 'dull colours', 'person (AI)', 'face (AI)', 'hair (AI)', 'clothes (AI)'], 'background colour'),
    thr: num('Tolerance', 0, 255, 60),
    keep: enumP('Keep', ['largest shape', 'largest 3', 'everything'], 'largest shape'),
    holes: bool('Fill holes', true),
    block: num('Blocky edge', 1, 48, 1),
    inv: bool('Invert', false),
    smooth: num('Matte smoothing', 0, 8, 2, 1, { when: (p) => AI_KEYS[p.key as string] !== undefined }),
  },
  async run(img, p, { k, raster, history, note }) {
    const W = img.width, H = img.height, d = img.data, m = new Uint8Array(W * H), thr = p.thr;
    const ai = AI_KEYS[p.key];
    if (ai !== undefined) {
      if (!raster.vision) {
        note('the AI keys need the app (no segmentation model here)');
        return img;
      }
      // Keep the chosen classes; average the matte over the last `smooth` frames so it doesn't flicker.
      const frames = [img];
      for (let n = 1; n <= p.smooth && history; n++) {
        const f = await history(n);
        if (f) frames.push(f);
      }
      const votes = new Uint8Array(W * H);
      for (const f of frames) {
        let seg: Uint8Array;
        try {
          seg = await raster.vision.segment(f);
        } catch (e) {
          note(`segmentation unavailable: ${e instanceof Error ? e.message : e}`);
          return img;
        }
        for (let j = 0; j < votes.length; j++) if (ai === -1 ? seg[j] !== 0 : seg[j] === ai) votes[j]++;
      }
      for (let j = 0; j < m.length; j++) m[j] = votes[j] * 2 >= frames.length ? 1 : 0;
    } else if (p.key === 'background colour') {
      let R = 0, G = 0, B = 0, n = 0;
      const sp = Math.max(1, Math.round(Math.min(W, H) / 60));
      for (let x = 0; x < W; x += sp) for (const y of [0, 1, H - 2, H - 1]) { const i = (y * W + x) * 4; R += d[i]; G += d[i + 1]; B += d[i + 2]; n++; }
      for (let y = 0; y < H; y += sp) for (const x of [0, 1, W - 2, W - 1]) { const i = (y * W + x) * 4; R += d[i]; G += d[i + 1]; B += d[i + 2]; n++; }
      R /= n; G /= n; B /= n;
      const t2 = (thr * 1.4) ** 2;
      for (let i = 0, j = 0; j < m.length; i += 4, j++) { const a = d[i] - R, b = d[i + 1] - G, c = d[i + 2] - B; m[j] = a * a + b * b + c * c > t2 ? 1 : 0; }
    } else
      for (let i = 0, j = 0; j < m.length; i += 4, j++) {
        const r = d[i], g = d[i + 1], b = d[i + 2], l = r * 0.299 + g * 0.587 + b * 0.114;
        m[j] = p.key === 'brights' ? (l < 255 - thr ? 1 : 0)
          : p.key === 'darks' ? (l > thr ? 1 : 0)
          : p.key === 'non-skin' ? (isSkin(r, g, b) ? 1 : 0)
          : Math.max(r, g, b) - Math.min(r, g, b) > thr * 0.6 ? 1 : 0;
      }
    if (p.inv) for (let i = 0; i < m.length; i++) m[i] ^= 1;
    if (p.keep !== 'everything') {
      const { lab, sizes } = components(m, W, H);
      const order = sizes.map((s, i) => [s, i]).slice(1).sort((a, b) => b[0] - a[0])
        .slice(0, p.keep === 'largest 3' ? 3 : 1).map((e) => e[1]);
      const keep = new Uint8Array(sizes.length);
      order.forEach((i) => (keep[i] = 1));
      for (let i = 0; i < m.length; i++) m[i] = keep[lab[i]] ? 1 : 0;
    }
    if (p.holes) fillHoles(m, W, H);
    const B = Math.max(1, Math.round(p.block * k));
    if (B > 1) {
      for (let y0 = 0; y0 < H; y0 += B)
        for (let x0 = 0; x0 < W; x0 += B) {
          const x1 = Math.min(W, x0 + B), y1 = Math.min(H, y0 + B);
          let s = 0, n = 0;
          for (let y = y0; y < y1; y++) for (let x = x0; x < x1; x++) { s += m[y * W + x]; n++; }
          const v = s * 2 >= n ? 1 : 0;
          for (let y = y0; y < y1; y++) for (let x = x0; x < x1; x++) m[y * W + x] = v;
        }
    }
    let kept = 0;
    for (let j = 0; j < m.length; j++) if (!m[j]) d[j * 4 + 3] = 0; else kept++;
    if (ai !== undefined) note(`kept ${Math.round((kept / m.length) * 100)}% · ${p.key.replace(' (AI)', '')}`);
    return img;
  },
});

/* --- detail mosaic: quadtree blocks, big where flat, small where busy --- */
export const quad = defineEffect({
  type: 'quad', label: 'Detail mosaic', backend: 'cpu',
  params: {
    min: num('Smallest block', 1, 32, 4),
    max: num('Largest block', 8, 160, 48),
    detail: num('Split at detail', 1, 80, 14),
    keepFine: bool('Keep fine detail', true),
    maskOnly: bool('Only on subject', true),
  },
  run(img, p, { k }) {
    const W = img.width, H = img.height, d = img.data;
    const minS = Math.max(1, Math.round(p.min * k)), maxS = Math.max(minS + 1, Math.round(p.max * k));
    type St = { r: number; g: number; b: number; std: number; a: number };
    const stats = (x0: number, y0: number, x1: number, y1: number): St => {
      const st = Math.max(1, ((x1 - x0) / 20) | 0);
      let n = 0, r = 0, g = 0, b = 0, sl = 0, ss = 0, a = 0;
      for (let y = y0; y < y1; y += st)
        for (let x = x0; x < x1; x += st) {
          const i = (y * W + x) * 4, l = d[i] * 0.299 + d[i + 1] * 0.587 + d[i + 2] * 0.114;
          r += d[i]; g += d[i + 1]; b += d[i + 2]; sl += l; ss += l * l; a += d[i + 3]; n++;
        }
      const mean = sl / n;
      return { r: r / n, g: g / n, b: b / n, std: Math.sqrt(Math.max(0, ss / n - mean * mean)), a: a / n };
    };
    const fill = (x0: number, y0: number, x1: number, y1: number, c: St) => {
      for (let y = y0; y < y1; y++)
        for (let x = x0; x < x1; x++) {
          const i = (y * W + x) * 4;
          if (p.maskOnly && d[i + 3] < 128) continue;
          d[i] = c.r; d[i + 1] = c.g; d[i + 2] = c.b;
        }
    };
    const node = (x0: number, y0: number, s: number): void => {
      if (x0 >= W || y0 >= H) return;
      const x1 = Math.min(W, x0 + s), y1 = Math.min(H, y0 + s), st = stats(x0, y0, x1, y1);
      if (p.maskOnly && st.a < 6) return;
      if (s > minS && st.std > p.detail) {
        const h = Math.ceil(s / 2);
        node(x0, y0, h); node(x0 + h, y0, h); node(x0, y0 + h, h); node(x0 + h, y0 + h, h);
        return;
      }
      if (p.keepFine && s <= minS && st.std > p.detail * 1.8) return;
      fill(x0, y0, x1, y1, st);
    };
    for (let y = 0; y < H; y += maxS) for (let x = 0; x < W; x += maxS) node(x, y, maxS);
    return img;
  },
});

/* --- pixel drip: drag the last edge pixel outward in stepped stairs --- */
export const drag = defineEffect({
  type: 'drag', label: 'Pixel drip', backend: 'cpu',
  params: {
    dir: enumP('Direction', ['down', 'up', 'left', 'right', 'down + left', 'all four'], 'down'),
    from: enumP('Drag from', ['cut-out edges', 'bright areas', 'dark areas'], 'cut-out edges'),
    thr: num('Threshold', 0, 255, 140, 1, { when: (p) => p.from !== 'cut-out edges' }),
    length: num('Max length', 4, 800, 240),
    step: num('Stair width', 1, 64, 14),
    chance: num('Drips', 0, 1, 0.65, 0.01),
  },
  run(img, p, { rng, k }) {
    const W = img.width, H = img.height, u = u32(img), d = img.data, m = new Uint8Array(W * H);
    for (let i = 0; i < m.length; i++) {
      if (p.from === 'cut-out edges') m[i] = d[i * 4 + 3] > 127 ? 1 : 0;
      else { const l = lumOf(u[i]); m[i] = p.from === 'bright areas' ? (l > p.thr ? 1 : 0) : l < p.thr ? 1 : 0; }
    }
    const step = Math.max(1, Math.round(p.step * k)), maxL = p.length * k;
    const tA = new Float32Array(4096), tB = new Float32Array(4096);
    for (let i = 0; i < 4096; i++) { tA[i] = rng(); tB[i] = rng(); }
    const dirs = p.dir === 'down + left' ? ['down', 'left'] : p.dir === 'all four' ? ['down', 'up', 'left', 'right'] : [p.dir];
    dirs.forEach((dir, di) => {
      const vert = dir === 'down' || dir === 'up', N = vert ? W : H, L = vert ? H : W;
      const idx = dir === 'down' ? (n: number, i: number) => i * W + n
        : dir === 'up' ? (n: number, i: number) => (H - 1 - i) * W + n
        : dir === 'right' ? (n: number, i: number) => n * W + i
        : (n: number, i: number) => n * W + W - 1 - i;
      for (let n = 0; n < N; n++) {
        const g = Math.floor(n / step);
        let last = 0, inside = false, end = -1;
        for (let i = 0; i < L; i++) {
          const id = idx(n, i);
          if (m[id]) { last = u[id]; inside = true; end = -1; continue; }
          if (inside) {
            inside = false;
            const h = (g * 131 + Math.floor(i / step) * 7919 + di * 977) & 4095;
            end = tA[h] < p.chance ? Math.ceil((i + maxL * (0.1 + 0.9 * tB[h] ** 1.6)) / step) * step : -1;
          }
          if (i < end) u[id] = last;
        }
      }
    });
    return img;
  },
});

import type { Frame } from './types';

export const clamp = (v: number, a: number, b: number) => (v < a ? a : v > b ? b : v);
export const wrap = (v: number, n: number) => ((v % n) + n) % n;
export function reflect(v: number, n: number) {
  v = Math.abs(v);
  const p = 2 * n;
  v = v % p;
  v = v >= n ? p - v - 1 : v;
  return clamp(v | 0, 0, n - 1);
}
export const lumOf = (v: number) => ((v & 255) * 77 + ((v >>> 8) & 255) * 150 + ((v >>> 16) & 255) * 29) >> 8;

export const makeFrame = (width: number, height: number, data?: Uint8ClampedArray): Frame => ({
  width,
  height,
  data: data ?? new Uint8ClampedArray(width * height * 4),
});
export const cloneFrame = (f: Frame): Frame => makeFrame(f.width, f.height, new Uint8ClampedArray(f.data));
/** Uint32 view of a frame (little-endian: 0xAABBGGRR). */
export const u32 = (f: Frame) => new Uint32Array(f.data.buffer, f.data.byteOffset, f.data.length >> 2);

export const COLORS = {
  green: '#39ff6a',
  cyan: '#3ee0ff',
  red: '#ff2a2a',
  white: '#ffffff',
  black: '#000000',
  magenta: '#ff45d6',
} as const;
export const COLOR_NAMES = Object.keys(COLORS) as (keyof typeof COLORS)[];

export function hsv(r: number, g: number, b: number): [number, number, number] {
  const mx = Math.max(r, g, b), mn = Math.min(r, g, b), d = mx - mn;
  let h = 0;
  if (d) {
    if (mx === r) h = ((g - b) / d + 6) % 6;
    else if (mx === g) h = (b - r) / d + 2;
    else h = (r - g) / d + 4;
    h *= 60;
  }
  return [h, mx ? d / mx : 0, mx / 255];
}
export const hex2rgb = (h: string): [number, number, number] => {
  const v = parseInt(String(h).replace('#', ''), 16) || 0;
  return [(v >> 16) & 255, (v >> 8) & 255, v & 255];
};
export const rgb2hex = (r: number, g: number, b: number) =>
  '#' + [r, g, b].map((v) => Math.round(v).toString(16).padStart(2, '0')).join('');
export const isSkin = (r: number, g: number, b: number) => {
  const Y = 0.299 * r + 0.587 * g + 0.114 * b,
    Cb = 128 - 0.168736 * r - 0.331264 * g + 0.5 * b,
    Cr = 128 + 0.5 * r - 0.418688 * g - 0.081312 * b;
  return Cr >= 135 && Cr <= 180 && Cb >= 80 && Cb <= 135 && Y > 55 && r > g && r > b;
};

/** 4-connected components of equal non-zero values. Label 0 = unlabelled. */
export function components(m: Uint8Array, W: number, H: number) {
  const lab = new Int32Array(W * H), q = new Int32Array(W * H), sizes = [0];
  let id = 0;
  for (let i = 0; i < m.length; i++) {
    if (!m[i] || lab[i]) continue;
    id++;
    let h = 0, t = 0, n = 0;
    q[t++] = i;
    lab[i] = id;
    while (h < t) {
      const c = q[h++];
      n++;
      const x = c % W, v = m[c];
      if (x > 0 && m[c - 1] === v && !lab[c - 1]) { lab[c - 1] = id; q[t++] = c - 1; }
      if (x < W - 1 && m[c + 1] === v && !lab[c + 1]) { lab[c + 1] = id; q[t++] = c + 1; }
      if (c >= W && m[c - W] === v && !lab[c - W]) { lab[c - W] = id; q[t++] = c - W; }
      if (c < W * (H - 1) && m[c + W] === v && !lab[c + W]) { lab[c + W] = id; q[t++] = c + W; }
    }
    sizes.push(n);
  }
  return { lab, sizes };
}

export function fillHoles(m: Uint8Array, W: number, H: number) {
  const out = new Uint8Array(W * H), q = new Int32Array(W * H);
  let h = 0, t = 0;
  const push = (i: number) => { if (!m[i] && !out[i]) { out[i] = 1; q[t++] = i; } };
  for (let x = 0; x < W; x++) { push(x); push((H - 1) * W + x); }
  for (let y = 0; y < H; y++) { push(y * W); push(y * W + W - 1); }
  while (h < t) {
    const c = q[h++], x = c % W;
    if (x > 0) push(c - 1);
    if (x < W - 1) push(c + 1);
    if (c >= W) push(c - W);
    if (c < W * (H - 1)) push(c + W);
  }
  for (let i = 0; i < m.length; i++) m[i] = out[i] ? 0 : 1;
}

const prints = new WeakMap<Frame, string>();

/** A quick content fingerprint: size plus ~4k sampled pixels (copies of a frame get the same one). */
export function fingerprint(f: Frame) {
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

// Glitch effects (not in the prototype): geometric breakage. Lens, Splitter, Smear, Stretch, Melt, Shake, Glitch
// blocks, Strobe and ASCII. CPU reference per effect; most have a GPU version with the same maths.
import { bool, defineEffect, enumP, num } from '../params';
import type { Frame, Rng } from '../types';
import { clamp, makeFrame, wrap } from '../util';

/** The hash the Noise shader uses, on the CPU: a 0–1 value per lattice point and seed (bit-exact with the GLSL). */
function hash3(x: number, y: number, z: number) {
  let a = (Math.imul(x >>> 0, 1664525) + 1013904223) >>> 0, b = (Math.imul(y >>> 0, 1664525) + 1013904223) >>> 0, c = (Math.imul(z >>> 0, 1664525) + 1013904223) >>> 0;
  a = (a + Math.imul(b, c)) >>> 0; b = (b + Math.imul(c, a)) >>> 0; c = (c + Math.imul(a, b)) >>> 0;
  a ^= a >>> 16; b ^= b >>> 16; c ^= c >>> 16;
  a = (a + Math.imul(b, c)) >>> 0; b = (b + Math.imul(c, a)) >>> 0; c = (c + Math.imul(a, b)) >>> 0;
  return (a & 0xffffff) / 16777216;
}
const GLSL_HASH = `
float hash(uvec3 v) {
  v = v * 1664525u + 1013904223u;
  v.x += v.y * v.z; v.y += v.z * v.x; v.z += v.x * v.y;
  v ^= v >> 16u;
  v.x += v.y * v.z; v.y += v.z * v.x; v.z += v.x * v.y;
  return float(v.x & 0xffffffu) / 16777216.0;
}
float vnoise(vec2 q, uint seed) {
  vec2 i = floor(q), f = fract(q);
  f = f * f * (3.0 - 2.0 * f);
  uvec2 u = uvec2(ivec2(i) + 4096);
  float a = hash(uvec3(u.x, u.y, seed)), b = hash(uvec3(u.x + 1u, u.y, seed)), c = hash(uvec3(u.x, u.y + 1u, seed)), d = hash(uvec3(u.x + 1u, u.y + 1u, seed));
  return mix(mix(a, b, f.x), mix(c, d, f.x), f.y);
}`;
/** Smooth value noise 0–1 over a lattice, matching the GLSL `vnoise`. */
export function vnoise(x: number, y: number, seed: number) {
  const ix = Math.floor(x), iy = Math.floor(y);
  let fx = x - ix, fy = y - iy;
  fx = fx * fx * (3 - 2 * fx); fy = fy * fy * (3 - 2 * fy);
  const ux = ix + 4096, uy = iy + 4096;
  const a = hash3(ux, uy, seed), b = hash3(ux + 1, uy, seed), c = hash3(ux, uy + 1, seed), d = hash3(ux + 1, uy + 1, seed);
  return (a + (b - a) * fx) * (1 - fy) + (c + (d - c) * fx) * fy;
}
const seedOf = (rng: Rng) => Math.floor(rng() * 16777216);

/** Nearest-pixel fetch with wrap. */
const fetch = (f: Frame, x: number, y: number) => ((wrap(Math.round(y), f.height) * f.width + wrap(Math.round(x), f.width)) * 4);
/** Nearest-pixel fetch, transparent outside. */
const fetchClear = (f: Frame, out: Uint8ClampedArray, oi: number, x: number, y: number) => {
  x = Math.round(x); y = Math.round(y);
  if (x < 0 || y < 0 || x >= f.width || y >= f.height) { out[oi] = out[oi + 1] = out[oi + 2] = out[oi + 3] = 0; return; }
  const i = (y * f.width + x) * 4;
  out[oi] = f.data[i]; out[oi + 1] = f.data[i + 1]; out[oi + 2] = f.data[i + 2]; out[oi + 3] = f.data[i + 3];
};

/* --- lens: barrel / pincushion --- */
export const lens = defineEffect({
  type: 'lens', label: 'Lens', backend: 'cpu',
  params: { amount: num('Amount', -1, 1, 0.3, 0.01), zoom: num('Zoom', 0.5, 2, 1, 0.01), edge: enumP('Edges', ['clear', 'wrap'], 'clear') },
  run(img, p) {
    const W = img.width, H = img.height, out = new Uint8ClampedArray(W * H * 4), cx = W / 2, cy = H / 2, R = Math.hypot(cx, cy);
    for (let y = 0; y < H; y++)
      for (let x = 0; x < W; x++) {
        const dx = (x + 0.5 - cx) / R, dy = (y + 0.5 - cy) / R, r2 = dx * dx + dy * dy, m = (1 + p.amount * r2) / p.zoom;
        const sx = cx + dx * m * R - 0.5, sy = cy + dy * m * R - 0.5, oi = (y * W + x) * 4;
        if (p.edge === 'wrap') { const i = fetch(img, sx, sy); out[oi] = img.data[i]; out[oi + 1] = img.data[i + 1]; out[oi + 2] = img.data[i + 2]; out[oi + 3] = img.data[i + 3]; }
        else fetchClear(img, out, oi, sx, sy);
      }
    return makeFrame(W, H, out);
  },
  gpu: {
    frag: `
uniform float amount, zoom, wrapEdge;
void main() {
  ivec2 p = px();
  vec2 c = size / 2.0;
  float R = length(c);
  vec2 d = (vec2(p) + 0.5 - c) / R;
  float m = (1.0 + amount * dot(d, d)) / zoom;
  vec2 s = c + d * m * R - 0.5;
  ivec2 q = ivec2(floor(s + 0.5));
  if (wrapEdge < 0.5 && (q.x < 0 || q.y < 0 || q.x >= int(size.x) || q.y >= int(size.y))) { o = vec4(0.0); return; }
  o = at(q.x, q.y);
}`,
    setup: (p) => ({ uniforms: { amount: p.amount, zoom: p.zoom, wrapEdge: p.edge === 'wrap' ? 1 : 0 } }),
  },
});

/* --- splitter: strips shifted alternately --- */
export const splitter = defineEffect({
  type: 'splitter', label: 'Splitter', backend: 'cpu',
  params: {
    count: num('Strips', 2, 64, 8, 1),
    shift: num('Shift', -1, 1, 0.2, 0.01),
    spread: num('Spread', 0, 1, 0, 0.01),
    dir: enumP('Strips', ['vertical', 'horizontal'], 'vertical'),
  },
  run(img, p) {
    const W = img.width, H = img.height, out = new Uint8ClampedArray(W * H * 4), d = img.data;
    const along = p.dir === 'vertical' ? W : H, across = p.dir === 'vertical' ? H : W, sw = along / p.count;
    for (let y = 0; y < H; y++)
      for (let x = 0; x < W; x++) {
        const u = p.dir === 'vertical' ? x : y, i = Math.min(p.count - 1, Math.floor(u / sw));
        const sh = Math.round(((i % 2 ? -1 : 1) * p.shift + (i / (p.count - 1) - 0.5) * p.spread) * across);
        const sx = p.dir === 'vertical' ? x : x - sh, sy = p.dir === 'vertical' ? y - sh : y, si = fetch(img, sx, sy), oi = (y * W + x) * 4;
        out[oi] = d[si]; out[oi + 1] = d[si + 1]; out[oi + 2] = d[si + 2]; out[oi + 3] = d[si + 3];
      }
    return makeFrame(W, H, out);
  },
  gpu: {
    frag: `
uniform float count, shift, spread, vertical;
void main() {
  ivec2 p = px();
  float along = vertical > 0.5 ? size.x : size.y, across = vertical > 0.5 ? size.y : size.x;
  float u = vertical > 0.5 ? float(p.x) : float(p.y);
  float i = min(count - 1.0, floor(u / (along / count)));
  float sign = mod(i, 2.0) < 0.5 ? 1.0 : -1.0;
  int sh = int(floor((sign * shift + (i / (count - 1.0) - 0.5) * spread) * across + 0.5));
  o = vertical > 0.5 ? at(p.x, p.y - sh) : at(p.x - sh, p.y);
}`,
    setup: (p) => ({ uniforms: { count: p.count, shift: p.shift, spread: p.spread, vertical: p.dir === 'vertical' ? 1 : 0 } }),
  },
});

/* --- smear: directional streaks --- */
export const smear = defineEffect({
  type: 'smear', label: 'Smear', backend: 'cpu',
  params: {
    length: num('Length', 0, 400, 80),
    angle: num('Angle°', -180, 180, 0, 1),
    mode: enumP('Mode', ['streak', 'blur'], 'streak'),
    taps: num('Quality', 4, 32, 12, 1),
  },
  run(img, p, { k }) {
    const W = img.width, H = img.height, d = img.data, out = new Uint8ClampedArray(W * H * 4);
    const len = p.length * k, a = (p.angle * Math.PI) / 180, dx = Math.cos(a), dy = Math.sin(a), n = Math.round(p.taps);
    for (let y = 0; y < H; y++)
      for (let x = 0; x < W; x++) {
        const oi = (y * W + x) * 4;
        let r = 0, g = 0, b = 0, al = 0, wsum = 0;
        for (let t = 0; t < n; t++) {
          const s = (t / Math.max(1, n - 1)) * len, w = p.mode === 'streak' ? 1 - t / n : 1;
          const i = (clamp(Math.round(y - dy * s), 0, H - 1) * W + clamp(Math.round(x - dx * s), 0, W - 1)) * 4;
          if (p.mode === 'streak') { r = Math.max(r, d[i] * w); g = Math.max(g, d[i + 1] * w); b = Math.max(b, d[i + 2] * w); al = Math.max(al, d[i + 3]); }
          else { r += d[i]; g += d[i + 1]; b += d[i + 2]; al += d[i + 3]; wsum++; }
        }
        if (p.mode === 'blur') { r /= wsum; g /= wsum; b /= wsum; al /= wsum; }
        out[oi] = r; out[oi + 1] = g; out[oi + 2] = b; out[oi + 3] = al;
      }
    return makeFrame(W, H, out);
  },
  gpu: {
    frag: `
uniform float len, dx, dy, streak, taps;
void main() {
  ivec2 p = px();
  vec4 acc = vec4(0.0);
  float n = taps;
  for (int t = 0; t < 32; t++) {
    if (float(t) >= n) break;
    float s = (float(t) / max(1.0, n - 1.0)) * len, w = streak > 0.5 ? 1.0 - float(t) / n : 1.0;
    ivec2 q = clamp(ivec2(floor(vec2(float(p.x) - dx * s, float(p.y) - dy * s) + 0.5)), ivec2(0), ivec2(size) - 1);
    vec4 c = texelFetch(src, q, 0);
    if (streak > 0.5) acc = vec4(max(acc.rgb, c.rgb * w), max(acc.a, c.a)); else acc += c;
  }
  o = streak > 0.5 ? acc : acc / n;
}`,
    setup: (p, { k }) => ({ uniforms: { len: p.length * k, dx: Math.cos((p.angle * Math.PI) / 180), dy: Math.sin((p.angle * Math.PI) / 180), streak: p.mode === 'streak' ? 1 : 0, taps: Math.round(p.taps) } }),
  },
});

/* --- stretch: one line pulled across the frame --- */
export const stretch = defineEffect({
  type: 'stretch', label: 'Stretch', backend: 'cpu',
  params: {
    from: num('Line', 0, 1, 0.5, 0.005),
    amount: num('Length', 0, 1, 0.3, 0.005),
    dir: enumP('Direction', ['down', 'up', 'right', 'left'], 'down'),
    wave: num('Wave', 0, 100, 0),
    jag: num('Jaggies', 0, 100, 0),
  },
  run(img, p, { k, rng }) {
    const W = img.width, H = img.height, d = img.data, out = new Uint8ClampedArray(W * H * 4);
    const vert = p.dir === 'down' || p.dir === 'up', along = vert ? H : W, across = vert ? W : H;
    const flip = p.dir === 'up' || p.dir === 'left', line = Math.round(p.from * (along - 1)), len = Math.round(p.amount * along);
    const jag = new Float32Array(across);
    for (let i = 0; i < across; i++) jag[i] = (rng() * 2 - 1) * p.jag * k;
    for (let y = 0; y < H; y++)
      for (let x = 0; x < W; x++) {
        let u = vert ? y : x;
        const v = vert ? x : y;
        if (flip) u = along - 1 - u;
        let su: number;
        if (u < line) su = u;
        else if (u < line + len) su = line + jag[v] + p.wave * k * Math.sin((v / across) * Math.PI * 6 + (u - line) / 20);
        else su = u - len;
        su = clamp(Math.round(su), 0, along - 1);
        if (flip) su = along - 1 - su;
        const si = (vert ? su * W + x : y * W + su) * 4, oi = (y * W + x) * 4;
        out[oi] = d[si]; out[oi + 1] = d[si + 1]; out[oi + 2] = d[si + 2]; out[oi + 3] = d[si + 3];
      }
    return makeFrame(W, H, out);
  },
});

/* --- melt: noise-driven drips --- */
export const melt = defineEffect({
  type: 'melt', label: 'Melt', backend: 'cpu',
  params: {
    amount: num('Amount', 0, 400, 80),
    scale: num('Scale', 10, 600, 160),
    phase: num('Phase', 0, 10, 0, 0.01),
    dir: enumP('Direction', ['down', 'up', 'right', 'left'], 'down'),
    edge: enumP('Edges', ['wrap', 'clear'], 'wrap'),
  },
  run(img, p, { k, rng }) {
    const W = img.width, H = img.height, out = new Uint8ClampedArray(W * H * 4), seed = seedOf(rng), s = Math.max(1, p.scale * k), amp = p.amount * k;
    const sgn = p.dir === 'up' || p.dir === 'left' ? -1 : 1, vert = p.dir === 'down' || p.dir === 'up';
    for (let y = 0; y < H; y++)
      for (let x = 0; x < W; x++) {
        const n = vnoise(x / s + p.phase, y / s, seed), off = sgn * amp * n, oi = (y * W + x) * 4;
        const sx = vert ? x : x - off, sy = vert ? y - off : y;
        if (p.edge === 'wrap') { const i = fetch(img, sx, sy); out[oi] = img.data[i]; out[oi + 1] = img.data[i + 1]; out[oi + 2] = img.data[i + 2]; out[oi + 3] = img.data[i + 3]; }
        else fetchClear(img, out, oi, sx, sy);
      }
    return makeFrame(W, H, out);
  },
  gpu: {
    frag: `
${GLSL_HASH}
uniform float amp, scale, phase, sgn, vertical, wrapEdge, seed;
void main() {
  ivec2 p = px();
  float n = vnoise(vec2(float(p.x) / scale + phase, float(p.y) / scale), uint(seed));
  float off = sgn * amp * n;
  vec2 s = vertical > 0.5 ? vec2(float(p.x), float(p.y) - off) : vec2(float(p.x) - off, float(p.y));
  ivec2 q = ivec2(floor(s + 0.5));
  if (wrapEdge < 0.5 && (q.x < 0 || q.y < 0 || q.x >= int(size.x) || q.y >= int(size.y))) { o = vec4(0.0); return; }
  o = at(q.x, q.y);
}`,
    setup: (p, { k, rng }) => ({
      uniforms: { amp: p.amount * k, scale: Math.max(1, p.scale * k), phase: p.phase, sgn: p.dir === 'up' || p.dir === 'left' ? -1 : 1, vertical: p.dir === 'down' || p.dir === 'up' ? 1 : 0, wrapEdge: p.edge === 'wrap' ? 1 : 0, seed: seedOf(rng) },
    }),
  },
});

/* --- shake: the whole frame thrown by a random offset (reseed every frame for a tremor) --- */
export const shake = defineEffect({
  type: 'shake', label: 'Shake', backend: 'cpu',
  params: { amount: num('Amount', 0, 300, 24), dir: enumP('Direction', ['any', 'horizontal', 'vertical'], 'any'), edge: enumP('Edges', ['wrap', 'clear'], 'wrap') },
  run(img, p, { k, rng }) {
    const W = img.width, H = img.height, out = new Uint8ClampedArray(W * H * 4);
    const ax = rng() * 2 - 1, ay = rng() * 2 - 1;
    const dx = Math.round(p.dir === 'vertical' ? 0 : ax * p.amount * k), dy = Math.round(p.dir === 'horizontal' ? 0 : ay * p.amount * k);
    for (let y = 0; y < H; y++)
      for (let x = 0; x < W; x++) {
        const oi = (y * W + x) * 4;
        if (p.edge === 'wrap') { const i = fetch(img, x - dx, y - dy); out[oi] = img.data[i]; out[oi + 1] = img.data[i + 1]; out[oi + 2] = img.data[i + 2]; out[oi + 3] = img.data[i + 3]; }
        else fetchClear(img, out, oi, x - dx, y - dy);
      }
    return makeFrame(W, H, out);
  },
  gpu: {
    frag: `
uniform float dx, dy, wrapEdge;
void main() {
  ivec2 p = px();
  ivec2 q = p - ivec2(int(dx), int(dy));
  if (wrapEdge < 0.5 && (q.x < 0 || q.y < 0 || q.x >= int(size.x) || q.y >= int(size.y))) { o = vec4(0.0); return; }
  o = at(q.x, q.y);
}`,
    setup: (p, { k, rng }) => {
      const ax = rng() * 2 - 1, ay = rng() * 2 - 1;
      return { uniforms: { dx: Math.round(p.dir === 'vertical' ? 0 : ax * p.amount * k), dy: Math.round(p.dir === 'horizontal' ? 0 : ay * p.amount * k), wrapEdge: p.edge === 'wrap' ? 1 : 0 } };
    },
  },
});

/* --- glitch: random blocks thrown sideways with their channels split --- */
export const glitch = defineEffect({
  type: 'glitch', label: 'Glitch blocks', backend: 'cpu',
  params: {
    count: num('Blocks', 1, 60, 12, 1),
    size: num('Block size', 4, 400, 120),
    shift: num('Shift', 0, 300, 60),
    split: num('Colour split', 0, 100, 16),
    chance: num('Chance', 0, 1, 0.7, 0.01),
  },
  run(img, p, { k, rng }) {
    const W = img.width, H = img.height, d = img.data, out = new Uint8ClampedArray(d);
    for (let n = 0; n < p.count; n++) {
      const bw = Math.max(2, Math.round((0.3 + rng() * 0.7) * p.size * k)), bh = Math.max(2, Math.round((0.1 + rng() * 0.5) * p.size * k));
      const x0 = Math.floor(rng() * W), y0 = Math.floor(rng() * H), sh = Math.round((rng() * 2 - 1) * p.shift * k), sp = Math.round(rng() * p.split * k), hit = rng() < p.chance;
      if (!hit) continue;
      for (let y = y0; y < Math.min(H, y0 + bh); y++)
        for (let x = x0; x < Math.min(W, x0 + bw); x++) {
          const oi = (y * W + x) * 4, i = fetch(img, x - sh, y), ir = fetch(img, x - sh - sp, y), ib = fetch(img, x - sh + sp, y);
          out[oi] = d[ir]; out[oi + 1] = d[i + 1]; out[oi + 2] = d[ib + 2]; out[oi + 3] = d[i + 3];
        }
    }
    return makeFrame(W, H, out);
  },
});

/* --- strobe: flashes on a count --- */
export const strobe = defineEffect({
  type: 'strobe', label: 'Strobe', backend: 'cpu',
  params: {
    every: num('Every N frames', 1, 64, 4, 1),
    hold: num('Hold frames', 1, 16, 1, 1),
    mode: enumP('Flash', ['white', 'black', 'invert', 'transparent'], 'white'),
    amount: num('Amount', 0, 1, 1, 0.01),
  },
  run(img, p, { frame }) {
    if (frame % p.every >= p.hold) return img;
    const d = img.data, a = p.amount;
    for (let i = 0; i < d.length; i += 4) {
      if (p.mode === 'white') { d[i] += (255 - d[i]) * a; d[i + 1] += (255 - d[i + 1]) * a; d[i + 2] += (255 - d[i + 2]) * a; }
      else if (p.mode === 'black') { d[i] *= 1 - a; d[i + 1] *= 1 - a; d[i + 2] *= 1 - a; }
      else if (p.mode === 'invert') { d[i] += (255 - 2 * d[i]) * a; d[i + 1] += (255 - 2 * d[i + 1]) * a; d[i + 2] += (255 - 2 * d[i + 2]) * a; }
      else d[i + 3] *= 1 - a;
    }
    return img;
  },
  gpu: {
    frag: `
uniform float on, mode, amount;
void main() {
  vec4 c = texelFetch(src, px(), 0);
  if (on < 0.5) { o = c; return; }
  if (mode < 0.5) o = vec4(mix(c.rgb, vec3(1.0), amount), c.a);
  else if (mode < 1.5) o = vec4(c.rgb * (1.0 - amount), c.a);
  else if (mode < 2.5) o = vec4(mix(c.rgb, 1.0 - c.rgb, amount), c.a);
  else o = vec4(c.rgb, c.a * (1.0 - amount));
}`,
    setup: (p, { frame }) => ({ uniforms: { on: frame % p.every < p.hold ? 1 : 0, mode: ['white', 'black', 'invert', 'transparent'].indexOf(p.mode), amount: p.amount } }),
  },
});

/* --- ascii: the picture as text --- */
const RAMPS: Record<string, string> = { classic: ' .:-=+*#%@', blocks: ' ░▒▓█', digits: ' 1248', binary: ' 01', glyphs: ' ·∘○◎●◉' };
export const ascii = defineEffect({
  type: 'ascii', label: 'ASCII', backend: 'cpu',
  params: {
    cell: num('Cell size', 4, 64, 12),
    chars: enumP('Characters', ['classic', 'blocks', 'digits', 'binary', 'glyphs'], 'classic'),
    colorize: bool('Colour from picture', true),
    invert: bool('Invert', false),
    bg: enumP('Background', ['black', 'transparent', 'picture'], 'black'),
  },
  run(img, p, { k, raster }) {
    const W = img.width, H = img.height, d = img.data, s = Math.max(2, Math.round(p.cell * k)), ramp = RAMPS[p.chars] ?? RAMPS.classic;
    const c = raster.canvas(W, H), x = raster.ctx(c);
    if (p.bg === 'picture') x.drawImage(raster.fromFrame(img), 0, 0);
    else if (p.bg === 'black') { x.fillStyle = '#000'; x.fillRect(0, 0, W, H); }
    x.font = `${s}px ui-monospace, Consolas, monospace`;
    x.textBaseline = 'top';
    x.textAlign = 'left';
    const cols = Math.ceil(W / s), rows = Math.ceil(H / s);
    for (let cy = 0; cy < rows; cy++)
      for (let cx = 0; cx < cols; cx++) {
        // Average the cell.
        let r = 0, g = 0, b = 0, n = 0;
        for (let yy = cy * s; yy < Math.min(H, cy * s + s); yy += 2)
          for (let xx = cx * s; xx < Math.min(W, cx * s + s); xx += 2) { const i = (yy * W + xx) * 4; r += d[i]; g += d[i + 1]; b += d[i + 2]; n++; }
        if (!n) continue;
        r /= n; g /= n; b /= n;
        let l = (0.299 * r + 0.587 * g + 0.114 * b) / 255;
        if (p.invert) l = 1 - l;
        const ch = ramp[Math.min(ramp.length - 1, Math.floor(l * ramp.length))];
        if (ch === ' ') continue;
        x.fillStyle = p.colorize ? `rgb(${Math.round(r)},${Math.round(g)},${Math.round(b)})` : '#fff';
        x.fillText(ch, cx * s, cy * s);
      }
    return raster.toFrame(c);
  },
});

export const GLITCH_EFFECTS = [lens, splitter, smear, stretch, melt, shake, glitch, strobe, ascii];

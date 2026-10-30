// Look effects (not in the prototype): colour, light and texture treatments that run per pixel. Each has a CPU
// reference and a GPU version with the same maths; the blurs sample on the GPU, so those are close, not exact.
import { bool, color as colorP, defineEffect, num } from '../params';
import type { Frame } from '../types';
import { clamp, hex2rgb, makeFrame } from '../util';

const BAYER8 = [
  0, 32, 8, 40, 2, 34, 10, 42, 48, 16, 56, 24, 50, 18, 58, 26, 12, 44, 4, 36, 14, 46, 6, 38, 60, 28, 52, 20, 62, 30, 54, 22,
  3, 35, 11, 43, 1, 33, 9, 41, 51, 19, 59, 27, 49, 17, 57, 25, 15, 47, 7, 39, 13, 45, 5, 37, 63, 31, 55, 23, 61, 29, 53, 21,
];
const GLSL_BAYER = `const float B8[64] = float[64](${BAYER8.map((v) => v.toFixed(1)).join(',')});`;

/** Separable box blur of RGBA, radius r, `passes` times (3 passes approach a gaussian). In place. */
export function boxBlur(f: Frame, r: number, passes = 2) {
  const W = f.width, H = f.height, d = f.data, tmp = new Float32Array(W * H * 4);
  r = Math.max(0, Math.round(r));
  if (!r) return;
  const src = new Float32Array(d);
  const line = (inp: Float32Array, out: Float32Array, n: number, stride: number, base: number) => {
    // Running sum along one row or column with edge clamping.
    for (let c = 0; c < 4; c++) {
      let sum = 0;
      for (let i = -r; i <= r; i++) sum += inp[base + clamp(i, 0, n - 1) * stride + c];
      for (let i = 0; i < n; i++) {
        out[base + i * stride + c] = sum / (2 * r + 1);
        sum += inp[base + clamp(i + r + 1, 0, n - 1) * stride + c] - inp[base + clamp(i - r, 0, n - 1) * stride + c];
      }
    }
  };
  for (let p = 0; p < passes; p++) {
    for (let y = 0; y < H; y++) line(src, tmp, W, 4, y * W * 4);
    for (let x = 0; x < W; x++) line(tmp, src, H, W * 4, x * 4);
  }
  for (let i = 0; i < d.length; i++) d[i] = src[i];
}

/* --- colour: brightness, contrast, saturation, hue, invert --- */
export const colour = defineEffect({
  type: 'color', label: 'Colour', backend: 'cpu',
  params: {
    bright: num('Brightness', -1, 1, 0, 0.01),
    contrast: num('Contrast', -1, 1, 0, 0.01),
    sat: num('Saturation', 0, 3, 1, 0.01),
    hue: num('Hue°', -180, 180, 0, 1),
    invert: bool('Invert', false),
  },
  run(img, p) {
    const d = img.data, m = hueMatrix(p.hue), con = p.contrast >= 0 ? 1 + 3 * p.contrast : 1 + p.contrast;
    for (let i = 0; i < d.length; i += 4) {
      let r = d[i] / 255, g = d[i + 1] / 255, b = d[i + 2] / 255;
      [r, g, b] = [m[0] * r + m[1] * g + m[2] * b, m[3] * r + m[4] * g + m[5] * b, m[6] * r + m[7] * g + m[8] * b];
      const l = 0.299 * r + 0.587 * g + 0.114 * b;
      r = l + (r - l) * p.sat; g = l + (g - l) * p.sat; b = l + (b - l) * p.sat;
      r = (r - 0.5) * con + 0.5 + p.bright; g = (g - 0.5) * con + 0.5 + p.bright; b = (b - 0.5) * con + 0.5 + p.bright;
      if (p.invert) { r = 1 - r; g = 1 - g; b = 1 - b; }
      d[i] = clamp(r, 0, 1) * 255; d[i + 1] = clamp(g, 0, 1) * 255; d[i + 2] = clamp(b, 0, 1) * 255;
    }
    return img;
  },
  gpu: {
    frag: `
uniform float bright, con, sat, invert;
uniform vec3 hue0, hue1, hue2;
void main() {
  vec4 c = texelFetch(src, px(), 0);
  vec3 v = vec3(dot(hue0, c.rgb), dot(hue1, c.rgb), dot(hue2, c.rgb));
  float l = dot(v, vec3(0.299, 0.587, 0.114));
  v = l + (v - l) * sat;
  v = (v - 0.5) * con + 0.5 + bright;
  if (invert > 0.5) v = 1.0 - v;
  o = vec4(clamp(v, 0.0, 1.0), c.a);
}`,
    setup: (p) => {
      const m = hueMatrix(p.hue);
      return { uniforms: { bright: p.bright, con: p.contrast >= 0 ? 1 + 3 * p.contrast : 1 + p.contrast, sat: p.sat, invert: p.invert ? 1 : 0, hue0: m.slice(0, 3), hue1: m.slice(3, 6), hue2: m.slice(6, 9) } };
    },
  },
});

/** Hue rotation as a 3×3 RGB matrix (row-major): the CSS `hue-rotate` matrix (luma-preserving, Rec. 709 weights). */
export function hueMatrix(deg: number): number[] {
  const a = (deg * Math.PI) / 180, c = Math.cos(a), s = Math.sin(a);
  return [
    0.213 + c * 0.787 - s * 0.213, 0.715 - c * 0.715 - s * 0.715, 0.072 - c * 0.072 + s * 0.928,
    0.213 - c * 0.213 + s * 0.143, 0.715 + c * 0.285 + s * 0.14, 0.072 - c * 0.072 - s * 0.283,
    0.213 - c * 0.213 - s * 0.787, 0.715 - c * 0.715 + s * 0.715, 0.072 + c * 0.928 + s * 0.072,
  ];
}
/* --- glow: blurred highlights added back --- */
export const glow = defineEffect({
  type: 'glow', label: 'Glow', backend: 'cpu',
  params: {
    amount: num('Amount', 0, 3, 1, 0.01),
    thr: num('Threshold', 0, 1, 0.5, 0.01),
    size: num('Size', 1, 200, 40),
    tint: colorP('Tint', '#ffffff'),
  },
  run(img, p, { k }) {
    const W = img.width, H = img.height, d = img.data, bright = makeFrame(W, H), b = bright.data, [tr, tg, tb] = hex2rgb(p.tint);
    for (let i = 0; i < d.length; i += 4) {
      const l = (0.299 * d[i] + 0.587 * d[i + 1] + 0.114 * d[i + 2]) / 255, t = p.thr >= 1 ? 0 : clamp((l - p.thr) / (1 - p.thr), 0, 1);
      b[i] = d[i] * t; b[i + 1] = d[i + 1] * t; b[i + 2] = d[i + 2] * t; b[i + 3] = 255;
    }
    boxBlur(bright, (p.size * k) / 3, 3);
    for (let i = 0; i < d.length; i += 4) {
      d[i] = clamp(d[i] + (b[i] * p.amount * tr) / 255, 0, 255);
      d[i + 1] = clamp(d[i + 1] + (b[i + 1] * p.amount * tg) / 255, 0, 255);
      d[i + 2] = clamp(d[i + 2] + (b[i + 2] * p.amount * tb) / 255, 0, 255);
    }
    return img;
  },
  gpu: {
    frag: `
uniform float amount, thr, radius;
uniform vec3 tint;
vec3 bright(ivec2 q) {
  vec3 c = texelFetch(src, clamp(q, ivec2(0), ivec2(size) - 1), 0).rgb;
  float l = dot(c, vec3(0.299, 0.587, 0.114));
  float t = thr >= 1.0 ? 0.0 : clamp((l - thr) / (1.0 - thr), 0.0, 1.0);
  return c * t;
}
void main() {
  ivec2 p = px();
  vec4 c = texelFetch(src, p, 0);
  // A 9×9 tent over the blur radius (the CPU runs a true box blur): close enough for a glow.
  vec3 sum = vec3(0.0);
  float wsum = 0.0;
  for (int j = -4; j <= 4; j++)
    for (int i = -4; i <= 4; i++) {
      float w = (1.0 - abs(float(i)) / 5.0) * (1.0 - abs(float(j)) / 5.0);
      sum += bright(p + ivec2(int(float(i) * radius / 4.0), int(float(j) * radius / 4.0))) * w;
      wsum += w;
    }
  o = vec4(clamp(c.rgb + sum / wsum * amount * tint, 0.0, 1.0), c.a);
}`,
    setup: (p, { k }) => ({ uniforms: { amount: p.amount, thr: p.thr, radius: (p.size * k) / 3, tint: hex2rgb(p.tint).map((v) => v / 255) } }),
  },
});

/* --- blur --- */
export const blur = defineEffect({
  type: 'blur', label: 'Blur', backend: 'cpu',
  params: { size: num('Size', 0, 200, 12, 0.5), soft: bool('Soft (gaussian)', true) },
  run(img, p, { k }) {
    boxBlur(img, (p.size * k) / (p.soft ? 3 : 1), p.soft ? 3 : 1);
    return img;
  },
  gpu: {
    frag: `
uniform float radius, soft;
void main() {
  ivec2 p = px();
  vec4 sum = vec4(0.0);
  float wsum = 0.0;
  for (int j = -6; j <= 6; j++)
    for (int i = -6; i <= 6; i++) {
      float w = soft > 0.5 ? (1.0 - abs(float(i)) / 7.0) * (1.0 - abs(float(j)) / 7.0) : 1.0;
      ivec2 q = clamp(p + ivec2(int(float(i) * radius / 6.0), int(float(j) * radius / 6.0)), ivec2(0), ivec2(size) - 1);
      sum += texelFetch(src, q, 0) * w;
      wsum += w;
    }
  o = sum / wsum;
}`,
    setup: (p, { k }) => ({ uniforms: { radius: p.size * k, soft: p.soft ? 1 : 0 } }),
  },
});

/* --- solarize --- */
export const solarize = defineEffect({
  type: 'solarize', label: 'Solarize', backend: 'cpu',
  params: {
    amount: num('Amount', 0, 1, 1, 0.01),
    centre: num('Threshold', 0.05, 0.95, 0.5, 0.01),
    curve: num('Curve', 0.3, 4, 1, 0.05),
    mono: bool('Black and white', false),
  },
  run(img, p) {
    const d = img.data;
    const sol = (v: number) => (v <= p.centre ? v : p.centre * (1 - Math.pow((v - p.centre) / (1 - p.centre), p.curve)));
    for (let i = 0; i < d.length; i += 4) {
      const r = d[i] / 255, g = d[i + 1] / 255, b = d[i + 2] / 255;
      let nr: number, ng: number, nb: number;
      if (p.mono) { const l = sol(0.299 * r + 0.587 * g + 0.114 * b); nr = ng = nb = l; }
      else { nr = sol(r); ng = sol(g); nb = sol(b); }
      d[i] = (r + (nr - r) * p.amount) * 255; d[i + 1] = (g + (ng - g) * p.amount) * 255; d[i + 2] = (b + (nb - b) * p.amount) * 255;
    }
    return img;
  },
  gpu: {
    frag: `
uniform float amount, centre, curve, mono;
float sol(float v) { return v <= centre ? v : centre * (1.0 - pow((v - centre) / (1.0 - centre), curve)); }
void main() {
  vec4 c = texelFetch(src, px(), 0);
  vec3 n = mono > 0.5 ? vec3(sol(dot(c.rgb, vec3(0.299, 0.587, 0.114)))) : vec3(sol(c.r), sol(c.g), sol(c.b));
  o = vec4(mix(c.rgb, n, amount), c.a);
}`,
    setup: (p) => ({ uniforms: { amount: p.amount, centre: p.centre, curve: p.curve, mono: p.mono ? 1 : 0 } }),
  },
});

/* --- duotone --- */
export const duotone = defineEffect({
  type: 'duotone', label: 'Duotone', backend: 'cpu',
  params: {
    dark: colorP('Shadows', '#0b0c22'),
    light: colorP('Highlights', '#ff45d6'),
    gamma: num('Gamma', 0.3, 3, 1, 0.05),
    amount: num('Amount', 0, 1, 1, 0.01),
  },
  run(img, p) {
    const d = img.data, A = hex2rgb(p.dark), B = hex2rgb(p.light);
    for (let i = 0; i < d.length; i += 4) {
      const l = Math.pow((0.299 * d[i] + 0.587 * d[i + 1] + 0.114 * d[i + 2]) / 255, p.gamma);
      for (let c = 0; c < 3; c++) d[i + c] += (A[c] + (B[c] - A[c]) * l - d[i + c]) * p.amount;
    }
    return img;
  },
  gpu: {
    frag: `
uniform vec3 dark, light;
uniform float gamma, amount;
void main() {
  vec4 c = texelFetch(src, px(), 0);
  float l = pow(dot(c.rgb, vec3(0.299, 0.587, 0.114)), gamma);
  o = vec4(mix(c.rgb, mix(dark, light, l), amount), c.a);
}`,
    setup: (p) => ({ uniforms: { dark: hex2rgb(p.dark).map((v) => v / 255), light: hex2rgb(p.light).map((v) => v / 255), gamma: p.gamma, amount: p.amount } }),
  },
});

/* --- dither: ordered (Bayer) at a cell size --- */
export const dither = defineEffect({
  type: 'dither', label: 'Dither', backend: 'cpu',
  params: {
    cell: num('Cell size', 1, 24, 2),
    levels: num('Colour levels', 2, 16, 2, 1),
    mono: bool('Black and white', true),
  },
  run(img, p, { k }) {
    const W = img.width, d = img.data, s = Math.max(1, Math.round(p.cell * k)), L = p.levels;
    for (let i = 0; i < d.length; i += 4) {
      const px = (i >> 2) % W, py = Math.floor((i >> 2) / W), t = (BAYER8[((Math.floor(py / s) & 7) << 3) | (Math.floor(px / s) & 7)] + 0.5) / 64;
      if (p.mono) {
        const l = (0.299 * d[i] + 0.587 * d[i + 1] + 0.114 * d[i + 2]) / 255, q = Math.floor(l * (L - 1) + t) / (L - 1);
        d[i] = d[i + 1] = d[i + 2] = clamp(q, 0, 1) * 255;
      } else for (let c = 0; c < 3; c++) d[i + c] = clamp(Math.floor((d[i + c] / 255) * (L - 1) + t) / (L - 1), 0, 1) * 255;
    }
    return img;
  },
  gpu: {
    frag: `
${GLSL_BAYER}
uniform float cell, levels, mono;
void main() {
  ivec2 p = px();
  vec4 c = texelFetch(src, p, 0);
  int s = int(cell);
  float t = (B8[((p.y / s) & 7) * 8 + ((p.x / s) & 7)] + 0.5) / 64.0;
  float L = levels - 1.0;
  if (mono > 0.5) { float l = dot(c.rgb, vec3(0.299, 0.587, 0.114)); o = vec4(vec3(clamp(floor(l * L + t) / L, 0.0, 1.0)), c.a); }
  else o = vec4(clamp(floor(c.rgb * L + t) / L, 0.0, 1.0), c.a);
}`,
    setup: (p, { k }) => ({ uniforms: { cell: Math.max(1, Math.round(p.cell * k)), levels: p.levels, mono: p.mono ? 1 : 0 } }),
  },
});

/* --- edges: Sobel outlines --- */
export const edges = defineEffect({
  type: 'edges', label: 'Edges', backend: 'cpu',
  params: {
    gain: num('Strength', 0.1, 8, 2, 0.1),
    passthru: num('Keep picture', 0, 1, 0, 0.01),
    line: colorP('Line colour', '#ffffff'),
  },
  run(img, p) {
    const W = img.width, H = img.height, d = img.data, lum = new Float32Array(W * H), [lr, lg, lb] = hex2rgb(p.line);
    for (let i = 0; i < W * H; i++) lum[i] = (0.299 * d[i * 4] + 0.587 * d[i * 4 + 1] + 0.114 * d[i * 4 + 2]) / 255;
    const L = (x: number, y: number) => lum[clamp(y, 0, H - 1) * W + clamp(x, 0, W - 1)];
    const out = new Uint8ClampedArray(d.length);
    for (let y = 0; y < H; y++)
      for (let x = 0; x < W; x++) {
        const gx = L(x + 1, y - 1) + 2 * L(x + 1, y) + L(x + 1, y + 1) - L(x - 1, y - 1) - 2 * L(x - 1, y) - L(x - 1, y + 1);
        const gy = L(x - 1, y + 1) + 2 * L(x, y + 1) + L(x + 1, y + 1) - L(x - 1, y - 1) - 2 * L(x, y - 1) - L(x + 1, y - 1);
        const e = clamp(Math.hypot(gx, gy) * p.gain, 0, 1), i = (y * W + x) * 4;
        out[i] = clamp(d[i] * p.passthru + lr * e, 0, 255);
        out[i + 1] = clamp(d[i + 1] * p.passthru + lg * e, 0, 255);
        out[i + 2] = clamp(d[i + 2] * p.passthru + lb * e, 0, 255);
        out[i + 3] = d[i + 3];
      }
    return makeFrame(W, H, out);
  },
  gpu: {
    frag: `
uniform float gain, passthru;
uniform vec3 line;
float L(ivec2 q) { return dot(texelFetch(src, clamp(q, ivec2(0), ivec2(size) - 1), 0).rgb, vec3(0.299, 0.587, 0.114)); }
void main() {
  ivec2 p = px();
  vec4 c = texelFetch(src, p, 0);
  float gx = L(p + ivec2(1, -1)) + 2.0 * L(p + ivec2(1, 0)) + L(p + ivec2(1, 1)) - L(p + ivec2(-1, -1)) - 2.0 * L(p + ivec2(-1, 0)) - L(p + ivec2(-1, 1));
  float gy = L(p + ivec2(-1, 1)) + 2.0 * L(p + ivec2(0, 1)) + L(p + ivec2(1, 1)) - L(p + ivec2(-1, -1)) - 2.0 * L(p + ivec2(0, -1)) - L(p + ivec2(1, -1));
  float e = clamp(length(vec2(gx, gy)) * gain, 0.0, 1.0);
  o = vec4(clamp(c.rgb * passthru + line * e, 0.0, 1.0), c.a);
}`,
    setup: (p) => ({ uniforms: { gain: p.gain, passthru: p.passthru, line: hex2rgb(p.line).map((v) => v / 255) } }),
  },
});

export const LOOK_EFFECTS = [colour, glow, blur, solarize, duotone, dither, edges];

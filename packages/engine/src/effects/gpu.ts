// GPU (WebGL2) versions of the per-pixel effects, attached to their CPU definitions. The CPU `run` stays the
// reference (and the prototype-parity path); these may differ slightly (random grain, averaging, filtering).
import type { EffectContext, Frame, GpuData } from '../types';
import { crush, datamosh, mirror, moshField, noise, rgb, slices } from './pixel';
import { transform, wave } from './motion';

type Setup = (p: Record<string, unknown>, ctx: EffectContext, W: number, H: number, input?: Frame) => { uniforms: Record<string, number | number[]>; data?: GpuData[] };
const attach = (def: object, frag: string, setup: Setup) => Object.assign(def, { gpu: { frag, setup } });

attach(rgb, `
uniform float rx, ry, bx, by;
void main() {
  ivec2 p = px();
  vec4 c = texelFetch(src, p, 0);
  o = vec4(at(p.x - int(rx), p.y - int(ry)).r, c.g, at(p.x - int(bx), p.y - int(by)).b, c.a);
}`, (p, { k }) => ({ uniforms: { rx: Math.round(Number(p.rx) * k), ry: Math.round(Number(p.ry) * k), bx: Math.round(Number(p.bx) * k), by: Math.round(Number(p.by) * k) } }));

// Bands are drawn with the CPU's RNG (same sequence as `run`) and passed as one row per pixel row:
// (hit, shift, band top row).
attach(slices, `
uniform sampler2D data0;
uniform float mode;
void main() {
  ivec2 p = px();
  vec4 b = texelFetch(data0, ivec2(p.y, 0), 0);
  vec4 c = texelFetch(src, p, 0);
  if (b.x < 0.5) { o = c; return; }
  int sh = int(b.y);
  if (mode < 0.5) o = at(p.x - sh, p.y);
  else if (mode < 1.5) o = vec4(at(p.x - sh, p.y).r, c.g, at(p.x + sh, p.y).b, c.a);
  else o = at(p.x - sh, int(b.z));
}`, (p, { rng, k }, _W, H) => {
  const rows = new Float32Array(H * 4), maxH = Math.max(1, Number(p.height) * k), maxS = Number(p.shift) * k;
  let y = 0;
  while (y < H) {
    const h = Math.max(1, Math.round((0.15 + rng() * 0.85) * maxH)), hit = rng() < Number(p.prob), sh = Math.round((rng() * 2 - 1) * maxS);
    for (let yy = y; yy < Math.min(H, y + h); yy++) rows.set([hit ? 1 : 0, sh, y, 0], yy * 4);
    y += h;
  }
  return { uniforms: { mode: ['shift', 'rgb split', 'smear'].indexOf(String(p.mode)) }, data: [{ width: H, data: rows }] };
});

attach(mirror, `
uniform float mode, seg, rot, zoom;
int reflecti(float v, int n) {
  float q = mod(abs(v), float(2 * n));
  int r = int(q);
  return clamp(r >= n ? 2 * n - r - 1 : r, 0, n - 1);
}
void main() {
  ivec2 p = px();
  int W = int(size.x), H = int(size.y), x = p.x, y = p.y, sx = x, sy = y;
  int m = int(mode);
  if (m == 5) {
    float cx = size.x / 2.0, cy = size.y / 2.0, wedge = 6.28318530718 / seg;
    float dx = float(x) - cx, dy = float(y) - cy, r = length(vec2(dx, dy)) / zoom;
    float a = atan(dy, dx) + rot;
    a = mod(a, wedge);
    if (a > wedge / 2.0) a = wedge - a;
    o = texelFetch(src, ivec2(reflecti(cx + r * cos(a), W), reflecti(cy + r * sin(a), H)), 0);
    return;
  }
  float hw = size.x / 2.0, hh = size.y / 2.0;
  if (m == 0) { if (float(x) >= hw) sx = W - 1 - x; }
  else if (m == 1) { if (float(x) < hw) sx = W - 1 - x; }
  else if (m == 2) { if (float(y) >= hh) sy = H - 1 - y; }
  else if (m == 3) { if (float(y) < hh) sy = H - 1 - y; }
  else { if (float(x) >= hw) sx = W - 1 - x; if (float(y) >= hh) sy = H - 1 - y; }
  o = texelFetch(src, ivec2(sx, sy), 0);
}`, (p) => ({
  uniforms: {
    mode: ['left → right', 'right → left', 'top → bottom', 'bottom → top', 'quad', 'kaleido'].indexOf(String(p.mode)),
    seg: Number(p.seg), rot: (Number(p.rot) * Math.PI) / 180, zoom: Number(p.zoom),
  },
}));

// Pixelation averages up to 16×16 samples per block (the CPU averages every pixel).
attach(crush, `
uniform float block, levels, mono;
void main() {
  ivec2 p = px();
  vec4 c = texelFetch(src, p, 0);
  int B = int(block);
  if (B > 1) {
    ivec2 b0 = (p / B) * B;
    int n = min(B, 16), st = max(1, B / n);
    vec3 sum = vec3(0.0);
    float cnt = 0.0;
    for (int j = 0; j < 16; j++) {
      if (j >= n) break;
      for (int i = 0; i < 16; i++) {
        if (i >= n) break;
        ivec2 q = min(b0 + ivec2(i * st, j * st), ivec2(size) - 1);
        sum += texelFetch(src, q, 0).rgb;
        cnt += 1.0;
      }
    }
    c.rgb = sum / cnt;
  }
  if (mono > 0.5) c.rgb = vec3(dot(c.rgb, vec3(0.299, 0.587, 0.114)));
  if (levels < 64.0) { float s = 1.0 / (levels - 1.0); c.rgb = floor(c.rgb / s + 0.5) * s; }
  o = c;
}`, (p, { k }) => ({ uniforms: { block: Math.max(1, Math.round(Number(p.block) * k)), levels: Number(p.levels), mono: p.mono ? 1 : 0 } }));

// Grain from a per-pixel hash seeded by the effect's RNG (same look and seed behaviour, different grains).
attach(noise, `
uniform float grain, scan, spacing, mono, seed;
float hash(uvec3 v) {
  v = v * 1664525u + 1013904223u;
  v.x += v.y * v.z; v.y += v.z * v.x; v.z += v.x * v.y;
  v ^= v >> 16u;
  v.x += v.y * v.z; v.y += v.z * v.x; v.z += v.x * v.y;
  return float(v.x & 0xffffffu) / 16777216.0;
}
void main() {
  ivec2 p = px();
  vec4 c = texelFetch(src, p, 0);
  float dark = p.y % int(spacing) == 0 ? 1.0 - scan : 1.0;
  uvec3 h = uvec3(uint(p.x), uint(p.y), uint(seed));
  float g = grain * 140.0 / 255.0;
  vec3 n = mono > 0.5 ? vec3(hash(h) - 0.5) : vec3(hash(h) - 0.5, hash(h + 7u) - 0.5, hash(h + 13u) - 0.5);
  o = vec4((c.rgb + n * g) * dark, c.a);
}`, (p, { rng, k }) => ({
  uniforms: { grain: Number(p.grain), scan: Number(p.scan), spacing: Math.max(2, Math.round(Number(p.spacing) * k)), mono: p.mono ? 1 : 0, seed: Math.floor(rng() * 16777216) },
}));

attach(wave, `
uniform float amount, len, phase, vertical;
void main() {
  ivec2 p = px();
  if (vertical > 0.5) o = at(p.x, p.y - int(floor(amount * sin(6.28318530718 * float(p.x) / len + phase) + 0.5)));
  else o = at(p.x - int(floor(amount * sin(6.28318530718 * float(p.y) / len + phase) + 0.5)), p.y);
}`, (p, { k }) => ({
  uniforms: { amount: Number(p.amount) * k, len: Math.max(1, Number(p.size) * k), phase: Number(p.phase) * 2 * Math.PI, vertical: p.dir === 'vertical' ? 1 : 0 },
}));

// Inverse-maps each output pixel into the source (bilinear; repeat for 'wrap', transparent for 'clear').
attach(transform, `
uniform float ox, oy, zoom, rot, clear;
void main() {
  vec2 c = size / 2.0, q = gl_FragCoord.xy - c;
  float s = sin(-rot), co = cos(-rot);
  q = vec2(q.x * co - q.y * s, q.x * s + q.y * co) / zoom + c - vec2(ox, oy);
  if (clear > 0.5 && (q.x < 0.0 || q.y < 0.0 || q.x >= size.x || q.y >= size.y)) { o = vec4(0.0); return; }
  o = texture(src, q / size);
}`, (p, _ctx, W, H) => ({
  uniforms: { ox: Number(p.x) * W, oy: Number(p.y) * H, zoom: Number(p.zoom), rot: (Number(p.rot) * Math.PI) / 180, clear: p.edge === 'clear' ? 1 : 0 },
}));

// Datamosh: the block field (motion in whole pixels, hit or not) comes from the CPU, one texel per block; each
// pass moves the hit blocks' pixels along it, over the last pass, `frames` times.
attach(datamosh, `
uniform sampler2D data0;
uniform float block;
void main() {
  ivec2 p = px();
  vec4 d = texelFetch(data0, p / int(block), 0);
  if (d.z < 0.5 || (d.x == 0.0 && d.y == 0.0)) { o = texelFetch(src, p, 0); return; }
  o = at(p.x - int(d.x), p.y - int(d.y));
}`, (p, ctx, W, H, input) => {
  const { B, bw, bh, vx, vy, act } = moshField(input ?? { width: W, height: H, data: new Uint8ClampedArray(W * H * 4) }, p as never, ctx.k, ctx.rng, ctx.sources);
  const data = new Float32Array(bw * bh * 4);
  for (let i = 0; i < bw * bh; i++) data.set([vx[i], vy[i], act[i], 0], i * 4);
  return { uniforms: { block: B }, data: [{ width: bw, height: bh, data }] };
});
Object.assign(datamosh.gpu!, { needsInput: true, passes: (p: { frames: number }) => p.frames });

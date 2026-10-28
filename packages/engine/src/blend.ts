// Track compositing on the GPU: the W3C blend modes the canvas offers, with the track's opacity, in one shader pass.
// The canvas path costs two putImageData, a software blend (hue alone was ~40 ms at 960 px) and a getImageData;
// this is two uploads, a draw and a readback. Results match the canvas to within rounding.
import type { Frame, Gpu } from './types';
import type { TrackBlend } from './timeline';

/** Mode indices the shader switches on (the order of MODES). */
const MODES: TrackBlend[] = ['normal', 'screen', 'multiply', 'difference', 'exclusion', 'overlay', 'hard-light', 'lighter', 'hue', 'color-dodge'];

const FRAG = `
uniform sampler2D src1;
uniform float mode, alpha;
float lum(vec3 c) { return dot(c, vec3(0.3, 0.59, 0.11)); }
vec3 clipColor(vec3 c) {
  float l = lum(c), n = min(min(c.r, c.g), c.b), x = max(max(c.r, c.g), c.b);
  if (n < 0.0) c = l + (c - l) * l / (l - n);
  if (x > 1.0) c = l + (c - l) * (1.0 - l) / (x - l);
  return c;
}
vec3 setLum(vec3 c, float l) { return clipColor(c + (l - lum(c))); }
float sat(vec3 c) { return max(max(c.r, c.g), c.b) - min(min(c.r, c.g), c.b); }
vec3 setSat(vec3 c, float s) {
  float mx = max(max(c.r, c.g), c.b), mn = min(min(c.r, c.g), c.b);
  return mx > mn ? (c - mn) * s / (mx - mn) : vec3(0.0);
}
float hardLight(float b, float s) { return s <= 0.5 ? b * 2.0 * s : b + (2.0 * s - 1.0) - b * (2.0 * s - 1.0); }
vec3 blend(vec3 b, vec3 s, int m) {
  if (m == 1) return b + s - b * s;
  if (m == 2) return b * s;
  if (m == 3) return abs(b - s);
  if (m == 4) return b + s - 2.0 * b * s;
  if (m == 5) return vec3(hardLight(s.r, b.r), hardLight(s.g, b.g), hardLight(s.b, b.b));
  if (m == 6) return vec3(hardLight(b.r, s.r), hardLight(b.g, s.g), hardLight(b.b, s.b));
  if (m == 8) return setLum(setSat(s, sat(b)), lum(b));
  if (m == 9) {
    vec3 o;
    for (int i = 0; i < 3; i++) o[i] = b[i] == 0.0 ? 0.0 : s[i] >= 1.0 ? 1.0 : min(1.0, b[i] / (1.0 - s[i]));
    return o;
  }
  return s;
}
void main() {
  ivec2 p = px();
  vec4 S = texelFetch(src, p, 0), B = texelFetch(src1, p, 0);
  float as = S.a * alpha, ab = B.a;
  int m = int(mode);
  if (m == 7) {
    // 'lighter' is the canvas plus operator: premultiplied sum.
    float ao = min(1.0, as + ab);
    vec3 co = S.rgb * as + B.rgb * ab;
    o = vec4(ao > 0.0 ? min(co / ao, vec3(1.0)) : vec3(0.0), ao);
    return;
  }
  float ao = as + ab * (1.0 - as);
  vec3 co = (1.0 - as) * ab * B.rgb + as * ((1.0 - ab) * S.rgb + ab * blend(B.rgb, S.rgb, m));
  o = vec4(ao > 0.0 ? co / ao : vec3(0.0), ao);
}`;

/** `layer` over `acc` with a track blend and opacity, on the GPU. */
export function gpuComposite(gpu: Gpu, acc: Frame, layer: Frame, blend: TrackBlend, opacity: number): Frame {
  const b = gpu.upload(acc), l = gpu.upload(layer);
  const out = gpu.run(l, { id: 'blend', frag: FRAG }, { mode: Math.max(0, MODES.indexOf(blend)), alpha: Math.max(0, Math.min(1, opacity)) }, [], [b]);
  gpu.release(b);
  gpu.release(l);
  const img = gpu.download(out);
  gpu.release(out);
  return img;
}

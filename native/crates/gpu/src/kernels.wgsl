// The effect kernels, ported from packages/engine's WebGL shaders (effects/gpu.ts, blend.ts, transitions.ts) as
// compute shaders. Every kernel shares this prelude and is compiled with its own `kernel` entry (see lib.rs).
// Frames are straight-alpha RGBA8; textureLoad gives 0–1 floats; stores round to the nearest 8-bit value.

@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var dst: texture_storage_2d<rgba8unorm, write>;
struct Uniforms { v: array<vec4<f32>, 4> };
@group(0) @binding(2) var<uniform> u: Uniforms;
@group(0) @binding(3) var<storage, read> data: array<vec4<f32>>;
@group(0) @binding(4) var src1: texture_2d<f32>;
@group(0) @binding(5) var samp: sampler;

fn uf(i: u32) -> f32 { return u.v[i / 4u][i % 4u]; }
fn size() -> vec2<i32> { return vec2<i32>(textureDimensions(src)); }
fn sizef() -> vec2<f32> { return vec2<f32>(textureDimensions(src)); }
fn wrapi(v: i32, n: i32) -> i32 { return ((v % n) + n) % n; }
fn at(x: i32, y: i32) -> vec4<f32> { let s = size(); return textureLoad(src, vec2<i32>(wrapi(x, s.x), wrapi(y, s.y)), 0); }
fn texel(p: vec2<i32>) -> vec4<f32> { return textureLoad(src, p, 0); }
/// GLSL's mod: x − y·floor(x / y).
fn fmod(x: f32, y: f32) -> f32 { return x - y * floor(x / y); }

// ---------- rgb: uniforms rx, ry, bx, by ----------
fn k_rgb(p: vec2<i32>) -> vec4<f32> {
  let c = texel(p);
  return vec4<f32>(at(p.x - i32(uf(0u)), p.y - i32(uf(1u))).r, c.g, at(p.x - i32(uf(2u)), p.y - i32(uf(3u))).b, c.a);
}

// ---------- slices: data[row] = (hit, shift, band top); uniform mode ----------
fn k_slices(p: vec2<i32>) -> vec4<f32> {
  let b = data[p.y];
  let c = texel(p);
  let mode = uf(0u);
  if (b.x < 0.5) { return c; }
  let sh = i32(b.y);
  if (mode < 0.5) { return at(p.x - sh, p.y); }
  if (mode < 1.5) { return vec4<f32>(at(p.x - sh, p.y).r, c.g, at(p.x + sh, p.y).b, c.a); }
  return at(p.x - sh, i32(b.z));
}

// ---------- mirror: mode, seg, rot, zoom ----------
fn reflecti(v: f32, n: i32) -> i32 {
  let q = fmod(abs(v), f32(2 * n));
  let r = i32(q);
  return clamp(select(r, 2 * n - r - 1, r >= n), 0, n - 1);
}
fn k_mirror(p: vec2<i32>) -> vec4<f32> {
  let s = size();
  let m = i32(uf(0u));
  if (m == 5) {
    let cx = sizef().x / 2.0;
    let cy = sizef().y / 2.0;
    let wedge = 6.28318530718 / uf(1u);
    let dx = f32(p.x) - cx;
    let dy = f32(p.y) - cy;
    let r = length(vec2<f32>(dx, dy)) / uf(3u);
    var a = atan2(dy, dx) + uf(2u);
    a = fmod(a, wedge);
    if (a > wedge / 2.0) { a = wedge - a; }
    return textureLoad(src, vec2<i32>(reflecti(cx + r * cos(a), s.x), reflecti(cy + r * sin(a), s.y)), 0);
  }
  let hw = sizef().x / 2.0;
  let hh = sizef().y / 2.0;
  var sx = p.x;
  var sy = p.y;
  if (m == 0) { if (f32(p.x) >= hw) { sx = s.x - 1 - p.x; } }
  else if (m == 1) { if (f32(p.x) < hw) { sx = s.x - 1 - p.x; } }
  else if (m == 2) { if (f32(p.y) >= hh) { sy = s.y - 1 - p.y; } }
  else if (m == 3) { if (f32(p.y) < hh) { sy = s.y - 1 - p.y; } }
  else {
    if (f32(p.x) >= hw) { sx = s.x - 1 - p.x; }
    if (f32(p.y) >= hh) { sy = s.y - 1 - p.y; }
  }
  return textureLoad(src, vec2<i32>(sx, sy), 0);
}

// ---------- crush: block, levels, mono (pixelation averages up to 16×16 samples) ----------
fn k_crush(p: vec2<i32>) -> vec4<f32> {
  var c = texel(p);
  let bl = i32(uf(0u));
  if (bl > 1) {
    let b0 = (p / bl) * bl;
    let n = min(bl, 16);
    let st = max(1, bl / n);
    var sum = vec3<f32>(0.0);
    var cnt = 0.0;
    for (var j = 0; j < n; j++) {
      for (var i = 0; i < n; i++) {
        let q = min(b0 + vec2<i32>(i * st, j * st), size() - 1);
        sum += textureLoad(src, q, 0).rgb;
        cnt += 1.0;
      }
    }
    c = vec4<f32>(sum / cnt, c.a);
  }
  if (uf(2u) > 0.5) { c = vec4<f32>(vec3<f32>(dot(c.rgb, vec3<f32>(0.299, 0.587, 0.114))), c.a); }
  let levels = uf(1u);
  if (levels < 64.0) {
    let st = 1.0 / (levels - 1.0);
    c = vec4<f32>(floor(c.rgb / st + 0.5) * st, c.a);
  }
  return c;
}

// ---------- noise: grain, scan, spacing, mono, seed ----------
fn hash(h: vec3<u32>) -> f32 {
  var v = h * 1664525u + 1013904223u;
  v.x += v.y * v.z; v.y += v.z * v.x; v.z += v.x * v.y;
  v ^= v >> vec3<u32>(16u);
  v.x += v.y * v.z; v.y += v.z * v.x; v.z += v.x * v.y;
  return f32(v.x & 0xffffffu) / 16777216.0;
}
fn k_noise(p: vec2<i32>) -> vec4<f32> {
  let c = texel(p);
  let dark = select(1.0, 1.0 - uf(1u), p.y % i32(uf(2u)) == 0);
  let h = vec3<u32>(u32(p.x), u32(p.y), u32(uf(4u)));
  let g = uf(0u) * 140.0 / 255.0;
  var n = vec3<f32>(hash(h) - 0.5);
  if (uf(3u) < 0.5) { n = vec3<f32>(hash(h) - 0.5, hash(h + 7u) - 0.5, hash(h + 13u) - 0.5); }
  return vec4<f32>((c.rgb + n * g) * dark, c.a);
}

// ---------- wave: amount, len, phase, vertical ----------
fn k_wave(p: vec2<i32>) -> vec4<f32> {
  if (uf(3u) > 0.5) {
    return at(p.x, p.y - i32(floor(uf(0u) * sin(6.28318530718 * f32(p.x) / uf(1u) + uf(2u)) + 0.5)));
  }
  return at(p.x - i32(floor(uf(0u) * sin(6.28318530718 * f32(p.y) / uf(1u) + uf(2u)) + 0.5)), p.y);
}

// ---------- transform: ox, oy, zoom, rot, clear (bilinear, repeating) ----------
fn k_transform(p: vec2<i32>) -> vec4<f32> {
  let sz = sizef();
  let c = sz / 2.0;
  var q = vec2<f32>(f32(p.x) + 0.5, f32(p.y) + 0.5) - c;
  let s = sin(-uf(3u));
  let co = cos(-uf(3u));
  q = vec2<f32>(q.x * co - q.y * s, q.x * s + q.y * co) / uf(2u) + c - vec2<f32>(uf(0u), uf(1u));
  if (uf(4u) > 0.5 && (q.x < 0.0 || q.y < 0.0 || q.x >= sz.x || q.y >= sz.y)) { return vec4<f32>(0.0); }
  return textureSampleLevel(src, samp, q / sz, 0.0);
}

// ---------- datamosh: data[block] = (vx, vy, hit); uniforms block, blocks per row ----------
fn k_datamosh(p: vec2<i32>) -> vec4<f32> {
  let b = i32(uf(0u));
  let d = data[(p.y / b) * i32(uf(1u)) + p.x / b];
  if (d.z < 0.5 || (d.x == 0.0 && d.y == 0.0)) { return texel(p); }
  return at(p.x - i32(d.x), p.y - i32(d.y));
}

// ---------- blend: src = layer, src1 = composite below; mode, alpha ----------
fn lum(c: vec3<f32>) -> f32 { return dot(c, vec3<f32>(0.3, 0.59, 0.11)); }
fn clip_color(c0: vec3<f32>) -> vec3<f32> {
  var c = c0;
  let l = lum(c);
  let n = min(min(c.r, c.g), c.b);
  let x = max(max(c.r, c.g), c.b);
  if (n < 0.0) { c = l + (c - l) * l / (l - n); }
  if (x > 1.0) { c = l + (c - l) * (1.0 - l) / (x - l); }
  return c;
}
fn set_lum(c: vec3<f32>, l: f32) -> vec3<f32> { return clip_color(c + (l - lum(c))); }
fn sat(c: vec3<f32>) -> f32 { return max(max(c.r, c.g), c.b) - min(min(c.r, c.g), c.b); }
fn set_sat(c: vec3<f32>, s: f32) -> vec3<f32> {
  let mx = max(max(c.r, c.g), c.b);
  let mn = min(min(c.r, c.g), c.b);
  if (mx > mn) { return (c - mn) * s / (mx - mn); }
  return vec3<f32>(0.0);
}
fn hard_light(b: f32, s: f32) -> f32 { if (s <= 0.5) { return b * 2.0 * s; } return b + (2.0 * s - 1.0) - b * (2.0 * s - 1.0); }
fn blend_rgb(b: vec3<f32>, s: vec3<f32>, m: i32) -> vec3<f32> {
  if (m == 1) { return b + s - b * s; }
  if (m == 2) { return b * s; }
  if (m == 3) { return abs(b - s); }
  if (m == 4) { return b + s - 2.0 * b * s; }
  if (m == 5) { return vec3<f32>(hard_light(s.r, b.r), hard_light(s.g, b.g), hard_light(s.b, b.b)); }
  if (m == 6) { return vec3<f32>(hard_light(b.r, s.r), hard_light(b.g, s.g), hard_light(b.b, s.b)); }
  if (m == 8) { return set_lum(set_sat(s, sat(b)), lum(b)); }
  if (m == 9) {
    var o = vec3<f32>(0.0);
    for (var i = 0; i < 3; i++) {
      if (b[i] == 0.0) { o[i] = 0.0; } else if (s[i] >= 1.0) { o[i] = 1.0; } else { o[i] = min(1.0, b[i] / (1.0 - s[i])); }
    }
    return o;
  }
  return s;
}
fn k_blend(p: vec2<i32>) -> vec4<f32> {
  let S = texel(p);
  let B = textureLoad(src1, p, 0);
  let a_s = S.a * uf(1u);
  let a_b = B.a;
  let m = i32(uf(0u));
  if (m == 7) {
    let ao = min(1.0, a_s + a_b);
    let co = S.rgb * a_s + B.rgb * a_b;
    if (ao > 0.0) { return vec4<f32>(min(co / ao, vec3<f32>(1.0)), ao); }
    return vec4<f32>(0.0);
  }
  let ao = a_s + a_b * (1.0 - a_s);
  let co = (1.0 - a_s) * a_b * B.rgb + a_s * ((1.0 - a_b) * S.rgb + a_b * blend_rgb(B.rgb, S.rgb, m));
  if (ao > 0.0) { return vec4<f32>(co / ao, ao); }
  return vec4<f32>(0.0);
}

// ---------- transition mix: src = incoming, src1 = outgoing; t, mode (wipe), dir, soft ----------
fn k_mix(p: vec2<i32>) -> vec4<f32> {
  let A = textureLoad(src1, p, 0);
  let B = texel(p);
  let t = uf(0u);
  var w = t;
  if (uf(1u) > 0.5) {
    let dir = uf(2u);
    let soft = uf(3u);
    let vertical = dir > 1.5;
    let N = select(sizef().x, sizef().y, vertical);
    let n = select(f32(p.x), f32(p.y), vertical);
    let m = select(n, N - 1.0 - n, dir == 1.0 || dir == 3.0);
    let edge = t * (N + soft) - soft;
    w = clamp((edge + soft - m) / soft, 0.0, 1.0);
  }
  return A + (B - A) * w;
}

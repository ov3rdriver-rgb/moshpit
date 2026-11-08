// The segmenter's operators as compute kernels over f32 storage buffers (NHWC, batch of one). Every kernel binds the
// same layout: parameters (32 u32s; floats as their bits), up to three inputs (a, b, c) and the output.

struct Params { d: array<vec4<u32>, 8> }
@group(0) @binding(0) var<uniform> P: Params;
@group(0) @binding(1) var<storage, read> A: array<f32>;
@group(0) @binding(2) var<storage, read> B: array<f32>;
@group(0) @binding(3) var<storage, read> C: array<f32>;
@group(0) @binding(4) var<storage, read_write> O: array<f32>;

fn u(i: u32) -> u32 { return P.d[i / 4u][i % 4u]; }
fn f(i: u32) -> f32 { return bitcast<f32>(u(i)); }

// Fused activations (TensorFlow Lite's ActivationFunctionType order).
fn act(v: f32, a: u32) -> f32 {
  switch a {
    case 1u: { return max(v, 0.0); }
    case 2u: { return clamp(v, -1.0, 1.0); }
    case 3u: { return clamp(v, 0.0, 6.0); }
    case 4u: { return tanh(v); }
    default: { return v; }
  }
}

// Convolution (k×k, any stride; 1×1 too): one pixel and four output channels per invocation.
// u: 0 h, 1 w, 2 cin, 3 oh, 4 ow, 5 cout, 6 cout4 (weights padded to a multiple of 4), 7 ks, 8 stride, 9 pad y,
// 10 pad x, 11 act. B: weights [(ky·ks + kx)·cin + ci][cout4]; C: bias [cout4].
@compute @workgroup_size(64, 1, 1)
fn conv(@builtin(global_invocation_id) g: vec3<u32>) {
  let w = u(1u); let cin = u(2u); let oh = u(3u); let ow = u(4u); let cout = u(5u); let c4 = u(6u);
  let ks = u(7u); let st = u(8u);
  let p = g.x; let oc = g.y * 4u;
  if (p >= oh * ow || oc >= cout) { return; }
  let oy = p / ow; let ox = p % ow;
  var acc = vec4<f32>(C[oc], C[oc + 1u], C[oc + 2u], C[oc + 3u]);
  for (var ky = 0u; ky < ks; ky++) {
    let iy = i32(oy * st + ky) - i32(u(9u));
    if (iy < 0 || iy >= i32(u(0u))) { continue; }
    for (var kx = 0u; kx < ks; kx++) {
      let ix = i32(ox * st + kx) - i32(u(10u));
      if (ix < 0 || ix >= i32(w)) { continue; }
      let xi = (u32(iy) * w + u32(ix)) * cin;
      var wi = ((ky * ks + kx) * cin) * c4 + oc;
      for (var ci = 0u; ci < cin; ci++) {
        let x = A[xi + ci];
        acc += x * vec4<f32>(B[wi], B[wi + 1u], B[wi + 2u], B[wi + 3u]);
        wi += c4;
      }
    }
  }
  let a = u(11u);
  let o = p * cout + oc;
  O[o] = act(acc.x, a);
  if (oc + 1u < cout) { O[o + 1u] = act(acc.y, a); }
  if (oc + 2u < cout) { O[o + 2u] = act(acc.z, a); }
  if (oc + 3u < cout) { O[o + 3u] = act(acc.w, a); }
}

// Depthwise k×k: one output value per invocation. u: 0 h, 1 w, 2 c, 3 oh, 4 ow, 5 ks, 6 stride, 7 pad y, 8 pad x,
// 9 act. B: weights [tap][c]; C: bias [c].
@compute @workgroup_size(256, 1, 1)
fn depthwise(@builtin(global_invocation_id) g: vec3<u32>, @builtin(num_workgroups) nw: vec3<u32>) {
  let i = g.x + g.y * nw.x * 256u;
  let w = u(1u); let c = u(2u); let ow = u(4u); let ks = u(5u); let st = u(6u);
  if (i >= u(3u) * ow * c) { return; }
  let ch = i % c; let p = i / c; let oy = p / ow; let ox = p % ow;
  var acc = C[ch];
  for (var ky = 0u; ky < ks; ky++) {
    let iy = i32(oy * st + ky) - i32(u(7u));
    if (iy < 0 || iy >= i32(u(0u))) { continue; }
    for (var kx = 0u; kx < ks; kx++) {
      let ix = i32(ox * st + kx) - i32(u(8u));
      if (ix < 0 || ix >= i32(w)) { continue; }
      acc += A[(u32(iy) * w + u32(ix)) * c + ch] * B[(ky * ks + kx) * c + ch];
    }
  }
  O[i] = act(acc, u(9u));
}

// Elementwise a (+ or ×) b with broadcasting. u: 0 n, 1 rank, 2 op (0 add, 1 mul), 3 act, 4..10 out shape,
// 10..16 a strides, 16..22 b strides (0 where it repeats).
@compute @workgroup_size(256, 1, 1)
fn binary(@builtin(global_invocation_id) g: vec3<u32>, @builtin(num_workgroups) nw: vec3<u32>) {
  let i = g.x + g.y * nw.x * 256u;
  if (i >= u(0u)) { return; }
  let r = u(1u);
  var rem = i; var ia = 0u; var ib = 0u;
  for (var d = r; d > 0u; d--) {
    let n = u(3u + d);
    let c = rem % n; rem = rem / n;
    ia += c * u(9u + d); ib += c * u(15u + d);
  }
  var v = A[ia] + B[ib];
  if (u(2u) == 1u) { v = A[ia] * B[ib]; }
  O[i] = act(v, u(3u));
}

// Permute axes. u: 0 n, 1 rank, 4..10 out shape, 10..16 the input stride of each output axis.
@compute @workgroup_size(256, 1, 1)
fn transpose(@builtin(global_invocation_id) g: vec3<u32>, @builtin(num_workgroups) nw: vec3<u32>) {
  let i = g.x + g.y * nw.x * 256u;
  if (i >= u(0u)) { return; }
  var rem = i; var src = 0u;
  for (var d = u(1u); d > 0u; d--) {
    let n = u(3u + d);
    src += (rem % n) * u(9u + d); rem = rem / n;
  }
  O[i] = A[src];
}

// Softmax over the last axis, times beta. u: 0 rows, 1 row length, 2 beta.
@compute @workgroup_size(64, 1, 1)
fn softmax(@builtin(global_invocation_id) g: vec3<u32>) {
  let r = g.x; let n = u(1u);
  if (r >= u(0u)) { return; }
  let b = f(2u);
  var m = -3.4e38;
  for (var j = 0u; j < n; j++) { m = max(m, A[r * n + j]); }
  var s = 0.0;
  for (var j = 0u; j < n; j++) { let e = exp((A[r * n + j] - m) * b); O[r * n + j] = e; s += e; }
  for (var j = 0u; j < n; j++) { O[r * n + j] = O[r * n + j] / s; }
}

// Sum over axes. u: 0 out n, 1 rank, 2 reduced count, 4..10 kept shape (1 on reduced axes), 10..16 input strides,
// 16..22 reduced shape (1 on kept axes).
@compute @workgroup_size(64, 1, 1)
fn sum(@builtin(global_invocation_id) g: vec3<u32>, @builtin(num_workgroups) nw: vec3<u32>) {
  let i = g.x + g.y * nw.x * 64u;
  if (i >= u(0u)) { return; }
  let r = u(1u);
  var rem = i; var base = 0u;
  for (var d = r; d > 0u; d--) { let n = u(3u + d); base += (rem % n) * u(9u + d); rem = rem / n; }
  var s = 0.0;
  for (var j = 0u; j < u(2u); j++) {
    var jr = j; var off = 0u;
    for (var d = r; d > 0u; d--) { let n = u(15u + d); off += (jr % n) * u(9u + d); jr = jr / n; }
    s += A[base + off];
  }
  O[i] = s;
}

// TensorFlow Lite's RESIZE_BILINEAR / RESIZE_NEAREST_NEIGHBOR. u: 0 h, 1 w, 2 c, 3 oh, 4 ow, 5 align corners,
// 6 half-pixel centres, 7 bilinear, 8 scale y, 9 scale x (float bits).
@compute @workgroup_size(256, 1, 1)
fn resize(@builtin(global_invocation_id) g: vec3<u32>, @builtin(num_workgroups) nw: vec3<u32>) {
  let i = g.x + g.y * nw.x * 256u;
  let h = u(0u); let w = u(1u); let c = u(2u); let ow = u(4u);
  if (i >= u(3u) * ow * c) { return; }
  let k = i % c; let p = i / c; let oy = p / ow; let ox = p % ow;
  let sy = f(8u); let sx = f(9u); let align = u(5u) == 1u; let half = u(6u) == 1u;
  if (u(7u) == 1u) {
    var fy = f32(oy) * sy; var fx = f32(ox) * sx;
    if (half) { fy = (f32(oy) + 0.5) * sy - 0.5; fx = (f32(ox) + 0.5) * sx - 0.5; }
    let y0 = min(u32(max(floor(fy), 0.0)), h - 1u); let x0 = min(u32(max(floor(fx), 0.0)), w - 1u);
    let y1 = min(u32(max(ceil(fy), 0.0)), h - 1u); let x1 = min(u32(max(ceil(fx), 0.0)), w - 1u);
    let dy = fy - floor(fy); let dx = fx - floor(fx);
    let a = A[(y0 * w + x0) * c + k]; let b = A[(y0 * w + x1) * c + k];
    let cc = A[(y1 * w + x0) * c + k]; let d = A[(y1 * w + x1) * c + k];
    let top = a + (b - a) * dx; let bot = cc + (d - cc) * dx;
    O[i] = top + (bot - top) * dy;
  } else {
    var off = 0.0;
    if (half) { off = 0.5; }
    var iy = u32(floor((f32(oy) + off) * sy)); var ix = u32(floor((f32(ox) + off) * sx));
    if (align) { iy = u32(round(f32(oy) * sy)); ix = u32(round(f32(ox) * sx)); }
    O[i] = A[(min(iy, h - 1u) * w + min(ix, w - 1u)) * c + k];
  }
}

// Transposed convolution, as a gather: one output value per invocation. u: 0 h, 1 w, 2 cin, 3 oh, 4 ow, 5 cout,
// 6 kh, 7 kw, 8 stride y, 9 stride x, 10 pad y, 11 pad x, 12 act. B: weights [ci][(ky·kw + kx)·cout + o]; C: bias.
@compute @workgroup_size(256, 1, 1)
fn tconv(@builtin(global_invocation_id) g: vec3<u32>, @builtin(num_workgroups) nw: vec3<u32>) {
  let i = g.x + g.y * nw.x * 256u;
  let h = u(0u); let w = u(1u); let cin = u(2u); let ow = u(4u); let cout = u(5u); let kh = u(6u); let kw = u(7u);
  let sy = u(8u); let sx = u(9u);
  if (i >= u(3u) * ow * cout) { return; }
  let o = i % cout; let p = i / cout; let oy = p / ow; let ox = p % ow;
  var acc = C[o];
  for (var ky = 0u; ky < kh; ky++) {
    let ty = i32(oy + u(10u)) - i32(ky);
    if (ty < 0 || ty % i32(sy) != 0) { continue; }
    let iy = u32(ty) / sy;
    if (iy >= h) { continue; }
    for (var kx = 0u; kx < kw; kx++) {
      let tx = i32(ox + u(11u)) - i32(kx);
      if (tx < 0 || tx % i32(sx) != 0) { continue; }
      let ix = u32(tx) / sx;
      if (ix >= w) { continue; }
      let xi = (iy * w + ix) * cin;
      for (var ci = 0u; ci < cin; ci++) {
        acc += A[xi + ci] * B[ci * kh * kw * cout + (ky * kw + kx) * cout + o];
      }
    }
  }
  O[i] = act(acc, u(12u));
}

// A 1×1, stride-1 convolution as a tiled matrix multiply: (pixels × cin) · (cin × cout4). Each 16×16 workgroup
// makes a 64-pixel × 64-channel tile, 4×4 per invocation, staging 16-wide slices of both operands in workgroup
// memory. Same parameters as conv (3 is the pixel count, 4 is 1).
var<workgroup> TA: array<f32, 1024>;
var<workgroup> TB: array<f32, 1024>;

@compute @workgroup_size(16, 16, 1)
fn pointwise(@builtin(local_invocation_id) l: vec3<u32>, @builtin(workgroup_id) wg: vec3<u32>) {
  let k = u(2u); let m = u(3u); let cout = u(5u); let c4 = u(6u);
  let row0 = wg.x * 64u; let col0 = wg.y * 64u;
  let tid = l.y * 16u + l.x;
  var acc0 = vec4<f32>(0.0); var acc1 = vec4<f32>(0.0); var acc2 = vec4<f32>(0.0); var acc3 = vec4<f32>(0.0);
  for (var k0 = 0u; k0 < k; k0 += 16u) {
    for (var i = 0u; i < 4u; i++) {
      let idx = tid + i * 256u;
      let r = idx / 16u; let c = idx % 16u;
      var va = 0.0;
      if (row0 + r < m && k0 + c < k) { va = A[(row0 + r) * k + k0 + c]; }
      TA[idx] = va;
      let rb = idx / 64u; let cb = idx % 64u;
      var vb = 0.0;
      if (k0 + rb < k && col0 + cb < c4) { vb = B[(k0 + rb) * c4 + col0 + cb]; }
      TB[idx] = vb;
    }
    workgroupBarrier();
    for (var kk = 0u; kk < 16u; kk++) {
      let b = vec4<f32>(TB[kk * 64u + l.x * 4u], TB[kk * 64u + l.x * 4u + 1u], TB[kk * 64u + l.x * 4u + 2u], TB[kk * 64u + l.x * 4u + 3u]);
      acc0 += TA[(l.y * 4u) * 16u + kk] * b;
      acc1 += TA[(l.y * 4u + 1u) * 16u + kk] * b;
      acc2 += TA[(l.y * 4u + 2u) * 16u + kk] * b;
      acc3 += TA[(l.y * 4u + 3u) * 16u + kk] * b;
    }
    workgroupBarrier();
  }
  let a = u(11u);
  let c0 = col0 + l.x * 4u;
  for (var i = 0u; i < 4u; i++) {
    let r = row0 + l.y * 4u + i;
    if (r >= m) { break; }
    var v = acc0;
    if (i == 1u) { v = acc1; } else if (i == 2u) { v = acc2; } else if (i == 3u) { v = acc3; }
    for (var j = 0u; j < 4u; j++) {
      let c = c0 + j;
      if (c < cout) { O[r * cout + c] = act(v[j] + C[c], a); }
    }
  }
}

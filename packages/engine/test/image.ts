import type { Frame } from '../src/types';

export async function loadPng(url: string): Promise<Frame> {
  const bm = await createImageBitmap(await (await fetch(url)).blob());
  const c = new OffscreenCanvas(bm.width, bm.height), x = c.getContext('2d')!;
  x.drawImage(bm, 0, 0);
  const d = x.getImageData(0, 0, c.width, c.height);
  return { width: d.width, height: d.height, data: d.data };
}

/** Premultiplied copy, so fully transparent pixels compare equal whatever their RGB. */
function premul(f: Frame) {
  const o = new Float32Array(f.data.length);
  for (let i = 0; i < o.length; i += 4) {
    const a = f.data[i + 3] / 255;
    o[i] = f.data[i] * a; o[i + 1] = f.data[i + 1] * a; o[i + 2] = f.data[i + 2] * a; o[i + 3] = f.data[i + 3];
  }
  return o;
}

/** Mean absolute channel delta (0-255) and mean SSIM over 8×8 windows of luma + alpha. */
export function compare(a: Frame, b: Frame) {
  if (a.width !== b.width || a.height !== b.height) return { delta: 255, ssim: 0 };
  const A = premul(a), B = premul(b), W = a.width, H = a.height;
  let sum = 0;
  for (let i = 0; i < A.length; i++) sum += Math.abs(A[i] - B[i]);
  const ch = (P: Float32Array, c: 'l' | 'a') => {
    const o = new Float32Array(W * H);
    for (let i = 0, j = 0; j < o.length; i += 4, j++) o[j] = c === 'a' ? P[i + 3] : P[i] * 0.299 + P[i + 1] * 0.587 + P[i + 2] * 0.114;
    return o;
  };
  const ssim = (X: Float32Array, Y: Float32Array) => {
    const C1 = (0.01 * 255) ** 2, C2 = (0.03 * 255) ** 2;
    let tot = 0, n = 0;
    for (let y0 = 0; y0 + 8 <= H; y0 += 4)
      for (let x0 = 0; x0 + 8 <= W; x0 += 4) {
        let mx = 0, my = 0;
        for (let y = y0; y < y0 + 8; y++) for (let x = x0; x < x0 + 8; x++) { mx += X[y * W + x]; my += Y[y * W + x]; }
        mx /= 64; my /= 64;
        let vx = 0, vy = 0, cv = 0;
        for (let y = y0; y < y0 + 8; y++)
          for (let x = x0; x < x0 + 8; x++) { const dx = X[y * W + x] - mx, dy = Y[y * W + x] - my; vx += dx * dx; vy += dy * dy; cv += dx * dy; }
        vx /= 63; vy /= 63; cv /= 63;
        tot += ((2 * mx * my + C1) * (2 * cv + C2)) / ((mx * mx + my * my + C1) * (vx + vy + C2));
        n++;
      }
    return tot / n;
  };
  return { delta: sum / A.length, ssim: Math.min(ssim(ch(A, 'l'), ch(B, 'l')), ssim(ch(A, 'a'), ch(B, 'a'))) };
}

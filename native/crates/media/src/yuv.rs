//! RGBA8 to Y'CbCr for the encoders: BT.709, limited range (the files are tagged so). Fixed-point coefficients
//! (16 fractional bits), rows in parallel.

use rayon::prelude::*;

const KR: f64 = 0.2126;
const KB: f64 = 0.0722;
const KG: f64 = 1.0 - KR - KB;

/// Y' = (yr·R + yg·G + yb·B) >> 16 + offset, and the same for Cb, Cr, with the range scaling folded in.
struct Coef {
    y: [i32; 3],
    cb: [i32; 3],
    cr: [i32; 3],
}

fn coef(luma: f64, chroma: f64) -> Coef {
    let q = |v: f64| (v * 65536.0).round() as i32;
    let s = luma / 255.0;
    let c = chroma / 255.0;
    // Cb = (B − Y') / (2(1 − Kb)), Cr = (R − Y') / (2(1 − Kr)).
    let (db, dr) = (2.0 * (1.0 - KB), 2.0 * (1.0 - KR));
    Coef {
        y: [q(KR * s), q(KG * s), q(KB * s)],
        cb: [q(-KR / db * c), q(-KG / db * c), q((1.0 - KB) / db * c)],
        cr: [q((1.0 - KR) / dr * c), q(-KG / dr * c), q(-KB / dr * c)],
    }
}

#[inline]
fn dot(c: &[i32; 3], r: i32, g: i32, b: i32) -> i32 {
    c[0] * r + c[1] * g + c[2] * b
}

/// 8-bit 4:2:0 planes (alpha ignored); odd sizes take the last row and column as they are.
pub fn rgba_to_420_8(rgba: &[u8], w: usize, h: usize) -> (Vec<u8>, Vec<u8>, Vec<u8>) {
    let k = coef(219.0, 224.0);
    let (cw, ch) = (w.div_ceil(2), h.div_ceil(2));
    let mut y = vec![0u8; w * h];
    let (mut u, mut v) = (vec![0u8; cw * ch], vec![0u8; cw * ch]);
    let half = 1 << 15;
    y.par_chunks_mut(w).zip(rgba.par_chunks(w * 4)).for_each(|(out, row)| {
        for (o, p) in out.iter_mut().zip(row.chunks_exact(4)) {
            *o = (16 + ((dot(&k.y, p[0] as i32, p[1] as i32, p[2] as i32) + half) >> 16)).clamp(0, 255) as u8;
        }
    });
    u.par_chunks_mut(cw).zip(v.par_chunks_mut(cw)).enumerate().for_each(|(cy, (ur, vr))| {
        for cx in 0..cw {
            let (mut r, mut g, mut b, mut n) = (0i32, 0i32, 0i32, 0i32);
            for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let (px, py) = (cx * 2 + dx, cy * 2 + dy);
                if px < w && py < h {
                    let i = (py * w + px) * 4;
                    r += rgba[i] as i32;
                    g += rgba[i + 1] as i32;
                    b += rgba[i + 2] as i32;
                    n += 1;
                }
            }
            // The average of the samples' chroma, rounded.
            let div = n << 16;
            let round = |x: i32| if x >= 0 { (x + div / 2) / div } else { -((-x + div / 2) / div) };
            ur[cx] = (128 + round(dot(&k.cb, r, g, b))).clamp(0, 255) as u8;
            vr[cx] = (128 + round(dot(&k.cr, r, g, b))).clamp(0, 255) as u8;
        }
    });
    (y, u, v)
}

/// NV12 (the Y plane, then Cb and Cr interleaved), the same values as `rgba_to_420_8`, on the calling thread: it
/// feeds the hardware encoder while every core renders, where a parallel pass would wait on busy workers.
pub fn rgba_to_nv12(rgba: &[u8], w: usize, h: usize) -> Vec<u8> {
    let k = coef(219.0, 224.0);
    let (cw, ch) = (w.div_ceil(2), h.div_ceil(2));
    let mut out = vec![0u8; w * h + cw * ch * 2];
    let half = 1 << 15;
    let (yp, cp) = out.split_at_mut(w * h);
    for (o, p) in yp.iter_mut().zip(rgba.chunks_exact(4)) {
        *o = (16 + ((dot(&k.y, p[0] as i32, p[1] as i32, p[2] as i32) + half) >> 16)).clamp(0, 255) as u8;
    }
    for cy in 0..ch {
        let row = &mut cp[cy * cw * 2..(cy + 1) * cw * 2];
        for cx in 0..cw {
            let (mut r, mut g, mut b, mut n) = (0i32, 0i32, 0i32, 0i32);
            for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let (px, py) = (cx * 2 + dx, cy * 2 + dy);
                if px < w && py < h {
                    let i = (py * w + px) * 4;
                    r += rgba[i] as i32;
                    g += rgba[i + 1] as i32;
                    b += rgba[i + 2] as i32;
                    n += 1;
                }
            }
            // As rgba_to_420_8 rounds, with a shift when all four samples are there.
            let round = |x: i32| {
                if n == 4 {
                    if x >= 0 { (x + (1 << 17)) >> 18 } else { -((-x + (1 << 17)) >> 18) }
                } else {
                    let div = n << 16;
                    if x >= 0 { (x + div / 2) / div } else { -((-x + div / 2) / div) }
                }
            };
            row[cx * 2] = (128 + round(dot(&k.cb, r, g, b))).clamp(0, 255) as u8;
            row[cx * 2 + 1] = (128 + round(dot(&k.cr, r, g, b))).clamp(0, 255) as u8;
        }
    }
    out
}

/// 10-bit 4:4:4 planes and a 10-bit alpha plane (full range).
pub fn rgba_to_444_10(rgba: &[u8], w: usize, h: usize) -> (Vec<u16>, Vec<u16>, Vec<u16>, Vec<u16>) {
    let k = coef(876.0, 896.0);
    let n = w * h;
    let (mut y, mut u, mut v, mut a) = (vec![0u16; n], vec![0u16; n], vec![0u16; n], vec![0u16; n]);
    let half = 1 << 15;
    let q = |x: i32, off: i32| (off + ((x + half) >> 16)).clamp(0, 1023) as u16;
    y.par_chunks_mut(w)
        .zip(u.par_chunks_mut(w))
        .zip(v.par_chunks_mut(w))
        .zip(a.par_chunks_mut(w))
        .zip(rgba.par_chunks(w * 4))
        .for_each(|((((yr, ur), vr), ar), row)| {
            for (i, p) in row.chunks_exact(4).enumerate() {
                let (r, g, b) = (p[0] as i32, p[1] as i32, p[2] as i32);
                yr[i] = q(dot(&k.y, r, g, b), 64);
                ur[i] = q(dot(&k.cb, r, g, b), 512);
                vr[i] = q(dot(&k.cr, r, g, b), 512);
                ar[i] = ((p[3] as u32 * 1023 + 127) / 255) as u16;
            }
        });
    (y, u, v, a)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nv12_is_the_420_planes_interleaved() {
        for (w, h) in [(64usize, 48usize), (37, 23), (1, 1)] {
            let mut s = 12345u32;
            let rgba: Vec<u8> = (0..w * h * 4).map(|_| { s = s.wrapping_mul(1103515245).wrapping_add(12345); (s >> 16) as u8 }).collect();
            let (y, u, v) = rgba_to_420_8(&rgba, w, h);
            let mut want = y;
            for (a, b) in u.iter().zip(&v) {
                want.push(*a);
                want.push(*b);
            }
            assert_eq!(rgba_to_nv12(&rgba, w, h), want, "{w}x{h}");
        }
    }
}
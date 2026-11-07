//! RGBA8 to Y'CbCr for the encoders: BT.709, limited range (the files are tagged so).

const KR: f64 = 0.2126;
const KB: f64 = 0.0722;
const KG: f64 = 1.0 - KR - KB;

/// Y', Cb, Cr of a pixel, each 0–1 before range scaling (Cb, Cr centred on 0).
#[inline]
fn ycc(r: u8, g: u8, b: u8) -> (f64, f64, f64) {
    let (r, g, b) = (r as f64 / 255.0, g as f64 / 255.0, b as f64 / 255.0);
    let y = KR * r + KG * g + KB * b;
    (y, (b - y) / (2.0 * (1.0 - KB)), (r - y) / (2.0 * (1.0 - KR)))
}

/// 8-bit 4:2:0 planes (alpha ignored); odd sizes take the last row and column as they are.
pub fn rgba_to_420_8(rgba: &[u8], w: usize, h: usize) -> (Vec<u8>, Vec<u8>, Vec<u8>) {
    let (cw, ch) = (w.div_ceil(2), h.div_ceil(2));
    let mut y = vec![0u8; w * h];
    let (mut u, mut v) = (vec![0u8; cw * ch], vec![0u8; cw * ch]);
    let q = |x: f64, lo: f64, span: f64| (lo + x * span).round().clamp(0.0, 255.0) as u8;
    for py in 0..h {
        for px in 0..w {
            let i = (py * w + px) * 4;
            y[py * w + px] = q(ycc(rgba[i], rgba[i + 1], rgba[i + 2]).0, 16.0, 219.0);
        }
    }
    for cy in 0..ch {
        for cx in 0..cw {
            let (mut sb, mut sr, mut n) = (0.0, 0.0, 0.0);
            for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let (px, py) = (cx * 2 + dx, cy * 2 + dy);
                if px < w && py < h {
                    let i = (py * w + px) * 4;
                    let (_, b, r) = ycc(rgba[i], rgba[i + 1], rgba[i + 2]);
                    sb += b;
                    sr += r;
                    n += 1.0;
                }
            }
            u[cy * cw + cx] = q(sb / n, 128.0, 224.0);
            v[cy * cw + cx] = q(sr / n, 128.0, 224.0);
        }
    }
    (y, u, v)
}

/// 10-bit 4:4:4 planes and a 10-bit alpha plane (full range).
pub fn rgba_to_444_10(rgba: &[u8], w: usize, h: usize) -> (Vec<u16>, Vec<u16>, Vec<u16>, Vec<u16>) {
    let n = w * h;
    let (mut y, mut u, mut v, mut a) = (vec![0u16; n], vec![0u16; n], vec![0u16; n], vec![0u16; n]);
    let q = |x: f64, lo: f64, span: f64| (lo + x * span).round().clamp(0.0, 1023.0) as u16;
    for i in 0..n {
        let (yy, b, r) = ycc(rgba[i * 4], rgba[i * 4 + 1], rgba[i * 4 + 2]);
        y[i] = q(yy, 64.0, 876.0);
        u[i] = q(b, 512.0, 896.0);
        v[i] = q(r, 512.0, 896.0);
        a[i] = ((rgba[i * 4 + 3] as u32 * 1023 + 127) / 255) as u16;
    }
    (y, u, v, a)
}

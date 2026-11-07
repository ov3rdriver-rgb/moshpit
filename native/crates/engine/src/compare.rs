//! The parity measure the TypeScript golden tests use (test/image.ts): mean absolute channel delta (0–255) on
//! premultiplied pixels, and the lower of the luma and alpha mean SSIMs over 8×8 windows (stride 4).

use crate::frame::Frame;

#[derive(Clone, Copy, Debug)]
pub struct Diff {
    pub delta: f64,
    pub ssim: f64,
}

fn premul(f: &Frame) -> Vec<f32> {
    let mut o = vec![0f32; f.data.len()];
    for i in (0..o.len()).step_by(4) {
        let a = f.data[i + 3] as f32 / 255.0;
        o[i] = f.data[i] as f32 * a;
        o[i + 1] = f.data[i + 1] as f32 * a;
        o[i + 2] = f.data[i + 2] as f32 * a;
        o[i + 3] = f.data[i + 3] as f32;
    }
    o
}

pub fn compare(a: &Frame, b: &Frame) -> Diff {
    if a.width != b.width || a.height != b.height {
        return Diff { delta: 255.0, ssim: 0.0 };
    }
    let (pa, pb) = (premul(a), premul(b));
    let (w, h) = (a.width, a.height);
    let sum: f64 = pa.iter().zip(&pb).map(|(x, y)| (x - y).abs() as f64).sum();
    let ch = |p: &[f32], alpha: bool| -> Vec<f32> {
        (0..w * h)
            .map(|j| {
                let i = j * 4;
                if alpha { p[i + 3] } else { p[i] * 0.299 + p[i + 1] * 0.587 + p[i + 2] * 0.114 }
            })
            .collect()
    };
    let ssim = |x: &[f32], y: &[f32]| -> f64 {
        let c1 = (0.01f64 * 255.0).powi(2);
        let c2 = (0.03f64 * 255.0).powi(2);
        let (mut tot, mut n) = (0.0, 0.0);
        let mut y0 = 0;
        while y0 + 8 <= h {
            let mut x0 = 0;
            while x0 + 8 <= w {
                let (mut mx, mut my) = (0.0f64, 0.0f64);
                for yy in y0..y0 + 8 {
                    for xx in x0..x0 + 8 {
                        mx += x[yy * w + xx] as f64;
                        my += y[yy * w + xx] as f64;
                    }
                }
                mx /= 64.0;
                my /= 64.0;
                let (mut vx, mut vy, mut cv) = (0.0, 0.0, 0.0);
                for yy in y0..y0 + 8 {
                    for xx in x0..x0 + 8 {
                        let dx = x[yy * w + xx] as f64 - mx;
                        let dy = y[yy * w + xx] as f64 - my;
                        vx += dx * dx;
                        vy += dy * dy;
                        cv += dx * dy;
                    }
                }
                vx /= 63.0;
                vy /= 63.0;
                cv /= 63.0;
                tot += ((2.0 * mx * my + c1) * (2.0 * cv + c2)) / ((mx * mx + my * my + c1) * (vx + vy + c2));
                n += 1.0;
                x0 += 4;
            }
            y0 += 4;
        }
        tot / n
    };
    let s = ssim(&ch(&pa, false), &ch(&pb, false)).min(ssim(&ch(&pa, true), &ch(&pb, true)));
    Diff { delta: sum / pa.len() as f64, ssim: s }
}

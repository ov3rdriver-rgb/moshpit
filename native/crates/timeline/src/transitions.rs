//! Transitions on edit points (transitions.ts): rendered over the first frames of the clip after a cut, the
//! outgoing clip playing on underneath. A pure function of the two pictures, the frame index and the seed.

use engine::effects::motion::motion_field;
use engine::frame::u8c;
use engine::rng::{Rng, hash_str};
use engine::util::{js_round, wrap};
use engine::Frame;
use engine::gpu::Gpu;
use modulate::Transition;

/// Transitions that build on their own previous frame.
pub fn transition_memory(kind: &str) -> bool {
    kind == "bleed" || kind == "slitscan"
}

/// One frame of a transition, `i` frames after the cut: `a` is the outgoing clip played on, `b` the incoming one,
/// `prev` the transition's own previous frame and `b_prev` the incoming clip's previous frame. A missing picture
/// shows the other one.
#[allow(clippy::too_many_arguments)]
pub fn render_transition(tr: &Transition, a: Option<Frame>, b: Option<Frame>, prev: Option<&Frame>, b_prev: Option<&Frame>, i: f64, seed: u32, gpu: Option<&dyn Gpu>) -> Option<Frame> {
    let (a, b) = match (a, b) {
        (Some(a), Some(b)) => (a, b),
        (a, b) => return b.or(a),
    };
    let (w, h) = (b.width, b.height);
    let l = tr.length.max(1.0);
    let t = ((i + 1.0) / l).min(1.0);
    if a.width != w || a.height != h {
        return Some(b);
    }
    let dir = tr.dir.as_deref().unwrap_or("right");
    if let Some(g) = gpu.filter(|_| tr.kind == "dissolve" || tr.kind == "wipe") {
        let vertical = dir == "down" || dir == "up";
        let soft = ((if vertical { h } else { w }) as f64 * 0.1).max(1.0);
        let d = ["right", "left", "down", "up"].iter().position(|x| *x == dir).unwrap_or(0);
        if let Some(f) = g.transition_mix(&a, &b, tr.kind == "wipe", t, d, soft) {
            return Some(f);
        }
    }
    let (ad, bd) = (&a.data, &b.data);
    let mut out = vec![0u8; w * h * 4];
    match tr.kind.as_str() {
        "dissolve" => {
            for j in 0..out.len() {
                out[j] = u8c(ad[j] as f64 + (bd[j] as f64 - ad[j] as f64) * t);
            }
        }
        "wipe" => {
            let vertical = dir == "down" || dir == "up";
            let n_len = if vertical { h } else { w };
            let soft = (n_len as f64 * 0.1).max(1.0);
            let edge = t * (n_len as f64 + soft) - soft;
            let wgt: Vec<f32> = (0..n_len)
                .map(|n| {
                    let m = if dir == "left" || dir == "up" { n_len - 1 - n } else { n } as f64;
                    ((edge + soft - m) / soft).clamp(0.0, 1.0) as f32
                })
                .collect();
            for y in 0..h {
                for x in 0..w {
                    let j = (y * w + x) * 4;
                    let wt = wgt[if vertical { y } else { x }] as f64;
                    for c in 0..4 {
                        out[j + c] = u8c(ad[j + c] as f64 + (bd[j + c] as f64 - ad[j + c] as f64) * wt);
                    }
                }
            }
        }
        "stutter" => {
            let p = js_round(l / 4.0).max(2.0);
            let phase = i % p;
            return Some(if phase < js_round(p * t) { b } else { a });
        }
        "bleed" => {
            let from = prev.filter(|p| p.width == w && p.height == h).unwrap_or(&a);
            let rf = b_prev.filter(|p| p.width == w && p.height == h).unwrap_or(from);
            let k = w.max(h) as f64 / 1024.0;
            let bk = js_round(16.0 * k).max(2.0) as usize;
            let r = js_round(16.0 * k).max(1.0) as usize;
            let s = js_round(bk as f64 / 4.0).max(1.0) as usize;
            let field = motion_field(rf, &b, bk, r, s);
            let mut pick = Rng::new(hash_str(&format!("{seed}:{}", model::jsnum::to_js_string(i))));
            let refresh = t * t;
            let old = &from.data;
            let mut bi = 0;
            let mut by = 0;
            while by < h {
                let mut bx = 0;
                while bx < w {
                    let fresh = i == l - 1.0 || pick.next() < refresh;
                    let mx = js_round(field[bi * 2] as f64 * s as f64) as i64;
                    let my = js_round(field[bi * 2 + 1] as f64 * s as f64) as i64;
                    let bw = bk.min(w - bx);
                    let sx = wrap(bx as i64 + mx, w as i64) as usize;
                    let split = bw.min(w - sx);
                    for y in by..h.min(by + bk) {
                        let d = (y * w + bx) * 4;
                        if fresh {
                            out[d..d + bw * 4].copy_from_slice(&bd[d..d + bw * 4]);
                        } else {
                            let row = wrap(y as i64 + my, h as i64) as usize * w;
                            out[d..d + split * 4].copy_from_slice(&old[(row + sx) * 4..(row + sx + split) * 4]);
                            if split < bw {
                                out[d + split * 4..d + bw * 4].copy_from_slice(&old[row * 4..(row + bw - split) * 4]);
                            }
                        }
                    }
                    bx += bk;
                    bi += 1;
                }
                by += bk;
            }
        }
        "slitscan" => {
            let from = prev.filter(|p| p.width == w && p.height == h).unwrap_or(&a);
            let vertical = dir == "down" || dir == "up";
            let n_len = if vertical { h } else { w };
            let n0 = ((i / l) * n_len as f64).floor();
            let n1 = (n0 + 1.0).max((t * n_len as f64).floor());
            let pick = |n: usize| -> &Vec<u8> {
                let m = if dir == "left" || dir == "up" { n_len - 1 - n } else { n } as f64;
                if m < n0 {
                    &from.data
                } else if m < n1 {
                    bd
                } else {
                    ad
                }
            };
            if vertical {
                for y in 0..h {
                    let r = y * w * 4;
                    out[r..r + w * 4].copy_from_slice(&pick(y)[r..r + w * 4]);
                }
            } else {
                let cols: Vec<&Vec<u8>> = (0..w).map(pick).collect();
                for y in 0..h {
                    for x in 0..w {
                        let j = (y * w + x) * 4;
                        out[j..j + 4].copy_from_slice(&cols[x][j..j + 4]);
                    }
                }
            }
        }
        _ => return Some(b),
    }
    Some(Frame::from_data(w, h, out))
}

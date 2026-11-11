//! Colours from a picture: five colours taken from an image or video frame in the bin (album art, say), put on
//! the colour settings of the target chain, so the glitch matches the record.

use crate::Snap;
use engine::params::Kind;
use serde_json::{Value, json};

/// Five colours of a picture, darkest first (k-means over a small copy, started from brightness quantiles so the
/// same picture always gives the same colours).
pub fn extract(f: &engine::Frame) -> Vec<[u8; 3]> {
    let step = ((f.width * f.height) as f64 / 4096.0).sqrt().max(1.0) as usize;
    let mut px: Vec<[f64; 3]> = vec![];
    for y in (0..f.height).step_by(step) {
        for x in (0..f.width).step_by(step) {
            let i = (y * f.width + x) * 4;
            if f.data[i + 3] >= 128 {
                px.push([f.data[i] as f64, f.data[i + 1] as f64, f.data[i + 2] as f64]);
            }
        }
    }
    if px.is_empty() {
        return vec![[0, 0, 0]; 5];
    }
    let lum = |c: &[f64; 3]| 0.299 * c[0] + 0.587 * c[1] + 0.114 * c[2];
    px.sort_by(|a, b| lum(a).total_cmp(&lum(b)));
    let k = 5;
    let mut centres: Vec<[f64; 3]> = (0..k).map(|i| px[((i as f64 + 0.5) / k as f64 * px.len() as f64) as usize % px.len()]).collect();
    for _ in 0..10 {
        let mut sum = vec![[0.0; 3]; k];
        let mut n = vec![0usize; k];
        for p in &px {
            let d = |c: &[f64; 3]| (0..3).map(|j| (p[j] - c[j]).powi(2)).sum::<f64>();
            let best = (0..k).min_by(|a, b| d(&centres[*a]).total_cmp(&d(&centres[*b]))).unwrap();
            for j in 0..3 {
                sum[best][j] += p[j];
            }
            n[best] += 1;
        }
        for i in 0..k {
            if n[i] > 0 {
                centres[i] = [sum[i][0] / n[i] as f64, sum[i][1] / n[i] as f64, sum[i][2] / n[i] as f64];
            }
        }
    }
    centres.sort_by(|a, b| lum(a).total_cmp(&lum(b)));
    centres.iter().map(|c| [c[0].round() as u8, c[1].round() as u8, c[2].round() as u8]).collect()
}

pub fn hex(c: [u8; 3]) -> String {
    format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
}

/// The most colourful of them (for tints and tracked colours).
fn vivid(p: &[[u8; 3]]) -> [u8; 3] {
    let sat = |c: &[u8; 3]| {
        let (mx, mn) = (*c.iter().max().unwrap() as f64, *c.iter().min().unwrap() as f64);
        if mx == 0.0 { 0.0 } else { (mx - mn) / mx * (mx / 255.0).sqrt() }
    };
    *p.iter().max_by(|a, b| sat(a).total_cmp(&sat(b))).unwrap_or(&[255, 255, 255])
}

/// param.set commands putting the palette on the target chain's colour settings: shadows the darkest, highlights
/// the lightest, tints and tracked colours the most colourful, anything else the middle one.
pub fn commands(s: &Snap, p: &[[u8; 3]]) -> Vec<(String, Value)> {
    if p.len() < 5 {
        return vec![];
    }
    let mut out = vec![];
    for fx in crate::shuffle::chain_of(s) {
        let Some(def) = engine::effects::effect(fx["type"].as_str().unwrap_or("")) else { continue };
        for d in def.params.iter().filter(|d| matches!(d.kind, Kind::Color { .. })) {
            let c = match d.key {
                "dark" => p[0],
                "light" => p[4],
                "tint" | "target" => vivid(p),
                _ => p[2],
            };
            out.push(("param.set".to_string(), json!({ "effect": fx["id"], "key": d.key, "value": hex(c) })));
        }
    }
    out
}

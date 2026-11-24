//! Pixel sort (native; replaces the TypeScript-era pixel sort): strips of pixels along any angle, wherever a
//! trigger value (luminosity, a channel, min, max, saturation, hue; from this picture or another source) falls
//! inside (or outside) two thresholds, reordered by a sort key. Strips can be broken by noise, capped and grouped
//! into blocks, offset, grown, stretched past their end, cycled, inverted or mirrored, feathered into the picture,
//! popped and blurred, sorted at a lower resolution, and output as the sorted pixels, a gradient, the first or last
//! pixel, a matte or a map.
//!
//! Every pixel belongs to exactly one line at the chosen angle (its rounded distance across the direction), lines
//! are ordered along the direction, cached per size and angle, and sorted in parallel. Randomness is hashed from
//! the seed, the line and the strip, so a frame renders the same on any thread.

use crate::effect::{Ctx, EffectDef};
use crate::frame::Frame;
use crate::params::*;
use crate::util::*;
use rayon::prelude::*;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

/// The lines of a w×h frame at an angle: `idx[start[i]..start[i + 1]]` are line i's pixels in order along it.
struct Lines {
    start: Vec<usize>,
    idx: Vec<u32>,
}

fn lines(w: usize, h: usize, angle: f64) -> Arc<Lines> {
    static CACHE: OnceLock<Mutex<HashMap<(usize, usize, i64), Arc<Lines>>>> = OnceLock::new();
    let key = (w, h, (angle.rem_euclid(360.0) * 10.0).round() as i64);
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Some(l) = cache.lock().unwrap_or_else(|e| e.into_inner()).get(&key) {
        return l.clone();
    }
    let a = (key.2 as f64 / 10.0).to_radians();
    let (c, s) = (a.cos(), a.sin());
    // Across (which line) and along (order in it), for every pixel.
    let across = |x: usize, y: usize| (-(x as f64) * s + y as f64 * c).round() as i64;
    let (mut lo, mut hi) = (i64::MAX, i64::MIN);
    for (x, y) in [(0, 0), (w - 1, 0), (0, h - 1), (w - 1, h - 1)] {
        lo = lo.min(across(x, y));
        hi = hi.max(across(x, y));
    }
    let n = (hi - lo + 1) as usize;
    let mut counts = vec![0usize; n + 1];
    for y in 0..h {
        for x in 0..w {
            counts[(across(x, y) - lo) as usize + 1] += 1;
        }
    }
    for i in 0..n {
        counts[i + 1] += counts[i];
    }
    let start = counts.clone();
    let mut fill = counts;
    let mut idx = vec![0u32; w * h];
    for y in 0..h {
        for x in 0..w {
            let l = (across(x, y) - lo) as usize;
            idx[fill[l]] = (y * w + x) as u32;
            fill[l] += 1;
        }
    }
    // Along each line.
    let along = |i: u32| {
        let (x, y) = ((i as usize % w) as f64, (i as usize / w) as f64);
        x * c + y * s
    };
    let mut parts: Vec<&mut [u32]> = vec![];
    let mut rest: &mut [u32] = &mut idx;
    for i in 0..n {
        let (a, b) = std::mem::take(&mut rest).split_at_mut(start[i + 1] - start[i]);
        parts.push(a);
        rest = b;
    }
    parts.par_iter_mut().for_each(|l| l.sort_unstable_by(|p, q| along(*p).total_cmp(&along(*q))));
    let made = Arc::new(Lines { start, idx });
    let mut c = cache.lock().unwrap_or_else(|e| e.into_inner());
    if c.len() > 32 {
        c.clear();
    }
    c.insert(key, made.clone());
    made
}

fn hash(a: u64, b: u64) -> f64 {
    let mut x = a.wrapping_mul(0x9e3779b97f4a7c15) ^ b.wrapping_add(0x632be59bd9b4e019).wrapping_mul(0xbf58476d1ce4e5b9);
    x ^= x >> 31;
    x = x.wrapping_mul(0x94d049bb133111eb);
    x ^= x >> 29;
    (x >> 11) as f64 / (1u64 << 53) as f64
}

/// Smooth value noise, `octaves` deep, about -1..1.
fn noise(x: f64, y: f64, octaves: usize, seed: u64) -> f64 {
    let lat = |xi: i64, yi: i64, o: u64| hash(seed ^ (o * 7919), ((xi as u64) << 32) ^ (yi as u64 & 0xffff_ffff)) * 2.0 - 1.0;
    let (mut sum, mut amp, mut freq, mut norm) = (0.0, 1.0, 1.0, 0.0);
    for o in 0..octaves.max(1) {
        let (fx, fy) = (x * freq, y * freq);
        let (x0, y0) = (fx.floor(), fy.floor());
        let (tx, ty) = (fx - x0, fy - y0);
        let (sx, sy) = (tx * tx * (3.0 - 2.0 * tx), ty * ty * (3.0 - 2.0 * ty));
        let (xi, yi) = (x0 as i64, y0 as i64);
        let a = lat(xi, yi, o as u64) + (lat(xi + 1, yi, o as u64) - lat(xi, yi, o as u64)) * sx;
        let b = lat(xi, yi + 1, o as u64) + (lat(xi + 1, yi + 1, o as u64) - lat(xi, yi + 1, o as u64)) * sx;
        sum += (a + (b - a) * sy) * amp;
        norm += amp;
        amp *= 0.5;
        freq *= 2.0;
    }
    sum / norm
}

/// A pixel's value 0–1 by a key.
fn value(px: &[u8], key: &str) -> f64 {
    let (r, g, b) = (px[0] as f64 / 255.0, px[1] as f64 / 255.0, px[2] as f64 / 255.0);
    match key {
        "red" => r,
        "green" => g,
        "blue" => b,
        "minimum" => r.min(g).min(b),
        "maximum" => r.max(g).max(b),
        "saturation" => {
            let (mx, mn) = (r.max(g).max(b), r.min(g).min(b));
            if mx == 0.0 { 0.0 } else { (mx - mn) / mx }
        }
        "hue" => hsv(r * 255.0, g * 255.0, b * 255.0)[0] / 360.0,
        "xor" => ((px[0] ^ px[1] ^ px[2]) as f64) / 255.0,
        _ => 0.299 * r + 0.587 * g + 0.114 * b,
    }
}

/// Sort (key << 32 | pixel) values: short runs directly; long ones bucketed by the top 8 bits of the key first, so
/// a strip costs about its length rather than its length times its log.
fn bucket_sort(v: &mut [u64], tmp: &mut Vec<u64>) {
    if v.len() <= 64 {
        v.sort_unstable();
        return;
    }
    let mut counts = [0usize; 257];
    for x in v.iter() {
        counts[(x >> 56) as usize + 1] += 1;
    }
    for i in 0..256 {
        counts[i + 1] += counts[i];
    }
    let starts = counts;
    tmp.clear();
    tmp.resize(v.len(), 0);
    for x in v.iter() {
        let b = (x >> 56) as usize;
        tmp[counts[b]] = *x;
        counts[b] += 1;
    }
    for b in 0..256 {
        let (a, e) = (starts[b], starts[b + 1]);
        if e - a > 1 {
            tmp[a..e].sort_unstable();
        }
    }
    v.copy_from_slice(tmp);
}

/// `value` with the key chosen once.
fn key_fn(key: &str) -> fn(&[u8]) -> f64 {
    match key {
        "red" => |p| p[0] as f64 / 255.0,
        "green" => |p| p[1] as f64 / 255.0,
        "blue" => |p| p[2] as f64 / 255.0,
        "minimum" => |p| p[0].min(p[1]).min(p[2]) as f64 / 255.0,
        "maximum" => |p| p[0].max(p[1]).max(p[2]) as f64 / 255.0,
        "saturation" => |p| value(p, "saturation"),
        "hue" => |p| value(p, "hue"),
        "xor" => |p| (p[0] ^ p[1] ^ p[2]) as f64 / 255.0,
        _ => |p| (0.299 * p[0] as f64 + 0.587 * p[1] as f64 + 0.114 * p[2] as f64) / 255.0,
    }
}

/// Raw pointer for parallel writes: every line writes only its own pixels.
#[derive(Clone, Copy)]
struct Out(*mut u8);
unsafe impl Send for Out {}
unsafe impl Sync for Out {}

#[allow(clippy::too_many_arguments)]
fn sort_frame(img: &Frame, trig_src: &Frame, sort_src: &Frame, p: &Params, k: f64, seed: u64) -> Frame {
    let (w, h) = (img.width, img.height);
    let simple = p.is("mode", "simple");
    // Simple mode: just the threshold band, what it affects, and the angle.
    let adv = |key: &str, plain: f64| if simple { plain } else { p.num(key) };
    let advb = |key: &str, plain: bool| if simple { plain } else { p.bool(key) };
    let advs = |key: &str, plain: &'static str| -> String { if simple { plain.to_string() } else { p.str(key).to_string() } };
    let lines = lines(w, h, p.num("angle"));
    let (lo, hi) = (p.num("lo").min(p.num("hi")), p.num("lo").max(p.num("hi")));
    let inside = p.is("affect", "inside");
    let trigger = advs("trigger", "luminosity");
    let sort_by = advs("sortBy", "luminosity");
    let fill = advb("fill", true);
    let only = advs("where", "everywhere");
    let (namt, nscale, ncomplex) = (adv("noise", 0.0), (adv("noiseScale", 80.0) * k).max(1.0), adv("noiseDetail", 2.0) as usize);
    let (bw, bh) = ((adv("blockW", 0.0) * k).round() as usize, adv("blockH", 1.0).max(1.0) as usize);
    let (off, off_rand) = (adv("offset", 0.0) * k, adv("offsetRand", 0.0) * k);
    let growth = adv("growth", 1.0);
    let stretch = if advb("stretch", false) { adv("factor", 2.0) } else { 1.0 };
    let sorted_wins = advs("priority", "sorted") == "sorted";
    let (cycle, invert, mirror) = (adv("cycle", 0.0), advb("invert", false), advb("mirror", false));
    let (fstart, fend) = (adv("featherStart", 0.0), adv("featherEnd", 0.0));
    let (pop, pop_where) = (adv("pop", 0.0), advs("popWhere", "everywhere"));
    let blur = (adv("blur", 0.0) * k).round() as usize;
    let output = advs("output", "sorted");
    let keep_alpha = advb("keepAlpha", true);
    let mut out = img.clone();
    if output == "matte" || output == "map" {
        for px in out.data.chunks_exact_mut(4) {
            px[..3].copy_from_slice(&[0, 0, 0]);
        }
    }
    let src = &img.data;
    // Once per frame: which pixels are in the band (trigger with noise, the constraint, inside or outside), and
    // every pixel's sort key.
    let (tkey, skey) = (key_fn(&trigger), key_fn(&sort_by));
    // Noise is smooth: sampled on a coarse grid and interpolated.
    let ng = ((nscale / 6.0).floor() as usize).max(1);
    let (gw, gh) = (w / ng + 2, h / ng + 2);
    let grid: Vec<f64> = if namt > 0.0 { (0..gw * gh).into_par_iter().map(|i| noise(((i % gw) * ng) as f64 / nscale, ((i / gw) * ng) as f64 / nscale, ncomplex, seed)).collect() } else { vec![] };
    let noise_at = |x: usize, y: usize| -> f64 {
        let (gx, gy) = (x / ng, y / ng);
        let (fx, fy) = ((x % ng) as f64 / ng as f64, (y % ng) as f64 / ng as f64);
        let g = |a: usize, b: usize| grid[b * gw + a];
        let top = g(gx, gy) + (g(gx + 1, gy) - g(gx, gy)) * fx;
        let bot = g(gx, gy + 1) + (g(gx + 1, gy + 1) - g(gx, gy + 1)) * fx;
        top + (bot - top) * fy
    };
    // Where sorting may happen, decided once: 0 everywhere (but not where the trigger is see-through), 1 inside
    // the cut-out, 2 outside it.
    let only_m = match only.as_str() {
        "inside cut-out" => 1u8,
        "outside cut-out" => 2,
        _ => 0,
    };
    let mut band = vec![false; w * h];
    band.par_chunks_mut(w).enumerate().for_each(|(y, brow)| {
        let row = &trig_src.data[y * w * 4..(y + 1) * w * 4];
        let srow = &src[y * w * 4..(y + 1) * w * 4];
        for (x, (b, px)) in brow.iter_mut().zip(row.chunks_exact(4)).enumerate() {
            let a = srow[x * 4 + 3];
            let allowed = match only_m {
                1 => a >= 128,
                2 => a < 128,
                _ => px[3] >= 8,
            };
            if !allowed {
                continue;
            }
            let mut v = tkey(px);
            if namt > 0.0 {
                v += noise_at(x, y) * namt * 0.5;
            }
            *b = (v >= lo && v <= hi) == inside;
        }
    });    let sortk: Vec<u16> = sort_src.data.par_chunks_exact(4).map(|px| (skey(px).clamp(0.0, 1.0) * 65535.0) as u16).collect();
    let plain = growth == 1.0 && stretch == 1.0 && blur == 0 && pop == 0.0 && fstart == 0.0 && fend == 0.0 && !matches!(output.as_str(), "matte" | "map");
    let dst = Out(out.data.as_mut_ptr());
    let n_lines = lines.start.len() - 1;
    (0..n_lines).into_par_iter().for_each(|li| {
        let dst = dst;
        let line = &lines.idx[lines.start[li]..lines.start[li + 1]];
        let len = line.len();
        if len < 2 {
            return;
        }
        // Blocks: lines in groups of Block height take their strips from the group's first line.
        let lead = &lines.idx[lines.start[li - li % bh]..lines.start[li - li % bh + 1]];
        let mask: Vec<bool> = if bh == 1 {
            line.iter().map(|&pi| band[pi as usize]).collect()
        } else {
            (0..len).map(|t| lead.get(t * lead.len() / len.max(1)).is_some_and(|&pi| band[pi as usize])).collect()
        };
        let mut keyed: Vec<u64> = Vec::with_capacity(len);
        let mut tmp: Vec<u64> = Vec::with_capacity(len);
        // The strips: runs of the mask, capped at the block width.
        let mut strips: Vec<(usize, usize)> = vec![];
        let mut t = 0;
        while t < len {
            if !mask[t] {
                t += 1;
                continue;
            }
            let mut e = t;
            while e < len && mask[e] && (bw == 0 || e - t < bw) {
                e += 1;
            }
            strips.push((t, e));
            t = e;
        }
        let mut sorted: Vec<[u8; 4]> = Vec::with_capacity(len);
        for (si, &(s0, e0)) in strips.iter().enumerate() {
            if !fill && e0 == len {
                continue;
            }
            let sid = ((li / bh) as u64) << 20 | si as u64;
            let shift = off + (hash(seed ^ 0x0ff5, sid) - 0.5) * 2.0 * off_rand;
            let s = (s0 as f64 + shift).round().clamp(0.0, e0 as f64) as usize;
            let e = e0;
            let l = e - s;
            if l < 2 {
                continue;
            }
            // Sort by key (from this picture or the sort source), ties by value: one integer each.
            sorted.clear();
            keyed.clear();
            keyed.extend(line[s..e].iter().map(|&pi| {
                let i = pi as usize * 4;
                ((sortk[pi as usize] as u64) << 32) | u32::from_le_bytes(src[i..i + 4].try_into().unwrap()) as u64
            }));
            bucket_sort(&mut keyed, &mut tmp);
            let mut vals: Vec<[u8; 4]> = keyed.iter().map(|v| (*v as u32).to_le_bytes()).collect();
            if invert {
                vals.reverse();
            }
            if mirror {
                // Up the even ones, back down the odd ones: a ramp out and back.
                let up = vals.iter().step_by(2).copied();
                let down: Vec<[u8; 4]> = vals.iter().skip(1).step_by(2).copied().collect();
                vals = up.chain(down.into_iter().rev()).collect();
            }
            if cycle != 0.0 {
                let r = ((cycle.rem_euclid(1.0)) * l as f64) as usize % l;
                vals.rotate_left(r);
            }
            match output.as_str() {
                "gradient" => {
                    let (a, b) = (vals[0], vals[l - 1]);
                    vals = (0..l).map(|i| {
                        let f = i as f64 / (l - 1) as f64;
                        [0, 1, 2, 3].map(|c| (a[c] as f64 + (b[c] as f64 - a[c] as f64) * f).round() as u8)
                    }).collect();
                }
                "first" => vals = vec![vals[0]; l],
                "last" => vals = vec![vals[l - 1]; l],
                _ => {}
            }
            if plain {
                // Written back in place, as it is.
                for (t, v) in vals.iter().enumerate() {
                    let pi = line[s + t] as usize * 4;
                    // SAFETY: each pixel belongs to one line, and only this line's task writes it.
                    let o = unsafe { std::slice::from_raw_parts_mut(dst.0.add(pi), 4) };
                    o[..3].copy_from_slice(&v[..3]);
                    if !keep_alpha {
                        o[3] = v[3];
                    }
                }
                continue;
            }
            sorted.extend(vals);
            // How far it's written: grown, stretched.
            let lout = ((l as f64) * growth * stretch).round().max(0.0) as usize;
            let end = (s + lout).min(len);
            let wlen = end - s;
            if wlen == 0 {
                continue;
            }
            // Blur along the written strip (a running box).
            let samples: Vec<[f64; 4]> = (0..wlen).map(|i| {
                let v = sorted[(i * l / lout.max(1)).min(l - 1)];
                [v[0] as f64, v[1] as f64, v[2] as f64, v[3] as f64]
            }).collect();
            let blurred: Vec<[f64; 4]> = if blur > 0 && wlen > 2 {
                let mut pre = vec![[0.0f64; 4]; wlen + 1];
                for i in 0..wlen {
                    for c in 0..4 {
                        pre[i + 1][c] = pre[i][c] + samples[i][c];
                    }
                }
                (0..wlen).map(|i| {
                    let (a, b) = (i.saturating_sub(blur), (i + blur + 1).min(wlen));
                    [0, 1, 2, 3].map(|c| (pre[b][c] - pre[a][c]) / (b - a) as f64)
                }).collect()
            } else {
                samples
            };
            for (i, mut v) in blurred.into_iter().enumerate() {
                let pos = s + i;
                // Past the strip's own end: over other strips only when sorted pixels win.
                if pos >= e && !sorted_wins && mask[pos] {
                    continue;
                }
                let pi = line[pos] as usize * 4;
                let f = i as f64 / wlen.max(1) as f64;
                if pop > 0.0 {
                    let amt = pop * match pop_where.as_str() {
                        "gradually" => f,
                        "gradually inverted" => 1.0 - f,
                        _ => 1.0,
                    };
                    let mean = (v[0] + v[1] + v[2]) / 3.0;
                    for c in 0..3 {
                        let sat = mean + (v[c] - mean) * (1.0 + amt);
                        v[c] = ((sat - 128.0) * (1.0 + amt * 0.5) + 128.0) * (1.0 + amt * 0.2);
                    }
                }
                // Feathered into the picture at the start and end.
                let mut keep: f64 = 1.0;
                if fstart > 0.0 && f < fstart {
                    keep = keep.min(f / fstart);
                }
                if fend > 0.0 && f > 1.0 - fend {
                    keep = keep.min((1.0 - f) / fend);
                }
                // SAFETY: each pixel belongs to one line, and only this line's task writes it.
                let o = unsafe { std::slice::from_raw_parts_mut(dst.0.add(pi), 4) };
                let orig = &src[pi..pi + 4];
                match output.as_str() {
                    "matte" => {
                        let m = (255.0 * keep) as u8;
                        o[0] = m;
                        o[1] = m;
                        o[2] = m;
                    }
                    "map" => {
                        o[0] = (f * 255.0) as u8;
                        o[1] = (value(&[v[0].clamp(0.0, 255.0) as u8, v[1].clamp(0.0, 255.0) as u8, v[2].clamp(0.0, 255.0) as u8, 255], &sort_by) * 255.0) as u8;
                        o[2] = (255.0 * keep) as u8;
                    }
                    _ => {
                        for c in 0..3 {
                            o[c] = (orig[c] as f64 + (v[c].clamp(0.0, 255.0) - orig[c] as f64) * keep).round() as u8;
                        }
                        if !keep_alpha {
                            o[3] = (orig[3] as f64 + (v[3] - orig[3] as f64) * keep).round() as u8;
                        }
                    }
                }
            }
        }
    });
    out
}

fn run(img: Frame, p: &Params, c: &mut Ctx) -> Frame {
    let (w, h) = (img.width, img.height);
    let seed = (c.rng() * 4294967296.0) as u64 ^ (p.num("seed") as u64).wrapping_mul(0x2545f4914f6cdd1d);
    let pick = |key: &str| -> Option<Frame> {
        let i = p.num(key);
        if i < 0.0 || c.sources.is_empty() {
            return None;
        }
        Some(c.sources[wrap(i as i64, c.sources.len() as i64) as usize].frame.clone())
    };
    let simple = p.is("mode", "simple");
    let trig = if simple { None } else { pick("trigFrom") };
    let sortf = if simple { None } else { pick("sortFrom") };
    let res = if simple { 1 } else { p.num("res").max(1.0) as usize };
    if res <= 1 {
        let (t, s) = (trig.as_ref().unwrap_or(&img), sortf.as_ref().unwrap_or(&img));
        return sort_frame(&img, t, s, p, c.k, seed);
    }
    // Sorted at a lower resolution: chunky strips, scaled back up block by block.
    let (sw, sh) = (w.div_ceil(res), h.div_ceil(res));
    let small = |f: &Frame| -> Frame {
        let mut o = Frame::new(sw, sh);
        for y in 0..sh {
            for x in 0..sw {
                let (cx, cy) = ((x * res + res / 2).min(w - 1), (y * res + res / 2).min(h - 1));
                let i = (cy * w + cx) * 4;
                o.data[(y * sw + x) * 4..(y * sw + x) * 4 + 4].copy_from_slice(&f.data[i..i + 4]);
            }
        }
        o
    };
    let si = small(&img);
    let st = trig.as_ref().map(&small);
    let ss = sortf.as_ref().map(&small);
    let sorted = sort_frame(&si, st.as_ref().unwrap_or(&si), ss.as_ref().unwrap_or(&si), p, c.k / res as f64, seed);
    let whole = p.bool("resBg");
    let mut out = img.clone();
    for y in 0..h {
        for x in 0..w {
            let j = ((y / res) * sw + x / res) * 4;
            // Only the sorted parts are chunky unless the background is too.
            if !whole && sorted.data[j..j + 4] == si.data[j..j + 4] {
                continue;
            }
            let i = (y * w + x) * 4;
            out.data[i..i + 3].copy_from_slice(&sorted.data[j..j + 3]);
            if !p.bool("keepAlpha") {
                out.data[i + 3] = sorted.data[j + 3];
            }
        }
    }
    out
}

/// An old pixel sort's settings (direction, 0–255 thresholds, sort key, max streak, reverse) in today's terms.
pub fn upgrade(kind: &str, v: &model::Obj) -> Option<(String, model::Obj)> {
    if kind != "pixelsort" || !v.contains_key("dir") {
        return None;
    }
    let num = |k: &str, d: f64| v.get(k).and_then(|x| x.as_f64()).unwrap_or(d);
    let key = match v.get("key").and_then(|x| x.as_str()).unwrap_or("brightness") {
        "hue" => "hue",
        "red" => "red",
        "blue" => "blue",
        _ => "luminosity",
    };
    let vert = v.get("dir").and_then(|x| x.as_str()) != Some("horizontal");
    let o = serde_json::json!({
        "mode": "advanced",
        "angle": if vert { 90 } else { 0 },
        "lo": (num("lo", 70.0) / 255.0 * 1000.0).round() / 1000.0,
        "hi": (num("hi", 205.0) / 255.0 * 1000.0).round() / 1000.0,
        "affect": "inside",
        "trigger": key,
        "sortBy": key,
        "blockW": num("chunk", 0.0),
        "invert": v.get("rev").and_then(|x| x.as_bool()).unwrap_or(false),
        "fill": true,
    });
    Some(("pixelsort".into(), o.as_object().unwrap().clone()))
}

const KEYS: [&str; 8] = ["luminosity", "red", "green", "blue", "minimum", "maximum", "saturation", "hue"];

pub fn defs() -> Vec<EffectDef> {
    let mut sort_keys = KEYS.to_vec();
    sort_keys.push("xor");
    vec![EffectDef::new(
        "pixelsort",
        "Pixel sort",
        vec![
            enum_p("mode", "Controls", &["simple", "advanced"], "simple"),
            num("lo", "Threshold low", 0.0, 1.0, 0.25, 0.005),
            num("hi", "Threshold high", 0.0, 1.0, 0.8, 0.005),
            enum_p("affect", "Affect", &["inside", "outside"], "inside"),
            num("angle", "Angle°", -180.0, 180.0, 90.0, 0.5),
            enum_p("trigger", "Trigger", &KEYS, "luminosity"),
            enum_p("sortBy", "Sort by", &sort_keys, "luminosity"),
            source("trigFrom", "Trigger from", -1.0, true),
            source("sortFrom", "Sort from", -1.0, true),
            boolean("fill", "Fill to the edge", false),
            enum_p("where", "Only", &["everywhere", "inside cut-out", "outside cut-out"], "everywhere"),
            boolean("stretch", "Stretch", false),
            num("factor", "Stretch factor", 1.0, 10.0, 2.0, 0.05),
            enum_p("priority", "Priority", &["sorted", "source"], "sorted"),
            num("pop", "Pop", 0.0, 2.0, 0.0, 0.01),
            enum_p("popWhere", "Pop where", &["everywhere", "gradually", "gradually inverted"], "everywhere"),
            num("blur", "Blur", 0.0, 60.0, 0.0, 0.5),
            num("blockW", "Block width", 0.0, 800.0, 0.0, 1.0),
            num("blockH", "Block height", 1.0, 200.0, 1.0, 1.0),
            boolean("invert", "Invert", false),
            boolean("mirror", "Mirror", false),
            num("res", "Resolution (1 / n)", 1.0, 32.0, 1.0, 1.0),
            boolean("resBg", "Pixelate background too", false),
            num("cycle", "Cycle", -1.0, 1.0, 0.0, 0.001),
            num("growth", "Growth", 0.0, 2.0, 1.0, 0.01),
            num("offset", "Offset", -400.0, 400.0, 0.0, 1.0),
            num("offsetRand", "Offset random", 0.0, 400.0, 0.0, 1.0),
            num("seed", "Random seed", 0.0, 9999.0, 0.0, 1.0),
            num("featherStart", "Feather start", 0.0, 1.0, 0.0, 0.01),
            num("featherEnd", "Feather end", 0.0, 1.0, 0.0, 0.01),
            num("noise", "Noise", 0.0, 1.0, 0.0, 0.01),
            num("noiseScale", "Noise scale", 2.0, 600.0, 80.0, 1.0),
            num("noiseDetail", "Noise detail", 1.0, 6.0, 2.0, 1.0),
            enum_p("output", "Output", &["sorted", "gradient", "first", "last", "matte", "map"], "sorted"),
            boolean("keepAlpha", "Preserve alpha", true),
        ],
        run,
    )]
}

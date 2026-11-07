//! Helpers shared by effects (packages/engine/src/util.ts), with JavaScript's number semantics where they matter.

pub use model::types::js_round;

#[inline]
pub fn clamp(v: f64, a: f64, b: f64) -> f64 {
    if v < a {
        a
    } else if v > b {
        b
    } else {
        v
    }
}
#[inline]
pub fn clampi(v: i64, a: i64, b: i64) -> i64 {
    v.max(a).min(b)
}

/// ((v % n) + n) % n on integers.
#[inline]
pub fn wrap(v: i64, n: i64) -> i64 {
    v.rem_euclid(n)
}

/// JavaScript's ((v % n) + n) % n on doubles.
#[inline]
pub fn wrapf(v: f64, n: f64) -> f64 {
    ((v % n) + n) % n
}

/// Mirror-reflect a coordinate into 0..n (util.ts `reflect`).
#[inline]
pub fn reflect(v: f64, n: usize) -> usize {
    let n = n as f64;
    let mut v = v.abs();
    let p = 2.0 * n;
    v %= p;
    v = if v >= n { p - v - 1.0 } else { v };
    // `v | 0` then clamp.
    clamp(to_i32(v) as f64, 0.0, n - 1.0) as usize
}

/// JavaScript's `v | 0` for values in range (truncation toward zero, NaN → 0).
#[inline]
pub fn to_i32(v: f64) -> i32 {
    if v.is_nan() || v.is_infinite() {
        0
    } else {
        (v.trunc() as i64) as i32
    }
}

/// V8's Math.hypot (two arguments): scaled by the larger, Kahan-summed, so results match to the last bit.
pub fn hypot(a: f64, b: f64) -> f64 {
    let (a, b) = (a.abs(), b.abs());
    if a.is_infinite() || b.is_infinite() {
        return f64::INFINITY;
    }
    if a.is_nan() || b.is_nan() {
        return f64::NAN;
    }
    let max = a.max(b);
    if max == 0.0 {
        return 0.0;
    }
    let (mut sum, mut comp) = (0.0f64, 0.0f64);
    for v in [a, b] {
        let n = v / max;
        let summand = n * n - comp;
        let pre = sum + summand;
        comp = (pre - sum) - summand;
        sum = pre;
    }
    sum.sqrt() * max
}

/// Luma of a 0xAABBGGRR pixel, as the prototype's integer weights.
#[inline]
pub fn lum_of(v: u32) -> u32 {
    ((v & 255) * 77 + ((v >> 8) & 255) * 150 + ((v >> 16) & 255) * 29) >> 8
}

pub const COLOR_NAMES: [&str; 6] = ["green", "cyan", "red", "white", "black", "magenta"];
pub fn color_hex(name: &str) -> &'static str {
    match name {
        "green" => "#39ff6a",
        "cyan" => "#3ee0ff",
        "red" => "#ff2a2a",
        "white" => "#ffffff",
        "black" => "#000000",
        "magenta" => "#ff45d6",
        _ => "#000000",
    }
}

/// [hue°, saturation 0–1, value 0–1].
pub fn hsv(r: f64, g: f64, b: f64) -> [f64; 3] {
    let mx = r.max(g).max(b);
    let mn = r.min(g).min(b);
    let d = mx - mn;
    let mut h = 0.0;
    if d != 0.0 {
        if mx == r {
            h = ((g - b) / d + 6.0) % 6.0;
        } else if mx == g {
            h = (b - r) / d + 2.0;
        } else {
            h = (r - g) / d + 4.0;
        }
        h *= 60.0;
    }
    [h, if mx != 0.0 { d / mx } else { 0.0 }, mx / 255.0]
}

/// `parseInt(hex, 16) || 0` split into bytes.
pub fn hex2rgb(h: &str) -> [f64; 3] {
    let s = h.trim_start_matches('#');
    // parseInt reads the leading hex digits and stops at the first other character.
    let digits: String = s.trim_start().chars().take_while(|c| c.is_ascii_hexdigit()).collect();
    let v = if digits.is_empty() { 0 } else { i64::from_str_radix(&digits[..digits.len().min(15)], 16).unwrap_or(0) };
    let v = (v as i32) as i64; // `>>` works on 32 bits
    [((v >> 16) & 255) as f64, ((v >> 8) & 255) as f64, (v & 255) as f64]
}

pub fn rgb2hex(r: f64, g: f64, b: f64) -> String {
    format!("#{:02x}{:02x}{:02x}", js_round(r) as i64, js_round(g) as i64, js_round(b) as i64)
}

pub fn is_skin(r: f64, g: f64, b: f64) -> bool {
    let y = 0.299 * r + 0.587 * g + 0.114 * b;
    let cb = 128.0 - 0.168736 * r - 0.331264 * g + 0.5 * b;
    let cr = 128.0 + 0.5 * r - 0.418688 * g - 0.081312 * b;
    (135.0..=180.0).contains(&cr) && (80.0..=135.0).contains(&cb) && y > 55.0 && r > g && r > b
}

/// 4-connected components of equal non-zero values. Label 0 = unlabelled. `sizes[0]` is 0.
pub fn components(m: &[u8], w: usize, h: usize) -> (Vec<i32>, Vec<usize>) {
    let mut lab = vec![0i32; w * h];
    let mut q = vec![0usize; w * h];
    let mut sizes = vec![0usize];
    let mut id = 0;
    for i in 0..m.len() {
        if m[i] == 0 || lab[i] != 0 {
            continue;
        }
        id += 1;
        let (mut hd, mut t, mut n) = (0, 0, 0);
        q[t] = i;
        t += 1;
        lab[i] = id;
        while hd < t {
            let c = q[hd];
            hd += 1;
            n += 1;
            let x = c % w;
            let v = m[c];
            let mut visit = |j: usize| {
                if m[j] == v && lab[j] == 0 {
                    lab[j] = id;
                    q[t] = j;
                    t += 1;
                }
            };
            if x > 0 {
                visit(c - 1);
            }
            if x < w - 1 {
                visit(c + 1);
            }
            if c >= w {
                visit(c - w);
            }
            if c < w * (h - 1) {
                visit(c + w);
            }
        }
        sizes.push(n);
    }
    (lab, sizes)
}

/// Fill the holes of a 0/1 mask: whatever the border can't reach becomes 1.
pub fn fill_holes(m: &mut [u8], w: usize, h: usize) {
    let mut out = vec![0u8; w * h];
    let mut q = vec![0usize; w * h];
    let (mut hd, mut t) = (0, 0);
    let mut push = |i: usize, out: &mut [u8], q: &mut [usize], t: &mut usize| {
        if m[i] == 0 && out[i] == 0 {
            out[i] = 1;
            q[*t] = i;
            *t += 1;
        }
    };
    for x in 0..w {
        push(x, &mut out, &mut q, &mut t);
        push((h - 1) * w + x, &mut out, &mut q, &mut t);
    }
    for y in 0..h {
        push(y * w, &mut out, &mut q, &mut t);
        push(y * w + w - 1, &mut out, &mut q, &mut t);
    }
    while hd < t {
        let c = q[hd];
        hd += 1;
        let x = c % w;
        if x > 0 {
            push(c - 1, &mut out, &mut q, &mut t);
        }
        if x < w - 1 {
            push(c + 1, &mut out, &mut q, &mut t);
        }
        if c >= w {
            push(c - w, &mut out, &mut q, &mut t);
        }
        if c < w * (h - 1) {
            push(c + w, &mut out, &mut q, &mut t);
        }
    }
    for i in 0..m.len() {
        m[i] = if out[i] != 0 { 0 } else { 1 };
    }
}

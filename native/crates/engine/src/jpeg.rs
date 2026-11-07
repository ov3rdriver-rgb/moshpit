//! Baseline JPEG, written to produce the bytes and pixels Chrome's canvas does (Skia's encoder and Blink's
//! decoder, both libjpeg-turbo): RGB→YCbCr and back in its fixed-point tables, 4:2:0 with its downsampling bias
//! and "fancy" upsampling, the integer ("islow") DCTs, the IJG quality scaling and the standard Huffman tables.
//! The JPEG effect hits bytes of the scan and decodes the result, so both directions must agree with Chrome
//! for a seed to give the same look; the decoder follows libjpeg-turbo's handling of corrupt data.

// ---------- tables ----------

const STD_LUM: [u32; 64] = [
    16, 11, 10, 16, 24, 40, 51, 61, 12, 12, 14, 19, 26, 58, 60, 55, 14, 13, 16, 24, 40, 57, 69, 56, 14, 17, 22, 29, 51, 87, 80, 62, 18, 22, 37, 56, 68, 109,
    103, 77, 24, 35, 55, 64, 81, 104, 113, 92, 49, 64, 78, 87, 103, 121, 120, 101, 72, 92, 95, 98, 112, 100, 103, 99,
];
const STD_CHROM: [u32; 64] = [
    17, 18, 24, 47, 99, 99, 99, 99, 18, 21, 26, 66, 99, 99, 99, 99, 24, 26, 56, 99, 99, 99, 99, 99, 47, 66, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99,
    99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99,
];

/// Zigzag position → natural (row-major) index, with 16 extra entries so corrupt run lengths land on 63.
const NATURAL: [usize; 80] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20, 13, 6, 7, 14, 21, 28, 35, 42, 49, 56, 57, 50, 43, 36, 29,
    22, 15, 23, 30, 37, 44, 51, 58, 59, 52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63, 63, 63, 63, 63, 63, 63, 63, 63, 63, 63, 63, 63, 63, 63, 63,
    63,
];

// Standard Huffman tables (Annex K.3): code-length counts (1..16) and values.
const DC_LUM_BITS: [u8; 16] = [0, 1, 5, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0, 0, 0];
const DC_LUM_VAL: [u8; 12] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11];
const DC_CHR_BITS: [u8; 16] = [0, 3, 1, 1, 1, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0];
const DC_CHR_VAL: [u8; 12] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11];
const AC_LUM_BITS: [u8; 16] = [0, 2, 1, 3, 3, 2, 4, 3, 5, 5, 4, 4, 0, 0, 1, 0x7d];
const AC_LUM_VAL: [u8; 162] = [
    0x01, 0x02, 0x03, 0x00, 0x04, 0x11, 0x05, 0x12, 0x21, 0x31, 0x41, 0x06, 0x13, 0x51, 0x61, 0x07, 0x22, 0x71, 0x14, 0x32, 0x81, 0x91, 0xa1, 0x08, 0x23,
    0x42, 0xb1, 0xc1, 0x15, 0x52, 0xd1, 0xf0, 0x24, 0x33, 0x62, 0x72, 0x82, 0x09, 0x0a, 0x16, 0x17, 0x18, 0x19, 0x1a, 0x25, 0x26, 0x27, 0x28, 0x29, 0x2a,
    0x34, 0x35, 0x36, 0x37, 0x38, 0x39, 0x3a, 0x43, 0x44, 0x45, 0x46, 0x47, 0x48, 0x49, 0x4a, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5a, 0x63, 0x64,
    0x65, 0x66, 0x67, 0x68, 0x69, 0x6a, 0x73, 0x74, 0x75, 0x76, 0x77, 0x78, 0x79, 0x7a, 0x83, 0x84, 0x85, 0x86, 0x87, 0x88, 0x89, 0x8a, 0x92, 0x93, 0x94,
    0x95, 0x96, 0x97, 0x98, 0x99, 0x9a, 0xa2, 0xa3, 0xa4, 0xa5, 0xa6, 0xa7, 0xa8, 0xa9, 0xaa, 0xb2, 0xb3, 0xb4, 0xb5, 0xb6, 0xb7, 0xb8, 0xb9, 0xba, 0xc2,
    0xc3, 0xc4, 0xc5, 0xc6, 0xc7, 0xc8, 0xc9, 0xca, 0xd2, 0xd3, 0xd4, 0xd5, 0xd6, 0xd7, 0xd8, 0xd9, 0xda, 0xe1, 0xe2, 0xe3, 0xe4, 0xe5, 0xe6, 0xe7, 0xe8,
    0xe9, 0xea, 0xf1, 0xf2, 0xf3, 0xf4, 0xf5, 0xf6, 0xf7, 0xf8, 0xf9, 0xfa,
];
const AC_CHR_BITS: [u8; 16] = [0, 2, 1, 2, 4, 4, 3, 4, 7, 5, 4, 4, 0, 1, 2, 0x77];
const AC_CHR_VAL: [u8; 162] = [
    0x00, 0x01, 0x02, 0x03, 0x11, 0x04, 0x05, 0x21, 0x31, 0x06, 0x12, 0x41, 0x51, 0x07, 0x61, 0x71, 0x13, 0x22, 0x32, 0x81, 0x08, 0x14, 0x42, 0x91, 0xa1,
    0xb1, 0xc1, 0x09, 0x23, 0x33, 0x52, 0xf0, 0x15, 0x62, 0x72, 0xd1, 0x0a, 0x16, 0x24, 0x34, 0xe1, 0x25, 0xf1, 0x17, 0x18, 0x19, 0x1a, 0x26, 0x27, 0x28,
    0x29, 0x2a, 0x35, 0x36, 0x37, 0x38, 0x39, 0x3a, 0x43, 0x44, 0x45, 0x46, 0x47, 0x48, 0x49, 0x4a, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5a, 0x63,
    0x64, 0x65, 0x66, 0x67, 0x68, 0x69, 0x6a, 0x73, 0x74, 0x75, 0x76, 0x77, 0x78, 0x79, 0x7a, 0x82, 0x83, 0x84, 0x85, 0x86, 0x87, 0x88, 0x89, 0x8a, 0x92,
    0x93, 0x94, 0x95, 0x96, 0x97, 0x98, 0x99, 0x9a, 0xa2, 0xa3, 0xa4, 0xa5, 0xa6, 0xa7, 0xa8, 0xa9, 0xaa, 0xb2, 0xb3, 0xb4, 0xb5, 0xb6, 0xb7, 0xb8, 0xb9,
    0xba, 0xc2, 0xc3, 0xc4, 0xc5, 0xc6, 0xc7, 0xc8, 0xc9, 0xca, 0xd2, 0xd3, 0xd4, 0xd5, 0xd6, 0xd7, 0xd8, 0xd9, 0xda, 0xe2, 0xe3, 0xe4, 0xe5, 0xe6, 0xe7,
    0xe8, 0xe9, 0xea, 0xf2, 0xf3, 0xf4, 0xf5, 0xf6, 0xf7, 0xf8, 0xf9, 0xfa,
];

/// jpeg_quality_scaling + jpeg_add_quant_table (force_baseline), in natural order.
fn quant_table(base: &[u32; 64], quality: u32) -> [u32; 64] {
    let q = quality.clamp(1, 100);
    let scale = if q < 50 { 5000 / q } else { 200 - q * 2 };
    let mut t = [0u32; 64];
    for i in 0..64 {
        t[i] = ((base[i] * scale + 50) / 100).clamp(1, 255);
    }
    t
}

const fn fix16(x: f64) -> i32 {
    (x * 65536.0 + 0.5) as i32
}

// ---------- encoder ----------

struct BitWriter {
    out: Vec<u8>,
    acc: u32,
    n: u32,
}
impl BitWriter {
    fn put(&mut self, code: u32, size: u32) {
        if size == 0 {
            return;
        }
        self.acc = (self.acc << size) | (code & ((1 << size) - 1));
        self.n += size;
        while self.n >= 8 {
            let b = ((self.acc >> (self.n - 8)) & 0xff) as u8;
            self.out.push(b);
            if b == 0xff {
                self.out.push(0);
            }
            self.n -= 8;
        }
        self.acc &= (1u32 << self.n).wrapping_sub(1);
    }
    fn flush(&mut self) {
        // Pad with 1-bits.
        if self.n > 0 {
            let pad = 8 - self.n;
            self.put((1 << pad) - 1, pad);
        }
    }
}

/// Code and size per symbol (jcHuff: jpeg_make_c_derived_tbl).
fn huff_codes(bits: &[u8; 16], vals: &[u8]) -> ([u32; 256], [u32; 256]) {
    let (mut code, mut size) = ([0u32; 256], [0u32; 256]);
    let mut c = 0u32;
    let mut k = 0;
    for (l, &n) in bits.iter().enumerate() {
        for _ in 0..n {
            code[vals[k] as usize] = c;
            size[vals[k] as usize] = l as u32 + 1;
            c += 1;
            k += 1;
        }
        c <<= 1;
    }
    (code, size)
}

/// jpeg_fdct_islow on one block of (sample − 128), in place.
fn fdct_islow(d: &mut [i32; 64]) {
    const CB: i32 = 13;
    const P1: i32 = 2;
    let descale = |x: i32, n: i32| (x + (1 << (n - 1))) >> n;
    let (f0298, f0390, f0541, f0765, f0899, f1175, f1501, f1847, f1961, f2053, f2562, f3072) =
        (2446, 3196, 4433, 6270, 7373, 9633, 12299, 15137, 16069, 16819, 20995, 25172);
    for r in 0..8 {
        let p = &mut d[r * 8..r * 8 + 8];
        let (tmp0, tmp7, tmp1, tmp6, tmp2, tmp5, tmp3, tmp4) = (p[0] + p[7], p[0] - p[7], p[1] + p[6], p[1] - p[6], p[2] + p[5], p[2] - p[5], p[3] + p[4], p[3] - p[4]);
        let (tmp10, tmp13, tmp11, tmp12) = (tmp0 + tmp3, tmp0 - tmp3, tmp1 + tmp2, tmp1 - tmp2);
        p[0] = (tmp10 + tmp11) << P1;
        p[4] = (tmp10 - tmp11) << P1;
        let z1 = (tmp12 + tmp13) * f0541;
        p[2] = descale(z1 + tmp13 * f0765, CB - P1);
        p[6] = descale(z1 + tmp12 * -f1847, CB - P1);
        let (z1, z2, z3, z4) = (tmp4 + tmp7, tmp5 + tmp6, tmp4 + tmp6, tmp5 + tmp7);
        let z5 = (z3 + z4) * f1175;
        let (t4, t5, t6, t7) = (tmp4 * f0298, tmp5 * f2053, tmp6 * f3072, tmp7 * f1501);
        let (z1, z2, mut z3, mut z4) = (z1 * -f0899, z2 * -f2562, z3 * -f1961, z4 * -f0390);
        z3 += z5;
        z4 += z5;
        p[7] = descale(t4 + z1 + z3, CB - P1);
        p[5] = descale(t5 + z2 + z4, CB - P1);
        p[3] = descale(t6 + z2 + z3, CB - P1);
        p[1] = descale(t7 + z1 + z4, CB - P1);
    }
    for c in 0..8 {
        let g = |r: usize| d[r * 8 + c];
        let (tmp0, tmp7, tmp1, tmp6, tmp2, tmp5, tmp3, tmp4) = (g(0) + g(7), g(0) - g(7), g(1) + g(6), g(1) - g(6), g(2) + g(5), g(2) - g(5), g(3) + g(4), g(3) - g(4));
        let (tmp10, tmp13, tmp11, tmp12) = (tmp0 + tmp3, tmp0 - tmp3, tmp1 + tmp2, tmp1 - tmp2);
        let mut o = [0i32; 8];
        o[0] = descale(tmp10 + tmp11, P1);
        o[4] = descale(tmp10 - tmp11, P1);
        let z1 = (tmp12 + tmp13) * f0541;
        o[2] = descale(z1 + tmp13 * f0765, CB + P1);
        o[6] = descale(z1 + tmp12 * -f1847, CB + P1);
        let (z1, z2, z3, z4) = (tmp4 + tmp7, tmp5 + tmp6, tmp4 + tmp6, tmp5 + tmp7);
        let z5 = (z3 + z4) * f1175;
        let (t4, t5, t6, t7) = (tmp4 * f0298, tmp5 * f2053, tmp6 * f3072, tmp7 * f1501);
        let (z1, z2, mut z3, mut z4) = (z1 * -f0899, z2 * -f2562, z3 * -f1961, z4 * -f0390);
        z3 += z5;
        z4 += z5;
        o[7] = descale(t4 + z1 + z3, CB + P1);
        o[5] = descale(t5 + z2 + z4, CB + P1);
        o[3] = descale(t6 + z2 + z3, CB + P1);
        o[1] = descale(t7 + z1 + z4, CB + P1);
        for r in 0..8 {
            d[r * 8 + c] = o[r];
        }
    }
}

/// The Huffman symbols a block encodes to, in order: (symbol, is DC).
fn for_symbols(blk: &[i32; 64], last: &mut i32, mut f: impl FnMut(u32, bool)) {
    let diff = blk[0] - *last;
    *last = blk[0];
    f(32 - diff.unsigned_abs().leading_zeros(), true);
    let mut run = 0;
    for k in 1..64 {
        let v = blk[NATURAL[k]];
        if v == 0 {
            run += 1;
            continue;
        }
        while run > 15 {
            f(0xf0, false);
            run -= 16;
        }
        f((run << 4) + 32 - v.unsigned_abs().leading_zeros(), false);
        run = 0;
    }
    if run > 0 {
        f(0, false);
    }
}

/// jpeg_gen_optimal_table (Annex K.2 with libjpeg's tie-breaking): code-length counts and symbols.
fn optimal_table(freq: &mut [i64; 257]) -> ([u8; 16], Vec<u8>) {
    const MAX_CLEN: usize = 32;
    let mut bits = [0i32; MAX_CLEN + 1];
    let mut codesize = [0usize; 257];
    let mut others = [-1i64; 257];
    freq[256] = 1;
    loop {
        let (mut c1, mut v) = (-1i64, 1_000_000_000i64);
        for i in 0..=256 {
            if freq[i] != 0 && freq[i] <= v {
                v = freq[i];
                c1 = i as i64;
            }
        }
        let (mut c2, mut v) = (-1i64, 1_000_000_000i64);
        for i in 0..=256 {
            if freq[i] != 0 && freq[i] <= v && i as i64 != c1 {
                v = freq[i];
                c2 = i as i64;
            }
        }
        if c2 < 0 {
            break;
        }
        let (mut a, mut b) = (c1 as usize, c2 as usize);
        freq[a] += freq[b];
        freq[b] = 0;
        codesize[a] += 1;
        while others[a] >= 0 {
            a = others[a] as usize;
            codesize[a] += 1;
        }
        others[a] = b as i64;
        codesize[b] += 1;
        while others[b] >= 0 {
            b = others[b] as usize;
            codesize[b] += 1;
        }
    }
    for &c in &codesize {
        if c > 0 {
            bits[c.min(MAX_CLEN)] += 1;
        }
    }
    let mut i = MAX_CLEN;
    while i > 16 {
        while bits[i] > 0 {
            let mut j = i - 2;
            while bits[j] == 0 {
                j -= 1;
            }
            bits[i] -= 2;
            bits[i - 1] += 1;
            bits[j + 1] += 2;
            bits[j] -= 1;
        }
        i -= 1;
    }
    while bits[i] == 0 {
        i -= 1;
    }
    bits[i] -= 1;
    let mut out = [0u8; 16];
    for l in 1..=16 {
        out[l - 1] = bits[l] as u8;
    }
    let mut vals = Vec::new();
    for l in 1..=MAX_CLEN {
        for s in 0..=255 {
            if codesize[s] == l {
                vals.push(s as u8);
            }
        }
    }
    (out, vals)
}

/// libjpeg-turbo's quantisation: a reciprocal multiply (compute_reciprocal), rounding half up in magnitude.
fn quant_div(t: i32, d: u32) -> i32 {
    let b = 31 - d.leading_zeros();
    let mut r = 16 + b;
    let mut fq = (1u64 << r) / d as u64;
    let fr = (1u64 << r) % d as u64;
    let mut c = (d / 2) as u64;
    if fr == 0 {
        fq >>= 1;
        r -= 1;
    } else if fr <= (d / 2) as u64 {
        c += 1;
    } else {
        fq += 1;
    }
    let a = t.unsigned_abs() as u64;
    let v = (((a + c) & 0xffff) * fq) >> r;
    if t < 0 { -(v as i32) } else { v as i32 }
}

/// A component plane, padded as libjpeg pads it.
struct Plane {
    w: usize,
    h: usize,
    px: Vec<u8>,
}

/// Encode opaque RGB (the RGB of an RGBA frame; alpha is ignored) at `quality` 1–100, 4:2:0, as Skia does.
pub fn encode(rgba: &[u8], width: usize, height: usize, quality: u32) -> Vec<u8> {
    let (w, h) = (width, height);
    // Colour conversion (jccolor.c), full-size planes padded to an even row count by repeating the last row.
    let he = h + (h & 1);
    let mut planes: Vec<Vec<u8>> = vec![vec![0; w * he]; 3];
    const ONE_HALF: i32 = 1 << 15;
    let cbcr_off: i32 = 128 << 16;
    for y in 0..he {
        let sy = y.min(h - 1);
        for x in 0..w {
            let i = (sy * w + x) * 4;
            let (r, g, b) = (rgba[i] as i32, rgba[i + 1] as i32, rgba[i + 2] as i32);
            let yy = (fix16(0.29900) * r + fix16(0.58700) * g + fix16(0.11400) * b + ONE_HALF) >> 16;
            let cb = (-fix16(0.16874) * r - fix16(0.33126) * g + fix16(0.5) * b + cbcr_off + ONE_HALF - 1) >> 16;
            let cr = (fix16(0.5) * r - fix16(0.41869) * g - fix16(0.08131) * b + cbcr_off + ONE_HALF - 1) >> 16;
            planes[0][y * w + x] = yy as u8;
            planes[1][y * w + x] = cb as u8;
            planes[2][y * w + x] = cr as u8;
        }
    }
    // Component geometry.
    let mcux = w.div_ceil(16);
    let mcuy = h.div_ceil(16);
    let yw_blocks = w.div_ceil(8);
    let yh_blocks = h.div_ceil(8);
    let cw = w.div_ceil(2);
    let chh = h.div_ceil(2);
    let cw_blocks = cw.div_ceil(8);
    let ch_blocks = chh.div_ceil(8);
    // Y: copied, right edge expanded to whole blocks, bottom padded to whole MCUs (by repeating the last row).
    let ypw = yw_blocks * 8;
    let yph = mcuy * 16;
    let mut yp = Plane { w: ypw, h: yph, px: vec![0; ypw * yph] };
    for y in 0..yph {
        let sy = y.min(he - 1);
        for x in 0..ypw {
            yp.px[y * ypw + x] = planes[0][sy * w + x.min(w - 1)];
        }
    }
    // Cb, Cr: right edge expanded to twice the output width, then 2×2 averaged with a 1,2,1,2… bias.
    let cpw = cw_blocks * 8;
    let cph = mcuy * 8;
    let mut cps = Vec::new();
    for p in &planes[1..] {
        let mut out = Plane { w: cpw, h: cph, px: vec![0; cpw * cph] };
        let rows = he / 2;
        for oy in 0..rows {
            let (r0, r1) = (2 * oy, 2 * oy + 1);
            let mut bias = 1u32;
            for ox in 0..cpw {
                let at = |r: usize, x: usize| p[r * w + x.min(w - 1)] as u32;
                let v = (at(r0, 2 * ox) + at(r0, 2 * ox + 1) + at(r1, 2 * ox) + at(r1, 2 * ox + 1) + bias) >> 2;
                out.px[oy * cpw + ox] = v as u8;
                bias ^= 3;
            }
        }
        for oy in rows..cph {
            for ox in 0..cpw {
                out.px[oy * cpw + ox] = out.px[(rows - 1) * cpw + ox];
            }
        }
        cps.push(out);
    }
    let _ = (chh, ch_blocks);
    let ql = quant_table(&STD_LUM, quality);
    let qc = quant_table(&STD_CHROM, quality);

    let quantize = |p: &Plane, bx: usize, by: usize, q: &[u32; 64]| -> [i32; 64] {
        let mut d = [0i32; 64];
        for r in 0..8 {
            for c in 0..8 {
                d[r * 8 + c] = p.px[(by * 8 + r) * p.w + bx * 8 + c] as i32 - 128;
            }
        }
        fdct_islow(&mut d);
        let mut o = [0i32; 64];
        for i in 0..64 {
            o[i] = quant_div(d[i], q[i] * 8);
        }
        o
    };
    // Every block in scan order: (0 = luma, 1 = Cb, 2 = Cr, quantised coefficients).
    let mut blocks: Vec<(usize, [i32; 64])> = Vec::with_capacity(mcux * mcuy * 6);
    for my in 0..mcuy {
        for mx in 0..mcux {
            // Y: four blocks; past the image's blocks, dummies (zero AC, the previous block's DC).
            let mut prev_dc = 0;
            for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let (bx, by) = (mx * 2 + dx, my * 2 + dy);
                let blk = if by >= yh_blocks || bx >= yw_blocks {
                    let mut b = [0i32; 64];
                    b[0] = prev_dc;
                    b
                } else {
                    quantize(&yp, bx, by, &ql)
                };
                prev_dc = blk[0];
                blocks.push((0, blk));
            }
            for c in 0..2 {
                blocks.push((c + 1, quantize(&cps[c], mx, my, &qc)));
            }
        }
    }
    // Optimised Huffman tables (Skia sets optimize_coding): count the symbols, then jpeg_gen_optimal_table.
    let mut freq = [[0i64; 257]; 4]; // DC luma, AC luma, DC chroma, AC chroma
    let mut last = [0i32; 3];
    for (c, blk) in &blocks {
        let t = if *c == 0 { 0 } else { 2 };
        for_symbols(blk, &mut last[*c], |sym, dc| freq[t + if dc { 0 } else { 1 }][sym as usize] += 1);
    }
    let tables: Vec<([u8; 16], Vec<u8>)> = freq.iter_mut().map(|f| optimal_table(f)).collect();
    let codes: Vec<([u32; 256], [u32; 256])> = tables.iter().map(|(b, v)| huff_codes(b, v)).collect();
    let mut bw = BitWriter { out: Vec::new(), acc: 0, n: 0 };
    let mut last = [0i32; 3];
    for (c, blk) in &blocks {
        let t = if *c == 0 { 0 } else { 2 };
        let (dc, ac) = (&codes[t], &codes[t + 1]);
        let diff = blk[0] - last[*c];
        last[*c] = blk[0];
        let (mag, bits) = if diff < 0 { (-diff, diff - 1) } else { (diff, diff) };
        let nbits = 32 - (mag as u32).leading_zeros();
        bw.put(dc.0[nbits as usize], dc.1[nbits as usize]);
        bw.put(bits as u32, nbits);
        let mut run = 0;
        for k in 1..64 {
            let v = blk[NATURAL[k]];
            if v == 0 {
                run += 1;
                continue;
            }
            while run > 15 {
                bw.put(ac.0[0xf0], ac.1[0xf0]);
                run -= 16;
            }
            let (mag, bits) = if v < 0 { (-v, v - 1) } else { (v, v) };
            let nb = 32 - (mag as u32).leading_zeros();
            let sym = (run << 4) as usize + nb as usize;
            bw.put(ac.0[sym], ac.1[sym]);
            bw.put(bits as u32, nb);
            run = 0;
        }
        if run > 0 {
            bw.put(ac.0[0], ac.1[0]);
        }
    }
    bw.flush();
    // Headers, as libjpeg writes them.
    let mut o = vec![0xff, 0xd8];
    o.extend_from_slice(&[0xff, 0xe0, 0, 16, b'J', b'F', b'I', b'F', 0, 1, 1, 0, 0, 1, 0, 1, 0, 0]);
    for (id, q) in [(0u8, &ql), (1u8, &qc)] {
        o.extend_from_slice(&[0xff, 0xdb, 0, 67, id]);
        for k in 0..64 {
            o.push(q[NATURAL[k]] as u8);
        }
    }
    o.extend_from_slice(&[0xff, 0xc0, 0, 17, 8, (h >> 8) as u8, h as u8, (w >> 8) as u8, w as u8, 3, 1, 0x22, 0, 2, 0x11, 1, 3, 0x11, 1]);
    for (class_id, (bits, vals)) in [0x00u8, 0x10, 0x01, 0x11].into_iter().zip(&tables) {
        let len = 2 + 1 + 16 + vals.len();
        o.extend_from_slice(&[0xff, 0xc4, (len >> 8) as u8, len as u8, class_id]);
        o.extend_from_slice(bits);
        o.extend_from_slice(vals);
    }
    o.extend_from_slice(&[0xff, 0xda, 0, 12, 3, 1, 0x00, 2, 0x11, 3, 0x11, 0, 63, 0]);
    o.extend_from_slice(&bw.out);
    o.extend_from_slice(&[0xff, 0xd9]);
    o
}

// ---------- decoder ----------

struct Huff {
    /// maxcode[l]: the largest code of length l (−1 if none); index 17 is a sentinel.
    maxcode: [i64; 18],
    valoffset: [i64; 17],
    vals: Vec<u8>,
}

fn make_huff(bits: &[u8; 16], vals: &[u8]) -> Huff {
    let mut maxcode = [-1i64; 18];
    let mut valoffset = [0i64; 17];
    let (mut code, mut p) = (0i64, 0i64);
    for l in 1..=16 {
        let n = bits[l - 1] as i64;
        if n > 0 {
            valoffset[l] = p - code;
            code += n;
            p += n;
            maxcode[l] = code - 1;
        } else {
            maxcode[l] = -1;
        }
        code <<= 1;
    }
    maxcode[17] = 0xFFFFF;
    Huff { maxcode, valoffset, vals: vals.to_vec() }
}

struct BitReader<'a> {
    d: &'a [u8],
    pos: usize,
    buf: u64,
    n: u32,
    /// How many of the buffered bits (the newest) are fill zeros past a marker.
    zeros: u32,
    hit_marker: bool,
    /// libjpeg's "insufficient data": set the first time bits past the data are needed.
    insufficient: bool,
    warnings: u32,
}

impl BitReader<'_> {
    fn fill(&mut self) {
        while self.n <= 56 {
            if !self.hit_marker && self.pos < self.d.len() {
                let b = self.d[self.pos];
                if b == 0xff {
                    match self.d.get(self.pos + 1) {
                        Some(0) => {
                            self.pos += 2;
                            self.buf = (self.buf << 8) | 0xff;
                            self.n += 8;
                            continue;
                        }
                        _ => self.hit_marker = true,
                    }
                } else {
                    self.pos += 1;
                    self.buf = (self.buf << 8) | b as u64;
                    self.n += 8;
                    continue;
                }
            }
            self.hit_marker = true;
            self.buf <<= 8;
            self.n += 8;
            self.zeros += 8;
        }
    }
    fn bits(&mut self, k: u32) -> u32 {
        if k == 0 {
            return 0;
        }
        if self.n < k {
            self.fill();
        }
        if k > self.n - self.zeros && !self.insufficient {
            // "Corrupt JPEG data: premature end of data segment".
            self.insufficient = true;
            self.warnings += 1;
        }
        self.n -= k;
        self.zeros = self.zeros.min(self.n);
        ((self.buf >> self.n) & ((1u64 << k) - 1)) as u32
    }
    fn decode(&mut self, h: &Huff) -> i32 {
        let mut l = 1;
        let mut code = self.bits(1) as i64;
        while l <= 16 && code > h.maxcode[l] {
            code = (code << 1) | self.bits(1) as i64;
            l += 1;
        }
        if l > 16 {
            // "Corrupt JPEG data: bad Huffman code": a zero is the safest result.
            self.warnings += 1;
            return 0;
        }
        h.vals[((code + h.valoffset[l]) & 0xff) as usize] as i32
    }
}
#[inline]
fn extend(v: u32, s: u32) -> i32 {
    if s == 0 {
        return 0;
    }
    let v = v as i32;
    if v < (1 << (s - 1)) { v + ((-1) << s) + 1 } else { v }
}

/// The post-IDCT range limit: x & 1023 indexes a table that clamps x + 128 for |x| < 512 and wraps beyond.
#[inline]
fn idct_limit(x: i32) -> u8 {
    let i = x & 1023;
    match i {
        0..=127 => (i + 128) as u8,
        128..=511 => 255,
        512..=895 => 0,
        _ => (i - 896) as u8,
    }
}

/// libjpeg-turbo's SIMD islow IDCT (jidctint-sse2/avx2), which Chrome runs: 16-bit dequantisation and sums,
/// 32-bit products (pmaddwd), the workspace saturated to 16 bits, the output saturated (not wrapped) to 0–255.
/// Equal to the C version for valid data; differs only on corrupt coefficients, where Chrome's picture is this.
fn idct_simd(coef: &[i16; 64], q: &[u32; 64], out: &mut [u8; 64]) {
    const CB: i32 = 13;
    const P1: i32 = 2;
    let (f0298, f0390, f0541, f0765, f0899, f1175, f1501, f1847, f1961, f2053, f2562, f3072) =
        (2446i32, 3196, 4433, 6270, 7373, 9633, 12299, 15137, 16069, 16819, 20995, 25172);
    let sat16 = |v: i32| v.clamp(-32768, 32767) as i16;
    let w16 = |v: i32| v as i16 as i32;
    // One 1-D pass over 8 values (16-bit in), returning 32-bit results descaled by `shift`.
    let pass = |v: [i32; 8], shift: i32| -> [i32; 8] {
        let rnd = 1i32 << (shift - 1);
        let (z2, z3) = (v[2], v[6]);
        let tmp3 = z2.wrapping_mul(f0541 + f0765).wrapping_add(z3.wrapping_mul(f0541));
        let tmp2 = z2.wrapping_mul(f0541).wrapping_add(z3.wrapping_mul(f0541 - f1847));
        let tmp0 = w16(v[0] + v[4]) << CB;
        let tmp1 = w16(v[0] - v[4]) << CB;
        let (tmp10, tmp13, tmp11, tmp12) = (tmp0.wrapping_add(tmp3), tmp0.wrapping_sub(tmp3), tmp1.wrapping_add(tmp2), tmp1.wrapping_sub(tmp2));
        let (t0, t1, t2, t3) = (v[7], v[5], v[3], v[1]);
        let (z3, z4) = (w16(t0 + t2), w16(t1 + t3));
        let z3p = z3.wrapping_mul(f1175 - f1961).wrapping_add(z4.wrapping_mul(f1175));
        let z4p = z3.wrapping_mul(f1175).wrapping_add(z4.wrapping_mul(f1175 - f0390));
        let t0p = t0.wrapping_mul(f0298 - f0899).wrapping_add(t3.wrapping_mul(-f0899)).wrapping_add(z3p);
        let t3p = t0.wrapping_mul(-f0899).wrapping_add(t3.wrapping_mul(f1501 - f0899)).wrapping_add(z4p);
        let t1p = t1.wrapping_mul(f2053 - f2562).wrapping_add(t2.wrapping_mul(-f2562)).wrapping_add(z4p);
        let t2p = t1.wrapping_mul(-f2562).wrapping_add(t2.wrapping_mul(f3072 - f2562)).wrapping_add(z3p);
        let d = |x: i32| x.wrapping_add(rnd) >> shift;
        [
            d(tmp10.wrapping_add(t3p)),
            d(tmp11.wrapping_add(t2p)),
            d(tmp12.wrapping_add(t1p)),
            d(tmp13.wrapping_add(t0p)),
            d(tmp13.wrapping_sub(t0p)),
            d(tmp12.wrapping_sub(t1p)),
            d(tmp11.wrapping_sub(t2p)),
            d(tmp10.wrapping_sub(t3p)),
        ]
    };
    let mut ws = [0i16; 64];
    let dq = |i: usize| ((coef[i] as i32).wrapping_mul(q[i] as i32)) as i16 as i32;
    if coef[8..].iter().all(|&c| c == 0) {
        // Every AC coefficient zero: each column is its DC, shifted in 16 bits.
        for c in 0..8 {
            let v = (dq(c) << P1) as i16;
            for r in 0..8 {
                ws[r * 8 + c] = v;
            }
        }
    } else {
        for c in 0..8 {
            let col = pass(std::array::from_fn(|r| dq(r * 8 + c)), CB - P1);
            for r in 0..8 {
                ws[r * 8 + c] = sat16(col[r]);
            }
        }
    }
    for r in 0..8 {
        let row = pass(std::array::from_fn(|c| ws[r * 8 + c] as i32), CB + P1 + 3);
        for c in 0..8 {
            // packssdw, packsswb, then + 128 (CENTERJSAMPLE).
            out[r * 8 + c] = (sat16(row[c]) as i32).clamp(-128, 127).wrapping_add(128) as u8;
        }
    }
}

/// jpeg_idct_islow: dequantized coefficients (natural order) → 8×8 samples. 32-bit wrapping arithmetic.
fn idct_islow(coef: &[i16; 64], q: &[u32; 64], out: &mut [u8; 64]) {
    const CB: i32 = 13;
    const P1: i32 = 2;
    let descale = |x: i32, n: i32| x.wrapping_add(1 << (n - 1)) >> n;
    let m = |a: i32, b: i32| a.wrapping_mul(b);
    let (f0298, f0390, f0541, f0765, f0899, f1175, f1501, f1847, f1961, f2053, f2562, f3072) =
        (2446, 3196, 4433, 6270, 7373, 9633, 12299, 15137, 16069, 16819, 20995, 25172);
    let mut ws = [0i32; 64];
    for c in 0..8 {
        let dq = |r: usize| (coef[r * 8 + c] as i32).wrapping_mul(q[r * 8 + c] as i32);
        if (1..8).all(|r| coef[r * 8 + c] == 0) {
            let dc = dq(0) << P1;
            for r in 0..8 {
                ws[r * 8 + c] = dc;
            }
            continue;
        }
        let (z2, z3) = (dq(2), dq(6));
        let z1 = m(z2.wrapping_add(z3), f0541);
        let tmp2 = z1.wrapping_add(m(z3, -f1847));
        let tmp3 = z1.wrapping_add(m(z2, f0765));
        let (z2, z3) = (dq(0), dq(4));
        let tmp0 = z2.wrapping_add(z3) << CB;
        let tmp1 = z2.wrapping_sub(z3) << CB;
        let (tmp10, tmp13, tmp11, tmp12) = (tmp0.wrapping_add(tmp3), tmp0.wrapping_sub(tmp3), tmp1.wrapping_add(tmp2), tmp1.wrapping_sub(tmp2));
        let (t0, t1, t2, t3) = (dq(7), dq(5), dq(3), dq(1));
        let (z1, z2, z3, z4) = (t0.wrapping_add(t3), t1.wrapping_add(t2), t0.wrapping_add(t2), t1.wrapping_add(t3));
        let z5 = m(z3.wrapping_add(z4), f1175);
        let (t0, t1, t2, t3) = (m(t0, f0298), m(t1, f2053), m(t2, f3072), m(t3, f1501));
        let (z1, z2, z3, z4) = (m(z1, -f0899), m(z2, -f2562), m(z3, -f1961).wrapping_add(z5), m(z4, -f0390).wrapping_add(z5));
        let (t0, t1, t2, t3) = (t0.wrapping_add(z1).wrapping_add(z3), t1.wrapping_add(z2).wrapping_add(z4), t2.wrapping_add(z2).wrapping_add(z3), t3.wrapping_add(z1).wrapping_add(z4));
        let s = CB - P1;
        ws[c] = descale(tmp10.wrapping_add(t3), s);
        ws[56 + c] = descale(tmp10.wrapping_sub(t3), s);
        ws[8 + c] = descale(tmp11.wrapping_add(t2), s);
        ws[48 + c] = descale(tmp11.wrapping_sub(t2), s);
        ws[16 + c] = descale(tmp12.wrapping_add(t1), s);
        ws[40 + c] = descale(tmp12.wrapping_sub(t1), s);
        ws[24 + c] = descale(tmp13.wrapping_add(t0), s);
        ws[32 + c] = descale(tmp13.wrapping_sub(t0), s);
    }
    for r in 0..8 {
        let w = &ws[r * 8..r * 8 + 8];
        let o = &mut out[r * 8..r * 8 + 8];
        if w[1..].iter().all(|&v| v == 0) {
            let v = idct_limit(descale(w[0], P1 + 3));
            o.fill(v);
            continue;
        }
        let (z2, z3) = (w[2], w[6]);
        let z1 = m(z2.wrapping_add(z3), f0541);
        let tmp2 = z1.wrapping_add(m(z3, -f1847));
        let tmp3 = z1.wrapping_add(m(z2, f0765));
        let tmp0 = w[0].wrapping_add(w[4]) << CB;
        let tmp1 = w[0].wrapping_sub(w[4]) << CB;
        let (tmp10, tmp13, tmp11, tmp12) = (tmp0.wrapping_add(tmp3), tmp0.wrapping_sub(tmp3), tmp1.wrapping_add(tmp2), tmp1.wrapping_sub(tmp2));
        let (t0, t1, t2, t3) = (w[7], w[5], w[3], w[1]);
        let (z1, z2, z3, z4) = (t0.wrapping_add(t3), t1.wrapping_add(t2), t0.wrapping_add(t2), t1.wrapping_add(t3));
        let z5 = m(z3.wrapping_add(z4), f1175);
        let (t0, t1, t2, t3) = (m(t0, f0298), m(t1, f2053), m(t2, f3072), m(t3, f1501));
        let (z1, z2, z3, z4) = (m(z1, -f0899), m(z2, -f2562), m(z3, -f1961).wrapping_add(z5), m(z4, -f0390).wrapping_add(z5));
        let (t0, t1, t2, t3) = (t0.wrapping_add(z1).wrapping_add(z3), t1.wrapping_add(z2).wrapping_add(z4), t2.wrapping_add(z2).wrapping_add(z3), t3.wrapping_add(z1).wrapping_add(z4));
        let s = CB + P1 + 3;
        o[0] = idct_limit(descale(tmp10.wrapping_add(t3), s));
        o[7] = idct_limit(descale(tmp10.wrapping_sub(t3), s));
        o[1] = idct_limit(descale(tmp11.wrapping_add(t2), s));
        o[6] = idct_limit(descale(tmp11.wrapping_sub(t2), s));
        o[2] = idct_limit(descale(tmp12.wrapping_add(t1), s));
        o[5] = idct_limit(descale(tmp12.wrapping_sub(t1), s));
        o[3] = idct_limit(descale(tmp13.wrapping_add(t0), s));
        o[4] = idct_limit(descale(tmp13.wrapping_sub(t0), s));
    }
}

pub struct Decoded {
    pub width: usize,
    pub height: usize,
    /// RGBA, opaque.
    pub rgba: Vec<u8>,
    /// libjpeg's "Corrupt JPEG data" warnings.
    pub warnings: u32,
}

/// Decode a baseline 4:2:0 or 4:4:4 JPEG of the kind `encode` writes (scan data possibly corrupt), as
/// libjpeg-turbo does with islow IDCT and fancy upsampling. None when the headers can't be read.
pub fn decode(data: &[u8]) -> Option<Decoded> {
    let mut qt = [[0u32; 64]; 4];
    let mut huffs: [Option<Huff>; 8] = Default::default();
    let (mut w, mut h) = (0usize, 0usize);
    let mut comps: Vec<(u8, usize, usize, usize)> = Vec::new(); // id, hs, vs, tq
    let mut scan: Vec<(usize, usize, usize)> = Vec::new(); // comp index, dc table, ac table
    let mut p = 2;
    if data.len() < 4 || data[0] != 0xff || data[1] != 0xd8 {
        return None;
    }
    let start;
    loop {
        if p + 4 > data.len() || data[p] != 0xff {
            return None;
        }
        let m = data[p + 1];
        let len = ((data[p + 2] as usize) << 8) | data[p + 3] as usize;
        let seg = data.get(p + 4..p + 2 + len)?;
        match m {
            0xdb => {
                let mut i = 0;
                while i < seg.len() {
                    let id = (seg[i] & 15) as usize;
                    if seg[i] >> 4 != 0 {
                        return None;
                    }
                    for k in 0..64 {
                        qt[id & 3][NATURAL[k]] = seg[i + 1 + k] as u32;
                    }
                    i += 65;
                }
            }
            0xc0 | 0xc1 => {
                h = ((seg[1] as usize) << 8) | seg[2] as usize;
                w = ((seg[3] as usize) << 8) | seg[4] as usize;
                let n = seg[5] as usize;
                for c in 0..n {
                    let s = &seg[6 + c * 3..9 + c * 3];
                    comps.push((s[0], (s[1] >> 4) as usize, (s[1] & 15) as usize, (s[2] & 3) as usize));
                }
            }
            0xc4 => {
                let mut i = 0;
                while i < seg.len() {
                    let tc = (seg[i] >> 4) as usize;
                    let th = (seg[i] & 3) as usize;
                    let bits: [u8; 16] = seg[i + 1..i + 17].try_into().ok()?;
                    let n: usize = bits.iter().map(|&b| b as usize).sum();
                    let vals = seg.get(i + 17..i + 17 + n)?;
                    huffs[tc * 4 + th] = Some(make_huff(&bits, vals));
                    i += 17 + n;
                }
            }
            0xda => {
                let n = seg[0] as usize;
                for c in 0..n {
                    let id = seg[1 + c * 2];
                    let t = seg[2 + c * 2];
                    let ci = comps.iter().position(|cc| cc.0 == id)?;
                    scan.push((ci, (t >> 4) as usize, (t & 15) as usize));
                }
                start = p + 2 + len;
                break;
            }
            0xc2 | 0xc3 | 0xc5..=0xcf => return None,
            _ => {}
        }
        p += 2 + len;
    }
    if w == 0 || h == 0 || comps.is_empty() || scan.len() != comps.len() {
        return None;
    }
    let hmax = comps.iter().map(|c| c.1).max()?;
    let vmax = comps.iter().map(|c| c.2).max()?;
    let (mcuw, mcuh) = (8 * hmax, 8 * vmax);
    let (mcux, mcuy) = (w.div_ceil(mcuw), h.div_ceil(mcuh));
    // Each component's samples over whole MCUs.
    let mut planes: Vec<Plane> = comps.iter().map(|c| Plane { w: mcux * c.1 * 8, h: mcuy * c.2 * 8, px: vec![0; mcux * c.1 * 8 * mcuy * c.2 * 8] }).collect();
    let mut br = BitReader { d: &data[start..], pos: 0, buf: 0, n: 0, zeros: 0, hit_marker: false, insufficient: false, warnings: 0 };
    let mut last_dc = vec![0i32; comps.len()];
    let mut blk = [0i16; 64];
    let mut px = [0u8; 64];
    for my in 0..mcuy {
        for mx in 0..mcux {
            // Out of data: the rest of the scan stays zero (uniform grey).
            let skip = br.insufficient;
            for &(ci, dt, at) in &scan {
                let (_, hs, vs, tq) = comps[ci];
                let (dch, ach) = (huffs[dt].as_ref()?, huffs[4 + at].as_ref()?);
                for by in 0..vs {
                    for bx in 0..hs {
                        blk.fill(0);
                        if !skip {
                            let s = br.decode(dch) as u32;
                            let diff = if s != 0 { extend(br.bits(s), s) } else { 0 };
                            last_dc[ci] = last_dc[ci].wrapping_add(diff);
                            blk[0] = last_dc[ci] as i16;
                            let mut k = 1;
                            while k < 64 {
                                let rs = br.decode(ach) as u32;
                                let (r, s) = (rs >> 4, rs & 15);
                                if s != 0 {
                                    k += r as usize;
                                    let v = extend(br.bits(s), s);
                                    blk[NATURAL[k]] = v as i16;
                                } else {
                                    if r != 15 {
                                        break;
                                    }
                                    k += 15;
                                }
                                k += 1;
                            }
                        }
                        idct_simd(&blk, &qt[tq], &mut px);
                        let pl = &mut planes[ci];
                        let (x0, y0) = ((mx * hs + bx) * 8, (my * vs + by) * 8);
                        for r in 0..8 {
                            pl.px[(y0 + r) * pl.w + x0..(y0 + r) * pl.w + x0 + 8].copy_from_slice(&px[r * 8..r * 8 + 8]);
                        }
                    }
                }
            }
        }
    }
    // Upsample each component to full size (fancy h2v2 / h2v1, or a copy), then YCbCr → RGB.
    let full: Vec<Vec<u8>> = comps
        .iter()
        .enumerate()
        .map(|(ci, c)| {
            let pl = &planes[ci];
            let (dw, dh) = ((w * c.1).div_ceil(hmax), (h * c.2).div_ceil(vmax));
            let at = |x: usize, y: usize| pl.px[y.min(dh - 1) * pl.w + x] as i32;
            if c.1 == hmax && c.2 == vmax {
                (0..h).flat_map(|y| (0..w).map(move |x| (y, x))).map(|(y, x)| at(x, y) as u8).collect()
            } else if hmax == 2 * c.1 && vmax == 2 * c.2 {
                let mut out = vec![0u8; (dw * 2) * (dh * 2)];
                let ow = dw * 2;
                for iy in 0..dh {
                    for v in 0..2 {
                        let near = iy;
                        let far = if v == 0 { iy.saturating_sub(1) } else { (iy + 1).min(dh - 1) };
                        let colsum = |x: usize| at(x, near) * 3 + at(x, far);
                        let row = &mut out[(iy * 2 + v) * ow..(iy * 2 + v + 1) * ow];
                        if dw == 1 {
                            let t = colsum(0);
                            row[0] = ((t * 4 + 8) >> 4) as u8;
                            row[1] = ((t * 4 + 7) >> 4) as u8;
                            continue;
                        }
                        let (mut last, mut this) = (colsum(0), colsum(0));
                        let mut next = colsum(1);
                        row[0] = ((this * 4 + 8) >> 4) as u8;
                        row[1] = ((this * 3 + next + 7) >> 4) as u8;
                        last = this;
                        this = next;
                        for x in 1..dw - 1 {
                            next = colsum(x + 1);
                            row[2 * x] = ((this * 3 + last + 8) >> 4) as u8;
                            row[2 * x + 1] = ((this * 3 + next + 7) >> 4) as u8;
                            last = this;
                            this = next;
                        }
                        row[2 * (dw - 1)] = ((this * 3 + last + 8) >> 4) as u8;
                        row[2 * (dw - 1) + 1] = ((this * 4 + 7) >> 4) as u8;
                    }
                }
                (0..h).flat_map(|y| (0..w).map(move |x| (y, x))).map(|(y, x)| out[y * ow + x]).collect()
            } else {
                // Other layouts: nearest (not written by `encode`).
                (0..h).flat_map(|y| (0..w).map(move |x| (y, x))).map(|(y, x)| at(x * c.1 / hmax, y * c.2 / vmax) as u8).collect()
            }
        })
        .collect();
    let mut rgba = vec![255u8; w * h * 4];
    const ONE_HALF: i32 = 1 << 15;
    let clamp = |v: i32| v.clamp(0, 255) as u8;
    for i in 0..w * h {
        if full.len() < 3 {
            let g = full[0][i];
            rgba[i * 4..i * 4 + 3].copy_from_slice(&[g, g, g]);
            continue;
        }
        let (y, cb, cr) = (full[0][i] as i32, full[1][i] as i32 - 128, full[2][i] as i32 - 128);
        let r = y + ((fix16(1.40200) * cr + ONE_HALF) >> 16);
        let g = y + ((-fix16(0.34414) * cb + ONE_HALF + -fix16(0.71414) * cr) >> 16);
        let b = y + ((fix16(1.77200) * cb + ONE_HALF) >> 16);
        rgba[i * 4] = clamp(r);
        rgba[i * 4 + 1] = clamp(g);
        rgba[i * 4 + 2] = clamp(b);
    }
    Some(Decoded { width: w, height: h, rgba, warnings: br.warnings })
}

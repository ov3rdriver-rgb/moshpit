//! JPEG corrupt (effects/drawn.ts `jpeg`): encode, overwrite random bytes of the scan, decode, repeat. The codec
//! (crate::jpeg) writes the bytes Chrome writes, so a seed hits the same bytes in both engines.

use crate::canvas::Canvas;
use crate::effect::{Ctx, EffectDef};
use crate::frame::Frame;
use crate::jpeg::{decode, encode};
use crate::params::*;
use crate::util::js_round;

/// Encode at most this long side (the size everything is authored at).
const JPEG_WORK: f64 = 1024.0;

/// The bytes of a canvas the way Chrome hands them to the encoder: premultiplied (blended on black).
fn canvas_rgba(c: &Canvas) -> Vec<u8> {
    c.pix.pixels().iter().flat_map(|p| [p.red(), p.green(), p.blue(), 255]).collect()
}

fn jpeg_inner(img: &Frame, p: &Params, c: &mut Ctx) -> Frame {
    let full = img.width.max(img.height) as f64;
    let down = if full > JPEG_WORK { JPEG_WORK / full } else { 1.0 };
    let w = js_round(img.width as f64 * down).max(1.0) as usize;
    let h = js_round(img.height as f64 * down).max(1.0) as usize;
    let mut cv = Canvas::from_frame(img);
    if down < 1.0 {
        let mut small = Canvas::new(w, h);
        small.ctx().draw_image_sized(&cv.pix, 0.0, 0.0, w as f64, h as f64);
        cv = small;
    }
    // Chrome's quality: an integer, quality × 100 + 0.5 truncated.
    let quality = (p.num("quality") * 100.0 + 0.5) as u32;
    let mut pass = 0.0;
    while pass < p.num("passes") {
        pass += 1.0;
        let src = encode(&canvas_rgba(&cv), w, h, quality);
        // The scan starts after the SOS header.
        let start = (0..src.len().saturating_sub(3))
            .find(|&i| src[i] == 0xff && src[i + 1] == 0xda)
            .map(|i| i + 2 + (((src[i + 2] as usize) << 8) | src[i + 3] as usize));
        let Some(start) = start.filter(|&s| s > 0) else { break };
        let mut hits = js_round(p.num("hits")) as i64;
        let mut ok = false;
        let mut attempt = 0;
        while attempt < 5 && !ok {
            attempt += 1;
            let mut b = src.clone();
            let end = b.len() - 2;
            for _ in 0..hits.max(0) {
                let pos = start + (c.rng.next() * (end - start) as f64).floor() as usize;
                if b[pos] == 0xff || b[pos - 1] == 0xff {
                    continue;
                }
                b[pos] = (c.rng.next() * 255.0).floor() as u8;
            }
            match decode(&b) {
                Some(d) => {
                    // A fresh canvas filled #7f7f7f, the decoded image drawn over it (opaque: it replaces it).
                    cv = Canvas::from_frame(&Frame::from_data(d.width, d.height, d.rgba));
                    ok = true;
                }
                None => hits = (hits >> 1).max(1),
            }
        }
    }
    if down < 1.0 {
        let mut big = Canvas::new(img.width, img.height);
        big.ctx().draw_image_sized(&cv.pix, 0.0, 0.0, img.width as f64, img.height as f64);
        cv = big;
    }
    cv.to_frame()
}

fn jpeg(img: Frame, p: &Params, c: &mut Ctx) -> Frame {
    let has_alpha = img.data.chunks_exact(4).any(|px| px[3] < 255);
    let mut out = jpeg_inner(&img, p, c);
    if has_alpha {
        for (o, s) in out.data.chunks_exact_mut(4).zip(img.data.chunks_exact(4)) {
            o[3] = s[3];
        }
    }
    out
}

pub fn defs() -> Vec<EffectDef> {
    vec![EffectDef::new(
        "jpeg",
        "JPEG corrupt",
        vec![num("quality", "Quality", 0.05, 0.95, 0.45, 0.01), num("hits", "Byte hits", 1.0, 120.0, 10.0, 1.0), num("passes", "Passes", 1.0, 4.0, 1.0, 1.0)],
        jpeg,
    )]
}

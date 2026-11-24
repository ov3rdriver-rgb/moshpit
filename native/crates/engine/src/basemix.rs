//! The base mix (basemix.ts): how a clip's fitted sources combine into one frame before the chain.

use crate::canvas::Canvas;
use crate::effect::Source;
use crate::frame::Frame;
use crate::params::*;
use crate::rng::Rng;
use crate::util::{js_round, wrap};
use std::f64::consts::PI;
use std::sync::OnceLock;

pub fn base_params() -> &'static Schema {
    static S: OnceLock<Schema> = OnceLock::new();
    S.get_or_init(|| {
        vec![
            enum_p("mode", "Mode", &["strips", "blocks", "collage", "layer", "luma key", "single"], "strips"),
            num("count", "Pieces", 2.0, 60.0, 6.0, 1.0),
            num("snap", "Grid snap", 2.0, 64.0, 12.0, 1.0),
            num("zoom", "Crop zoom", 0.0, 4.0, 1.2, 0.05),
            num("rot", "Rotate chance", 0.0, 1.0, 0.3, 0.01),
            enum_p("dir", "Direction", &["horizontal", "vertical"], "horizontal"),
            enum_p(
                "op",
                "Blend",
                &["difference", "screen", "multiply", "exclusion", "overlay", "hard-light", "lighter", "hue", "color-dodge"],
                "difference",
            ),
            num("alpha", "Opacity", 0.0, 1.0, 0.7, 0.01),
            source("a", "Source A", 0.0, false),
            source("b", "Source B", 1.0, false),
            num("thr", "Key level", 0.0, 255.0, 120.0, 1.0),
            boolean("inv", "Invert key", false),
            enum_p("fit", "Fit", &["cover", "contain", "stretch"], "cover"),
            num("px", "Position X", -1.0, 1.0, 0.0, 0.005),
            num("py", "Position Y", -1.0, 1.0, 0.0, 0.005),
            num("scale", "Scale", 0.05, 8.0, 1.0, 0.01),
            num("turn", "Rotate°", -180.0, 180.0, 0.0, 0.5),
        ]
    })
}

/// True when the fit is the plain centre-crop (an exact-size source needs no scaling pass).
pub fn fit_is_cover(b: &Params) -> bool {
    b.is("fit", "cover") && b.num("px") == 0.0 && b.num("py") == 0.0 && b.num("scale") == 1.0 && b.num("turn") == 0.0
}

/// One collage piece: a rectangle of source `src` (`sx`, `sy`, `sw`, `sh`) drawn into an `ow`×`oh` box centred
/// on (`tx`, `ty`), turned by `rot` (0 or a quarter turn).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Piece {
    pub src: usize,
    pub tx: f64,
    pub ty: f64,
    pub rot: f64,
    pub sx: f64,
    pub sy: f64,
    pub sw: f64,
    pub sh: f64,
    pub ow: f64,
    pub oh: f64,
}

/// The collage's pieces, in drawing order, from `rng` exactly as the collage draws them (so a GPU drawing them
/// matches the CPU, and leaves `rng` where the CPU would).
pub fn collage_pieces(n: usize, w: usize, h: usize, rng: &mut Rng, b: &Params, k: f64) -> Vec<Piece> {
    let (wf, hf) = (w as f64, h as f64);
    let sn = js_round(b.num("snap") * k).max(2.0);
    let snap = |v: f64| sn.max(js_round(v / sn) * sn);
    let mut out = vec![];
    let mut i = 0.0;
    while i < b.num("count") {
        let tw = snap((0.08 + rng.next() * 0.38) * wf);
        let th = snap((0.08 + rng.next() * 0.38) * hf);
        let dx = (rng.next() * ((wf - tw) / sn + 1.0).max(1.0)).floor() * sn;
        let dy = (rng.next() * ((hf - th) / sn + 1.0).max(1.0)).floor() * sn;
        let si = (rng.next() * n as f64).floor() as i64;
        let z = 1.0 + rng.next() * b.num("zoom");
        let turn = rng.next() < b.num("rot");
        let cw = (if turn { th } else { tw }) / z;
        let ch = (if turn { tw } else { th }) / z;
        let cx = rng.next() * (wf - cw).max(0.0);
        let cy = rng.next() * (hf - ch).max(0.0);
        let rot = if turn { if rng.next() < 0.5 { PI / 2.0 } else { -PI / 2.0 } } else { 0.0 };
        let (ow, oh) = if turn { (th, tw) } else { (tw, th) };
        out.push(Piece { src: wrap(si, n as i64) as usize, tx: dx + tw / 2.0, ty: dy + th / 2.0, rot, sx: cx, sy: cy, sw: cw.min(wf), sh: ch.min(hf), ow, oh });
        i += 1.0;
    }
    out
}

/// How a clip's sources combine, decided before any pixels exist: one source shown as it is, or pieces of them
/// (collage, blocks, strips) in drawing order. A host that holds the sources elsewhere (the GPU) draws it there.
#[derive(Clone, Debug, PartialEq)]
pub enum MixPlan {
    Single(usize),
    Pieces(Vec<Piece>),
}

/// The plan for `n` sources in a `w`×`h` frame, drawing from `rng` as the base mix would (None for the layer and
/// luma key modes, which read pixels).
pub fn mix_plan(n: usize, w: usize, h: usize, rng: &mut Rng, b: &Params, k: f64) -> Option<MixPlan> {
    if n == 0 {
        return None;
    }
    Some(match b.str("mode") {
        "single" => MixPlan::Single(wrap(js_round(b.num("a")) as i64, n as i64) as usize),
        "collage" => MixPlan::Pieces(collage_pieces(n, w, h, rng, b, k)),
        "blocks" => MixPlan::Pieces(blocks_pieces(n, w, h, rng, b)),
        "strips" => MixPlan::Pieces(strips_pieces(n, w, h, rng, b)),
        _ => return None,
    })
}

/// A rectangle copied in place, as a piece (strips and blocks).
fn in_place(src: usize, x: f64, y: f64, w: f64, h: f64) -> Piece {
    Piece { src, tx: x + w / 2.0, ty: y + h / 2.0, rot: 0.0, sx: x, sy: y, sw: w, sh: h, ow: w, oh: h }
}

/// The strips (each a band of one source, copied in place), from `rng` exactly as the base mix draws them.
pub fn strips_pieces(n: usize, w: usize, h: usize, rng: &mut Rng, b: &Params) -> Vec<Piece> {
    let (wf, hf) = (w as f64, h as f64);
    let pick = |prev: i64, rng: &mut Rng| -> i64 {
        if n < 2 {
            return 0;
        }
        loop {
            let i = (rng.next() * n as f64).floor() as i64;
            if i != prev {
                return i;
            }
        }
    };
    let count = b.num("count");
    let mut ws = Vec::new();
    let mut tot = 0.0;
    let mut i = 0.0;
    while i < count {
        let w = 0.3 + rng.next();
        ws.push(w);
        tot += w;
        i += 1.0;
    }
    let horiz = b.is("dir", "horizontal");
    let len = if horiz { hf } else { wf };
    let (mut pos, mut prev) = (0.0, -1);
    let mut out = vec![];
    for w in ws {
        let sz = (w / tot) * len;
        let si = pick(prev, rng);
        prev = si;
        let src = wrap(si, n as i64) as usize;
        out.push(if horiz { in_place(src, 0.0, pos, wf, sz + 1.0) } else { in_place(src, pos, 0.0, sz + 1.0, hf) });
        pos += sz;
    }
    out
}

/// The blocks (a grid, each cell from a random source, copied in place), from `rng` as the base mix draws them.
pub fn blocks_pieces(n: usize, w: usize, h: usize, rng: &mut Rng, b: &Params) -> Vec<Piece> {
    let (wf, hf) = (w as f64, h as f64);
    let cols = b.num("count");
    let rows = js_round((cols * hf) / wf).max(1.0);
    let (cw, ch) = (wf / cols, hf / rows);
    let mut out = vec![];
    let mut r = 0.0;
    while r < rows {
        let mut q = 0.0;
        while q < cols {
            let si = (rng.next() * n as f64).floor() as i64;
            out.push(in_place(wrap(si, n as i64) as usize, q * cw, r * ch, cw + 1.0, ch + 1.0));
            q += 1.0;
        }
        r += 1.0;
    }
    out
}

/// The collage drawn from its pieces (`collage_pieces`), on the CPU.
pub fn draw_collage(srcs: &[Source], w: usize, h: usize, pieces: &[Piece]) -> Frame {
    let mut c = Canvas::new(w, h);
    {
        let mut x = c.ctx();
        for p in pieces {
            x.save();
            x.translate(p.tx, p.ty);
            if p.rot != 0.0 {
                x.rotate(p.rot);
            }
            x.draw_image_sub(&srcs[p.src].canvas.pix, p.sx, p.sy, p.sw, p.sh, -p.ow / 2.0, -p.oh / 2.0, p.ow, p.oh);
            x.restore();
        }
    }
    c.to_frame()
}

/// Combine a clip's sources (fitted to W×H) into one frame. Collage gaps stay transparent.
pub fn base_mix(srcs: &[Source], w: usize, h: usize, rng: &mut Rng, b: &Params, k: f64) -> Frame {
    let mut c = Canvas::new(w, h);
    let n = srcs.len();
    let s = |i: i64| &srcs[wrap(i, n as i64) as usize].canvas.pix;
    let mode = b.str("mode");
    {
        let mut x = c.ctx();
        match mode {
            "strips" | "blocks" => {
                let pieces = if mode == "strips" { strips_pieces(n, w, h, rng, b) } else { blocks_pieces(n, w, h, rng, b) };
                for p in pieces {
                    x.draw_image_sub(s(p.src as i64), p.sx, p.sy, p.sw, p.sh, p.sx, p.sy, p.sw, p.sh);
                }
            }            "collage" => {
                drop(x);
                return draw_collage(srcs, w, h, &collage_pieces(n, w, h, rng, b, k));
            }
            "layer" => {
                x.draw_image(s(0), 0.0, 0.0);
                x.set_composite(b.str("op"));
                x.set_alpha(b.num("alpha"));
                for i in 1..n {
                    x.draw_image(s(i as i64), 0.0, 0.0);
                }
            }
            "luma key" => {
                let mut a = srcs[wrap(b.num("a") as i64, n as i64) as usize].frame.clone();
                let bd = &srcs[wrap(b.num("b") as i64, n as i64) as usize].frame.data;
                let (thr, inv) = (b.num("thr"), b.bool("inv"));
                let d = &mut a.data;
                for i in (0..d.len()).step_by(4) {
                    let l = d[i] as f64 * 0.299 + d[i + 1] as f64 * 0.587 + d[i + 2] as f64 * 0.114;
                    if (l > thr) != inv {
                        d[i] = bd[i];
                        d[i + 1] = bd[i + 1];
                        d[i + 2] = bd[i + 2];
                    }
                }
                return a;
            }
            _ => x.draw_image(s(b.num("a") as i64), 0.0, 0.0),
        }
    }
    c.to_frame()
}

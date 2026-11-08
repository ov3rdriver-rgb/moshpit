//! Track (effects/track.ts): follow a face, a colour, the brightest or darkest thing, then hold it still, centre
//! it, punch in on it or mark it, and optionally pin another source to it.

use crate::canvas::Canvas;
use crate::effect::{Ctx, EffectDef};
use crate::effects::drawn::detect_faces;
use crate::frame::Frame;
use crate::params::*;
use crate::util::*;

#[derive(Clone, Copy, Debug)]
struct Pt {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

/// The centre of the largest blob of a kind (a colour, bright, dark), in pixels.
fn find_blob(img: &Frame, kind: &str, hex: &str, tol: f64) -> Option<Pt> {
    let (w, h) = (img.width, img.height);
    let d = &img.data;
    let s = js_round(w.max(h) as f64 / 220.0).max(1.0) as usize;
    let (gw, gh) = (w / s, h / s);
    let mut m = vec![0u8; gw * gh];
    let [r0, g0, b0] = hex2rgb(hex);
    let th = hsv(r0, g0, b0)[0];
    for gy in 0..gh {
        for gx in 0..gw {
            let i = (gy * s * w + gx * s) * 4;
            let (r, g, b) = (d[i] as f64, d[i + 1] as f64, d[i + 2] as f64);
            if d[i + 3] < 128 {
                continue;
            }
            if kind == "colour" {
                let [hh, sa, va] = hsv(r, g, b);
                if sa >= 0.3 && va > 0.12 {
                    let dh = (hh - th).abs();
                    m[gy * gw + gx] = (dh.min(360.0 - dh) <= tol) as u8;
                }
            } else {
                let l = r * 0.299 + g * 0.587 + b * 0.114;
                m[gy * gw + gx] = (if kind == "brightest" { l > 200.0 } else { l < 55.0 }) as u8;
            }
        }
    }
    let (lab, sizes) = components(&m, gw, gh);
    let mut best = 0;
    for l in 1..sizes.len() {
        if sizes[l] > sizes[best] {
            best = l;
        }
    }
    if best == 0 || sizes[best] < 3 {
        return None;
    }
    let (mut sx, mut sy, mut n, mut x0, mut x1, mut y0, mut y1) = (0.0, 0.0, 0.0, gw, 0, gh, 0);
    for (i, l) in lab.iter().enumerate() {
        if *l as usize == best {
            let (gx, gy) = (i % gw, i / gw);
            sx += gx as f64;
            sy += gy as f64;
            n += 1.0;
            x0 = x0.min(gx);
            x1 = x1.max(gx);
            y0 = y0.min(gy);
            y1 = y1.max(gy);
        }
    }
    let sf = s as f64;
    Some(Pt { x: (sx / n + 0.5) * sf, y: (sy / n + 0.5) * sf, w: (x1 - x0 + 1) as f64 * sf, h: (y1 - y0 + 1) as f64 * sf })
}

/// The face nearest the anchor: the host's detector, its landmarker, or the classic skin-tone finder.
fn find_face(img: &Frame, ax: f64, ay: f64) -> Option<Pt> {
    let v = crate::vision::get();
    let mut boxes: Option<Vec<[f64; 4]>> = v.as_ref().and_then(|v| v.face_boxes(img)).and_then(Result::ok);
    if boxes.is_none() {
        boxes = v.as_ref().and_then(|v| v.faces(img).ok()).map(|m| m.iter().map(|m| m.bbox).collect());
    }
    let boxes = boxes.unwrap_or_else(|| detect_faces(img).iter().map(|b| [b.x, b.y, b.w, b.h]).collect());
    let mut c: Vec<Pt> = boxes.iter().map(|b| Pt { x: b[0] + b[2] / 2.0, y: b[1] + b[3] / 2.0, w: b[2], h: b[3] }).collect();
    c.sort_by(|a, b| {
        let d = hypot(a.x - ax, a.y - ay) - hypot(b.x - ax, b.y - ay);
        d.partial_cmp(&0.0).unwrap_or(std::cmp::Ordering::Equal)
    });
    c.first().copied()
}

fn track(img: Frame, p: &Params, c: &mut Ctx) -> Frame {
    let (w, h) = (img.width as f64, img.height as f64);
    let (ax, ay) = (p.num("x") * w, p.num("y") * h);
    let what = p.str("what");
    let found = if what == "face" { find_face(&img, ax, ay) } else { find_blob(&img, what, p.str("target"), p.num("tol")) };
    let Some(f) = found else {
        c.note(if what == "face" { "no face found" } else { "nothing to follow" });
        return img;
    };
    c.note(format!("{what} at {}%, {}%", js_round((100.0 * f.x) / w), js_round((100.0 * f.y) / h)));
    let src = Canvas::from_frame(&img);
    let mut cv = Canvas::new(img.width, img.height);
    {
        let mut x = cv.ctx();
        let (mut px, mut py) = (f.x, f.y);
        let action = p.str("action");
        if action == "hold still" || action == "centre" {
            let (tx, ty) = if action == "centre" { (w / 2.0, h / 2.0) } else { (ax, ay) };
            let (dx, dy) = (js_round(tx - f.x), js_round(ty - f.y));
            if p.is("edge", "wrap") {
                for j in -1..=1 {
                    for i in -1..=1 {
                        x.draw_image(&src.pix, dx + i as f64 * w, dy + j as f64 * h);
                    }
                }
            } else {
                x.draw_image(&src.pix, dx, dy);
            }
            px = f.x + dx;
            py = f.y + dy;
        } else if action == "zoom in" {
            x.save();
            x.translate(f.x, f.y);
            x.scale(p.num("zoom"), p.num("zoom"));
            x.translate(-f.x, -f.y);
            x.draw_image(&src.pix, 0.0, 0.0);
            x.restore();
        } else {
            x.draw_image(&src.pix, 0.0, 0.0);
            if action == "mark" {
                let r = f.w.max(f.h) / 2.0 + 6.0 * c.k;
                x.set_stroke("#39ff6a");
                x.set_line_width((1.5 * c.k).max(1.0));
                x.begin_path();
                x.circle(f.x, f.y, r);
                x.stroke();
                x.begin_path();
                x.move_to(f.x - r * 1.4, f.y);
                x.line_to(f.x + r * 1.4, f.y);
                x.move_to(f.x, f.y - r * 1.4);
                x.line_to(f.x, f.y + r * 1.4);
                x.stroke();
            }
        }
        if p.bool("pinOn") && !c.sources.is_empty() {
            let n = c.sources.len() as i64;
            let s = &c.sources[wrap(js_round(p.num("pin")) as i64, n) as usize].canvas;
            let pw = p.num("pinSize") * w;
            let ph = (pw * s.height() as f64) / (s.width() as f64).max(1.0);
            x.draw_image_sized(&s.pix, px + p.num("pinX") * w - pw / 2.0, py + p.num("pinY") * h - ph / 2.0, pw, ph);
        }
    }
    cv.to_frame()
}

pub fn defs() -> Vec<EffectDef> {
    vec![EffectDef::new(
        "track",
        "Track",
        vec![
            enum_p("what", "Follow", &["face", "colour", "brightest", "darkest"], "face"),
            color("target", "Colour", "#ff2a2a"),
            num("tol", "Hue range °", 2.0, 90.0, 22.0, 1.0),
            num_pick("x", "Anchor X", 0.0, 1.0, 0.5, 0.005, "x"),
            num_pick("y", "Anchor Y", 0.0, 1.0, 0.5, 0.005, "y"),
            enum_p("action", "Then", &["hold still", "centre", "zoom in", "mark", "nothing"], "hold still"),
            num("zoom", "Zoom", 1.0, 6.0, 2.0, 0.05),
            enum_p("edge", "Edges", &["clear", "wrap"], "clear"),
            boolean("pinOn", "Pin a source to it", false),
            source("pin", "Pinned source", 1.0, false),
            num("pinSize", "Pin size", 0.05, 2.0, 0.4, 0.01),
            num("pinX", "Pin offset X", -1.0, 1.0, 0.0, 0.01),
            num("pinY", "Pin offset Y", -1.0, 1.0, 0.0, 0.01),
        ],
        track,
    )]
}

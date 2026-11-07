//! Generators (generators.ts): pictures made from settings instead of a file (a solid colour, a gradient,
//! text). A generator is a media item with `generator` set; it is drawn at the item's size, settings authored at
//! 1024 px like effects.

use crate::canvas::{Align, Baseline, Canvas, Gradient};
use crate::frame::Frame;
use crate::params::*;
use crate::rng::hash_str;
use crate::util::{hypot, js_round};
use model::Obj;
use std::f64::consts::PI;
use std::sync::OnceLock;

pub struct GeneratorDef {
    pub kind: &'static str,
    pub label: &'static str,
    pub params: Schema,
    pub draw: fn(&mut crate::canvas::Ctx, f64, f64, &Params, f64),
}

pub fn generators() -> &'static [GeneratorDef] {
    static G: OnceLock<Vec<GeneratorDef>> = OnceLock::new();
    G.get_or_init(|| {
        vec![
            GeneratorDef {
                kind: "solid",
                label: "Solid colour",
                params: vec![color("color", "Colour", "#ff45d6"), num("alpha", "Opacity", 0.0, 1.0, 1.0, 0.01)],
                draw: |x, w, h, p, _| {
                    x.set_alpha(p.num("alpha"));
                    x.set_fill(p.str("color"));
                    x.fill_rect(0.0, 0.0, w, h);
                },
            },
            GeneratorDef {
                kind: "gradient",
                label: "Gradient",
                params: vec![
                    enum_p("shape", "Shape", &["linear", "radial"], "linear"),
                    color("from", "From", "#13163a"),
                    color("to", "To", "#ff8a5b"),
                    num("angle", "Angle°", 0.0, 360.0, 90.0, 1.0),
                    num("cx", "Centre X", 0.0, 1.0, 0.5, 0.01),
                    num("cy", "Centre Y", 0.0, 1.0, 0.5, 0.01),
                    num("radius", "Radius", 0.05, 2.0, 0.7, 0.01),
                    num("mid", "Midpoint", 0.05, 0.95, 0.5, 0.01),
                ],
                draw: |x, w, h, p, _| {
                    let mut g = if p.is("shape", "linear") {
                        // Through the centre, long enough to cover the corners at any angle.
                        let a = (p.num("angle") * PI) / 180.0;
                        let r = hypot(w, h) / 2.0;
                        let (dx, dy) = (a.cos() * r, a.sin() * r);
                        Gradient::Linear { x0: w / 2.0 - dx, y0: h / 2.0 - dy, x1: w / 2.0 + dx, y1: h / 2.0 + dy, stops: vec![] }
                    } else {
                        Gradient::Radial { cx: p.num("cx") * w, cy: p.num("cy") * h, r: p.num("radius") * w.max(h), stops: vec![] }
                    };
                    g.add_stop(0.0, p.str("from"));
                    g.add_stop(p.num("mid"), &mix_hex(p.str("from"), p.str("to"), 0.5));
                    g.add_stop(1.0, p.str("to"));
                    x.set_fill_gradient(g);
                    x.fill_rect(0.0, 0.0, w, h);
                },
            },
            GeneratorDef {
                kind: "text",
                label: "Text",
                params: vec![
                    ParamDef { kind: Kind::Text { default: "MOSHPIT", multiline: true, suggest: None }, ..text("text", "Text", "MOSHPIT") },
                    ParamDef { kind: Kind::Text { default: "Impact", multiline: false, suggest: Some("fonts") }, ..text("font", "Font", "Impact") },
                    num("size", "Size", 8.0, 600.0, 160.0, 1.0),
                    enum_p("weight", "Weight", &["normal", "bold"], "normal"),
                    color("color", "Colour", "#ffffff"),
                    enum_p("align", "Align", &["left", "center", "right"], "center"),
                    num("x", "Position X", 0.0, 1.0, 0.5, 0.005),
                    num("y", "Position Y", 0.0, 1.0, 0.5, 0.005),
                    num("spacing", "Line spacing", 0.6, 2.5, 1.1, 0.05),
                    num("tracking", "Tracking", -0.2, 1.0, 0.0, 0.01),
                    color("bg", "Background", "#000000"),
                    num("bgAlpha", "Background opacity", 0.0, 1.0, 0.0, 0.01),
                ],
                draw: |x, w, h, p, k| {
                    if p.num("bgAlpha") > 0.0 {
                        x.set_alpha(p.num("bgAlpha"));
                        x.set_fill(p.str("bg"));
                        x.fill_rect(0.0, 0.0, w, h);
                        x.set_alpha(1.0);
                    }
                    let size = (p.num("size") * k).max(1.0);
                    let text = p.str("text").to_string();
                    let lines: Vec<&str> = text.split('\n').collect();
                    let lh = size * p.num("spacing");
                    x.set_font(&format!("{} {}px {}", p.str("weight"), model::jsnum::to_js_string(size), font_family(p.str("font"))));
                    x.set_fill(p.str("color"));
                    x.set_align(match p.str("align") {
                        "left" => Align::Left,
                        "right" => Align::Right,
                        _ => Align::Center,
                    });
                    x.set_baseline(Baseline::Middle);
                    x.set_letter_spacing(p.num("tracking") * size);
                    let x0 = p.num("x") * w;
                    let y0 = p.num("y") * h - ((lines.len() as f64 - 1.0) * lh) / 2.0;
                    for (i, line) in lines.iter().enumerate() {
                        x.fill_text(line, x0, y0 + i as f64 * lh);
                    }
                },
            },
        ]
    })
}

pub fn generator(kind: &str) -> Option<&'static GeneratorDef> {
    generators().iter().find(|g| g.kind == kind)
}

const GENERIC_FONTS: [&str; 9] = ["serif", "sans-serif", "monospace", "cursive", "fantasy", "system-ui", "ui-serif", "ui-sans-serif", "ui-monospace"];

/// A font name as CSS wants it: family names quoted (a comma-separated stack is passed through), generics bare.
pub fn font_family(name: &str) -> String {
    let n = if name.trim().is_empty() { "sans-serif" } else { name.trim() };
    if n.contains(',') || n.starts_with('"') || n.starts_with('\'') {
        return n.to_string();
    }
    let l = n.to_lowercase();
    if GENERIC_FONTS.contains(&l.as_str()) { l } else { format!("\"{}\"", n.replace('"', "")) }
}

fn mix_hex(a: &str, b: &str, t: f64) -> String {
    let c = |h: &str, i: usize| h.get(1 + i * 2..3 + i * 2).and_then(|s| i64::from_str_radix(s, 16).ok()).unwrap_or(0) as f64;
    let v = |i: usize| format!("{:02x}", js_round(c(a, i) * (1.0 - t) + c(b, i) * t) as i64);
    format!("#{}{}{}", v(0), v(1), v(2))
}

/// Draw a generator at w×h (settings authored at 1024 px).
pub fn draw_generator(kind: &str, params: &Obj, w: usize, h: usize) -> Frame {
    let mut c = Canvas::new(w, h);
    if let Some(def) = generator(kind) {
        let p = Params(resolve(&def.params, params));
        let k = w.max(h) as f64 / 1024.0;
        let mut x = c.ctx();
        (def.draw)(&mut x, w as f64, h as f64, &p, k);
    }
    c.to_frame()
}

/// A media hash for a generator: its settings and the size it was made at, so caches follow edits.
pub fn generator_hash(kind: &str, params: &Obj, w: f64, h: f64) -> String {
    let resolved = generator(kind).map(|d| resolve(&d.params, params)).unwrap_or_default();
    let json = serde_json::to_string(&resolved).unwrap_or_default();
    format!("gen-{kind}-{}x{}-{:x}", model::jsnum::to_js_string(w), model::jsnum::to_js_string(h), hash_str(&json))
}

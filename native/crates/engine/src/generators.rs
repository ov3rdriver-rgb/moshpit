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
            // Native only: procedural cyber/techwear graphics from a seed (hud.rs). The seed is a number, so it can
            // be automated: a curve or the music steps through designs.
            GeneratorDef {
                kind: "glyph",
                label: "Glyph",
                // Each kind has its own settings (shown for that kind only: the app's visible.rs); with the kind
                // left to the seed, the seed picks them too. Lists with "seed" leave that choice to the seed.
                params: vec![
                    num("seed", "Seed", 0.0, 9999.0, 1.0, 1.0),
                    enum_p("kind", "Kind", &crate::hud::GLYPH_KINDS, "any"),
                    // Emblem.
                    enum_p("arrange", "Arrangement", &crate::hud::GLYPH_ARRANGE, "any"),
                    num("fold", "Repeats", 2.0, 12.0, 4.0, 1.0),
                    num("gridCols", "Grid columns", 1.0, 6.0, 2.0, 1.0),
                    num("gridRows", "Grid rows", 1.0, 6.0, 2.0, 1.0),
                    num("bands", "Bands", 0.0, 8.0, 4.0, 1.0),
                    num("bandLen", "Band length", 1.0, 6.0, 4.0, 1.0),
                    num("segLen", "Segment length", 0.1, 0.8, 0.4, 0.01),
                    num("jogs", "Jogs", 0.0, 1.0, 0.25, 0.01),
                    enum_p("tips", "Tips", &crate::hud::GLYPH_TIPS, "mixed"),
                    enum_p("centre", "Centre", &crate::hud::GLYPH_CENTRES, "seed"),
                    num("centreSize", "Centre size", 0.05, 0.4, 0.14, 0.01),
                    num("centreDots", "Centre dots", 1.0, 7.0, 5.0, 1.0),
                    num("studs", "Studs", 0.0, 1.0, 0.0, 0.01),
                    boolean("overlap", "Overlap", false),
                    num("spacing", "Spacing", 0.0, 1.0, 0.3, 0.01),
                    num("parallel", "Parallel bands", 1.0, 3.0, 1.0, 1.0),
                    num("parGap", "Parallel gap", 0.1, 1.5, 0.5, 0.01),
                    num("vary", "Weight variation", 0.0, 1.0, 0.0, 0.01),
                    num("diag", "Diagonal bias", 0.0, 1.0, 0.5, 0.01),
                    num("arcs", "Brackets", 0.0, 4.0, 0.0, 1.0),
                    num("arcSpan", "Bracket span", 0.2, 0.95, 0.7, 0.01),
                    num("arcRadius", "Bracket radius", 0.3, 0.95, 0.8, 0.01),
                    num("arcRings", "Bracket rings", 1.0, 3.0, 1.0, 1.0),
                    boolean("ring", "Ring", false),
                    num("ringRadius", "Ring radius", 0.3, 0.95, 0.6, 0.01),
                    num("ringWidth", "Ring width", 0.5, 3.0, 1.2, 0.01),
                    num("teeth", "Ring teeth", 0.0, 12.0, 0.0, 1.0),
                    num("accDots", "Accent dots", 0.0, 7.0, 0.0, 1.0),
                    num("accRows", "Accent rows", 1.0, 2.0, 2.0, 1.0),
                    enum_p("accSides", "Accent sides", &crate::hud::GLYPH_ACC_SIDES, "top"),
                    num("aspect", "Stretch", -1.0, 1.0, 0.0, 0.01),
                    // Frame.
                    num("frShape", "Shape", 0.4, 1.0, 1.0, 0.01),
                    num("frCut", "Corner cut", 0.0, 1.0, 0.5, 0.01),
                    num("frArm", "Arm length", 0.2, 0.9, 0.55, 0.01),
                    boolean("frSlash", "Corner slashes", false),
                    num("frSlashLen", "Slash length", 0.3, 1.0, 0.7, 0.01),
                    enum_p("frMark", "Side markers", &crate::hud::GLYPH_MARKS, "none"),
                    num("frTicks", "Ticks", 1.0, 4.0, 2.0, 1.0),
                    enum_p("frMarkSides", "Marker sides", &crate::hud::GLYPH_SIDES, "all"),
                    enum_p("frMarkDir", "Markers point", &crate::hud::GLYPH_IN_OUT, "in"),
                    num("frMarkRings", "Marker rings", 1.0, 2.0, 1.0, 1.0),
                    num("frMarkSize", "Marker size", 0.08, 0.3, 0.15, 0.01),
                    boolean("frInner", "Inner frame", false),
                    enum_p("frInside", "Inside", &crate::hud::GLYPH_INSIDE, "seed"),
                    num("frInsideSize", "Inside size", 0.2, 0.7, 0.45, 0.01),
                    // Chevrons.
                    num("chCount", "Count", 2.0, 8.0, 4.0, 1.0),
                    num("chCols", "Columns", 1.0, 3.0, 1.0, 1.0),
                    enum_p("chDir", "Direction", &crate::hud::GLYPH_DIRS, "down"),
                    num("chDepth", "Depth", 0.1, 1.0, 0.45, 0.01),
                    num("chGap", "Gap", 0.0, 1.0, 0.3, 0.01),
                    num("chTaper", "Taper", 0.0, 0.2, 0.0, 0.01),
                    num("chFlat", "Flat", 0.0, 0.8, 0.0, 0.01),
                    enum_p("chEnclose", "Enclosure", &crate::hud::GLYPH_ENCLOSE, "none"),
                    boolean("chCap", "Solid cap", false),
                    // Slats.
                    num("slCount", "Count", 2.0, 8.0, 4.0, 1.0),
                    num("slSlant", "Slant", 0.0, 1.0, 0.35, 0.01),
                    num("slShift", "Shift", 0.0, 0.6, 0.25, 0.01),
                    num("slGap", "Gap", 0.05, 0.8, 0.25, 0.01),
                    enum_p("slTips", "Tips", &crate::hud::GLYPH_TIPS, "square"),
                    // Stripes.
                    num("stCount", "Count", 3.0, 30.0, 11.0, 1.0),
                    num("stWidth", "Stripe width", 0.2, 0.9, 0.55, 0.01),
                    num("stSlant", "Slant", -1.0, 1.0, 0.7, 0.01),
                    num("stGaps", "Gaps", 0.0, 0.5, 0.1, 0.01),
                    num("stHeight", "Height", 0.1, 1.0, 0.5, 0.01),
                    // Barcode.
                    num("bcDensity", "Density", 10.0, 80.0, 45.0, 1.0),
                    num("bcFill", "Fill", 0.2, 0.9, 0.55, 0.01),
                    num("bcWide", "Widest bar", 1.0, 6.0, 4.0, 1.0),
                    num("bcGuard", "Guard bars", 0.0, 0.5, 0.15, 0.01),
                    num("bcHeight", "Height", 0.1, 1.0, 0.5, 0.01),
                    // Dots.
                    num("dtCols", "Columns", 3.0, 30.0, 14.0, 1.0),
                    num("dtRows", "Rows", 1.0, 6.0, 3.0, 1.0),
                    num("dtFill", "Fill", 0.1, 1.0, 0.45, 0.01),
                    num("dtSize", "Dot size", 0.2, 1.0, 0.55, 0.01),
                    enum_p("dtShape", "Dot shape", &crate::hud::GLYPH_DOT_SHAPES, "round"),
                    enum_p("dtBrackets", "Brackets", &crate::hud::GLYPH_BRACKETS, "both"),
                    boolean("dtStagger", "Stagger", false),
                    num("dtCut", "Bracket cut", 0.0, 1.0, 0.5, 0.01),
                    // Arrows.
                    num("arGroup", "Group size", 1.0, 6.0, 4.0, 1.0),
                    num("arGroupGap", "Group gap", 0.5, 5.0, 2.5, 0.1),
                    num("arGap", "Arrow gap", 0.5, 2.0, 1.0, 0.01),
                    enum_p("arDir", "Direction", &crate::hud::GLYPH_ARROW_DIRS, "right"),
                    num("arAngle", "Head angle°", 20.0, 70.0, 45.0, 1.0),
                    num("arHeight", "Height", 0.1, 1.0, 0.5, 0.01),
                    // Orbit.
                    num("orRings", "Rings", 1.0, 5.0, 2.0, 1.0),
                    num("orWidth", "Ring width", 0.15, 0.6, 0.35, 0.01),
                    num("orWeight", "Ring weight", 0.2, 2.0, 1.0, 0.01),
                    num("orSpread", "Spread°", 0.0, 180.0, 0.0, 1.0),
                    enum_p("orCore", "Core", &crate::hud::GLYPH_CORES, "emblem"),
                    num("orCoreSize", "Core size", 0.2, 0.7, 0.5, 0.01),
                    // Every kind.
                    enum_p("fill", "Fill", &crate::hud::GLYPH_FILLS, "solid"),
                    num("wall", "Outline thickness", 0.1, 0.5, 0.28, 0.01),
                    num("weight", "Line weight", 0.02, 0.3, 0.13, 0.01),
                    num("round", "Corner roundness", 0.0, 1.0, 0.3, 0.01),
                    num("size", "Size", 0.05, 1.0, 0.8, 0.01),
                    num("rot", "Rotation°", 0.0, 360.0, 0.0, 1.0),
                    color("color", "Colour", "#ffffff"),
                    num("alpha", "Opacity", 0.0, 1.0, 1.0, 0.01),
                    color("bg", "Background", "#000000"),
                    num("bgAlpha", "Background opacity", 0.0, 1.0, 0.0, 0.01),
                ],
                draw: |x, w, h, p, _| crate::hud::draw_glyph(x, w, h, p),
            },
            GeneratorDef {
                kind: "panel",
                label: "Panel",
                params: vec![
                    num("seed", "Seed", 0.0, 9999.0, 1.0, 1.0),
                    enum_p("layout", "Layout", &crate::hud::PANEL_LAYOUTS, "any"),
                    num("prop", "Proportion", 0.0, 1.0, 0.5, 0.01),
                    num("shoulders", "Shoulders", 0.0, 4.0, 1.0, 1.0),
                    num("notches", "Notches", 0.0, 6.0, 1.0, 1.0),
                    num("cuts", "Cut corners", 0.0, 4.0, 1.0, 1.0),
                    num("depth", "Step depth", 0.0, 1.0, 0.4, 0.01),
                    num("shLen", "Shoulder length", 0.1, 0.8, 0.4, 0.01),
                    num("ntLen", "Notch length", 0.1, 0.5, 0.25, 0.01),
                    enum_p("ramp", "Ramp", &crate::hud::PANEL_RAMPS, "45°"),
                    num("round", "Corner roundness", 0.0, 1.0, 0.5, 0.01),
                    num("tabs", "Ink tabs", 0.0, 2.0, 0.0, 1.0),
                    num("tabSize", "Tab size", 0.2, 0.5, 0.35, 0.01),
                    enum_p("tabCorner", "Tab corner", &crate::hud::PANEL_CORNERS, "any"),
                    boolean("tabWindow", "Tab window", true),
                    enum_p("fill", "Fill", &crate::hud::PANEL_FILLS, "solid"),
                    num("line", "Outline width", 0.5, 4.0, 1.0, 0.1),
                    num("size", "Size", 0.05, 1.0, 0.9, 0.01),
                    num("rot", "Rotation°", 0.0, 360.0, 0.0, 1.0),
                    color("paper", "Plate", "#ffffff"),
                    color("ink", "Ink", "#000000"),
                    num("alpha", "Opacity", 0.0, 1.0, 1.0, 0.01),
                ],
                draw: |x, w, h, p, _| crate::hud::draw_panel(x, w, h, p),
            },
        ]
    })
}

pub fn generator(kind: &str) -> Option<&'static GeneratorDef> {
    generators().iter().find(|g| g.kind == kind)
}

/// The colour channels: `<colour key>.r`, `.g` and `.b` stand for one channel of a colour setting, 0–255, so a
/// colour can be automated (by curves, the music, LFOs and macros) one channel at a time. The colour itself stays
/// one hex value in the file; an automated channel is written into it where the generator is drawn.
pub const CHANNELS: [(&str, &str, usize); 3] = [("r", "red", 0), ("g", "green", 1), ("b", "blue", 2)];

/// A generator setting by key, the colour channels included (a 0–255 number).
pub fn param_def(kind: &str, key: &str) -> Option<ParamDef> {
    let def = generator(kind)?;
    if let Some(d) = def.params.iter().find(|d| d.key == key) {
        return Some(d.clone());
    }
    channel_defs().iter().find(|(k, d)| *k == kind && d.key == key).map(|(_, d)| d.clone())
}

/// Every generator's colour channels as settings (built once; their keys and labels live for the program).
fn channel_defs() -> &'static [(&'static str, ParamDef)] {
    static C: OnceLock<Vec<(&'static str, ParamDef)>> = OnceLock::new();
    C.get_or_init(|| {
        let mut out = vec![];
        for g in generators() {
            for d in g.params.iter().filter(|d| matches!(d.kind, Kind::Color { .. })) {
                for (c, name, _) in CHANNELS {
                    let key: &'static str = Box::leak(format!("{}.{c}", d.key).into_boxed_str());
                    let label: &'static str = Box::leak(format!("{} {name}", d.label).into_boxed_str());
                    out.push((g.kind, num(key, label, 0.0, 255.0, 0.0, 1.0)));
                }
            }
        }
        out
    })
}

/// A colour channel key's colour setting and channel index (`"color.g"` → `("color", 1)`).
pub fn channel_of(key: &str) -> Option<(&str, usize)> {
    let (base, c) = key.rsplit_once('.')?;
    CHANNELS.iter().find(|x| x.0 == c).map(|x| (base, x.2))
}

/// A setting's value from resolved settings, a colour channel read out of its colour.
pub fn param_value(resolved: &Obj, key: &str) -> Option<serde_json::Value> {
    if let Some(v) = resolved.get(key) {
        return Some(v.clone());
    }
    let (base, i) = channel_of(key)?;
    let hex = resolved.get(base)?.as_str()?;
    Some(serde_json::json!(hex_channel(hex, i)))
}

/// Set a setting in `params` (resolved), a colour channel written into its colour.
pub fn set_param(params: &mut Obj, key: &str, value: serde_json::Value) {
    match channel_of(key).filter(|(base, _)| !params.contains_key(key) && params.get(*base).is_some_and(|v| v.is_string())) {
        Some((base, i)) => {
            let hex = params.get(base).and_then(|v| v.as_str()).unwrap_or("#000000").to_string();
            let v = value.as_f64().unwrap_or(0.0).round().clamp(0.0, 255.0) as u8;
            let mut rgb = [0u8; 3];
            for (j, c) in rgb.iter_mut().enumerate() {
                *c = hex_channel(&hex, j);
            }
            rgb[i] = v;
            params.insert(base.to_string(), serde_json::json!(format!("#{:02x}{:02x}{:02x}", rgb[0], rgb[1], rgb[2])));
        }
        None => {
            params.insert(key.to_string(), value);
        }
    }
}

#[cfg(test)]
mod channel_tests {
    use super::*;

    #[test]
    fn channels_read_and_write_the_colour() {
        let d = param_def("solid", "color.g").unwrap();
        assert!(matches!(d.kind, Kind::Number { min: 0.0, max: 255.0, .. }) && d.animatable);
        assert_eq!(d.label, "Colour green");
        assert!(param_def("gradient", "to.b").is_some() && param_def("solid", "alpha.r").is_none());
        let mut p = Obj::new();
        p.insert("color".into(), serde_json::json!("#ff8000"));
        assert_eq!(param_value(&p, "color.g"), Some(serde_json::json!(128)));
        set_param(&mut p, "color.b", serde_json::json!(255.0));
        set_param(&mut p, "color.r", serde_json::json!(16.4));
        assert_eq!(p["color"], serde_json::json!("#1080ff"));
    }
}

/// One channel (0 red, 1 green, 2 blue) of a "#rrggbb" (or "#rgb") colour.
pub fn hex_channel(hex: &str, i: usize) -> u8 {
    let h = hex.trim_start_matches('#');
    let full: String = if h.len() == 3 { h.chars().flat_map(|c| [c, c]).collect() } else { h.to_string() };
    full.get(i * 2..i * 2 + 2).and_then(|s| u8::from_str_radix(s, 16).ok()).unwrap_or(0)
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

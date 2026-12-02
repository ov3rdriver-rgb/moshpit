//! More tests of the Glyph and Panel generators (hud.rs): what they promise, checked on the geometry they record
//! (`trace`) and on their pixels.

use super::trace::{self, Rec};
use super::{GLYPH_ARRANGE, GLYPH_KINDS, PANEL_LAYOUTS, inside, seg_dist};
use crate::frame::Frame;
use crate::generators::{draw_generator, generator};
use crate::params::Kind;
use serde_json::{Value, json};

fn draw_at(kind: &str, p: &Value, w: usize, h: usize) -> Frame {
    draw_generator(kind, p.as_object().unwrap(), w, h)
}

fn with(base: &Value, more: &Value) -> Value {
    let mut v = base.clone();
    for (k, x) in more.as_object().unwrap() {
        v[k] = x.clone();
    }
    v
}

fn alpha(f: &Frame, x: usize, y: usize) -> u8 {
    f.data[(y * f.width + x) * 4 + 3]
}

/// The nearest two paths come.
fn path_dist(a: &[(f64, f64)], b: &[(f64, f64)]) -> f64 {
    let mut d = f64::MAX;
    for p in a.windows(2) {
        for q in b.windows(2) {
            d = d.min(seg_dist(p[0], p[1], q[0], q[1]));
        }
    }
    d
}

/// With overlap off, no band comes nearer another band (its own copies included), a bracket, the ring, a dot or
/// the centre piece than their widths allow: nothing crosses, in any arrangement.
#[test]
fn bands_never_cross_without_overlap() {
    let busy = json!({ "parallel": 2, "vary": 0.6, "arcs": 2, "ring": true, "ringRadius": 0.45, "teeth": 6, "accDots": 3, "centre": "dots", "bands": 6, "weight": 0.06 });
    let mut checked = 0;
    for arrange in &GLYPH_ARRANGE[1..] {
        for seed in 0..40 {
            for more in [json!({}), busy.clone(), json!({ "bands": 8, "bandLen": 6, "weight": 0.2, "spacing": 0.0 })] {
                let p = with(&json!({ "kind": "emblem", "arrange": arrange, "overlap": false, "seed": seed, "fill": "solid" }), &more);
                trace::take();
                draw_at("glyph", &p, 64, 64);
                let recs = trace::take();
                let bands: Vec<(usize, usize, &Vec<(f64, f64)>, f64)> = recs.iter().filter_map(|r| if let Rec::Band { band, copy, pts, hw } = r { Some((*band, *copy, pts, *hw)) } else { None }).collect();
                let Some(Rec::Emblem { centre, asked, kept, .. }) = recs.iter().find(|r| matches!(r, Rec::Emblem { .. })) else { panic!("no emblem recorded") };
                // The one band drawn when nothing fits isn't placed with the rest.
                if *kept == 1 && *asked > 1 && bands.iter().all(|b| b.2.len() == 2) {
                    continue;
                }
                let what = format!("{arrange} seed {seed} {more}");
                for (i, a) in bands.iter().enumerate() {
                    for b in &bands[i + 1..] {
                        let d = path_dist(a.2, b.2);
                        assert!(d >= a.3 + b.3 - 1e-6, "{what}: band {}/{} and {}/{} are {d:.4} apart, {:.4} wide", a.0, a.1, b.0, b.1, a.3 + b.3);
                        checked += 1;
                    }
                    for r in &recs {
                        if let Rec::Fixed { a: p, b: q, hw } = r {
                            let d = path_dist(a.2, &[*p, *q]);
                            assert!(d >= a.3 + hw - 1e-6, "{what}: band {}/{} is {d:.4} from a fixed piece", a.0, a.1);
                        }
                    }
                    if *centre > 0.0 {
                        let d = path_dist(a.2, &[(0.0, 0.0), (0.0, 0.0)]);
                        assert!(d >= centre + a.3 - 1e-6, "{what}: band {}/{} is {d:.4} from the centre ({centre:.3})", a.0, a.1);
                    }
                }
            }
        }
    }
    assert!(checked > 10_000, "only {checked} pairs checked");
}

/// With room, the bands asked for are the bands placed, at about the length asked.
#[test]
fn bands_and_their_length_are_honoured() {
    for arrange in ["single", "mirror", "quad"] {
        for (bands, len) in [(2, 2), (4, 4), (6, 3)] {
            let (mut kept_all, mut steps_all, mut n) = (0, 0, 0);
            for seed in 0..40 {
                trace::take();
                draw_at("glyph", &json!({ "kind": "emblem", "arrange": arrange, "overlap": false, "seed": seed, "bands": bands, "bandLen": len, "weight": 0.04, "spacing": 0.1, "centre": "none" }), 64, 64);
                let recs = trace::take();
                let Some(Rec::Emblem { asked, kept, steps, .. }) = recs.iter().find(|r| matches!(r, Rec::Emblem { .. })) else { panic!() };
                assert_eq!(*asked, bands);
                assert!(*kept <= bands);
                kept_all += kept;
                steps_all += steps.iter().sum::<usize>();
                n += 1;
            }
            assert!(kept_all as f64 >= 0.97 * (bands * n) as f64, "{arrange} {bands}x{len}: {kept_all} of {} bands placed", bands * n);
            // Each band takes `len` steps or one fewer.
            let mean = steps_all as f64 / kept_all.max(1) as f64;
            assert!(mean >= len as f64 - 1.0, "{arrange} {bands}x{len}: bands average {mean:.2} steps");
        }
    }
}

/// Every numeric setting at its least and at its most, for a kind.
fn extremes(kind: &str, most: bool) -> Value {
    let mut p = json!({ "kind": kind });
    for d in &generator("glyph").unwrap().params {
        if let Kind::Number { min, max, .. } = d.kind {
            if d.key != "seed" {
                p[d.key] = json!(if most { max } else { min });
            }
        }
    }
    p
}

/// Extreme settings draw, in a bounded time (the app redraws a glyph as its sliders move).
#[test]
fn extremes_draw_in_time() {
    for kind in &GLYPH_KINDS[1..] {
        for most in [false, true] {
            let arranges: &[&str] = if *kind == "emblem" { &GLYPH_ARRANGE[1..] } else { &["any"] };
            for arrange in arranges {
                for overlap in [false, true] {
                    let p = with(&extremes(kind, most), &json!({ "arrange": arrange, "overlap": overlap, "alpha": 1, "seed": 5, "size": 1 }));
                    let t = std::time::Instant::now();
                    let f = draw_at("glyph", &p, 256, 256);
                    let ms = t.elapsed().as_millis();
                    assert!(ms < 3000, "{kind} {arrange} most={most} overlap={overlap}: {ms} ms");
                    assert_eq!(f.data.len(), 256 * 256 * 4);
                }
            }
        }
    }
    for layout in &PANEL_LAYOUTS {
        for most in [false, true] {
            let mut p = json!({ "layout": layout, "seed": 5 });
            for d in &generator("panel").unwrap().params {
                if let Kind::Number { min, max, .. } = d.kind {
                    if d.key != "seed" {
                        p[d.key] = json!(if most { max } else { min });
                    }
                }
            }
            draw_at("panel", &p, 256, 256);
        }
    }
}

/// Nothing is drawn past a glyph's box: at 80% size (so the box ends a tenth of the picture from its edge), the
/// outer 4% of the picture stays clear, whatever the kind and however far its settings push.
#[test]
fn glyphs_stay_in_their_box() {
    let n = 200;
    let pushes = [
        json!({}),
        json!({ "weight": 0.3 }),
        json!({ "ring": true, "ringWidth": 3, "ringRadius": 0.95, "teeth": 12, "arcs": 4, "arcRadius": 0.95, "arcRings": 3, "parallel": 3, "accDots": 7, "studs": 1, "overlap": true }),
        json!({ "aspect": 1, "arcs": 2, "arcRadius": 0.95, "ring": true }),
        json!({ "aspect": -1, "arcs": 2, "arcRadius": 0.95, "ring": true }),
        json!({ "frSlash": true, "frSlashLen": 1, "frMark": "chevrons", "frMarkRings": 2, "frMarkSize": 0.3, "frMarkDir": "out", "frCut": 1, "frArm": 0.9 }),
        json!({ "slTips": "cut", "slSlant": 1, "slShift": 0.6, "slCount": 2, "slGap": 0.05, "chEnclose": "octagon", "chCap": true, "chCount": 8, "chGap": 1, "chDepth": 1 }),
        json!({ "stSlant": -1, "stHeight": 1, "bcHeight": 1, "arHeight": 1, "arAngle": 20, "dtBrackets": "both", "orRings": 5, "orWeight": 2 }),
    ];
    for kind in &GLYPH_KINDS[1..] {
        for push in &pushes {
            for seed in 0..12 {
                let p = with(&json!({ "kind": kind, "seed": seed, "size": 0.8, "fill": "solid" }), push);
                let f = draw_at("glyph", &p, n, n);
                let edge = n * 4 / 100;
                for y in 0..n {
                    for x in 0..n {
                        if x < edge || y < edge || x >= n - edge || y >= n - edge {
                            assert!(alpha(&f, x, y) < 48, "{kind} seed {seed} {push}: ink at {x},{y}");
                        }
                    }
                }
            }
        }
    }
}

/// With the kind left to the seed, no kind's own setting changes the picture.
#[test]
fn the_seed_picks_every_setting_when_it_picks_the_kind() {
    let shared = ["seed", "kind", "fill", "wall", "weight", "round", "size", "rot", "color", "alpha", "bg", "bgAlpha"];
    let base = json!({ "seed": 11 });
    let plain = draw_at("glyph", &base, 96, 96);
    for d in &generator("glyph").unwrap().params {
        if shared.contains(&d.key) {
            continue;
        }
        let other = match &d.kind {
            Kind::Number { min, max, default, .. } => json!(if (default - max).abs() < 1e-9 { *min } else { *max }),
            Kind::Enum { options, default } => json!(options.iter().find(|o| *o != default).unwrap()),
            Kind::Bool { default } => json!(!default),
            _ => continue,
        };
        let f = draw_at("glyph", &with(&base, &json!({ d.key: other })), 96, 96);
        assert!(f.data == plain.data, "{} changed a glyph whose kind the seed picks", d.key);
    }
}

/// Half the size, each pixel the mean of four.
fn half(f: &Frame) -> Frame {
    let (w, h) = (f.width / 2, f.height / 2);
    let mut o = Frame::new(w, h);
    for y in 0..h {
        for x in 0..w {
            for c in 0..4 {
                let s: u32 = [(0, 0), (1, 0), (0, 1), (1, 1)].iter().map(|(dx, dy)| f.data[((2 * y + dy) * f.width + 2 * x + dx) * 4 + c] as u32).sum();
                o.data[(y * w + x) * 4 + c] = ((s + 2) / 4) as u8;
            }
        }
    }
    o
}

/// The share of pixels whose alpha differs by more than a third.
fn differing(a: &Frame, b: &Frame) -> f64 {
    assert_eq!((a.width, a.height), (b.width, b.height));
    let n = a.data.chunks_exact(4).zip(b.data.chunks_exact(4)).filter(|(p, q)| (p[3] as i32 - q[3] as i32).abs() > 85).count();
    n as f64 / (a.width * a.height) as f64
}

/// A preview is the full picture, smaller: the design doesn't depend on the size it is drawn at.
#[test]
fn a_preview_looks_like_the_full_size() {
    for kind in &GLYPH_KINDS[1..] {
        for seed in 0..6 {
            let p = json!({ "kind": kind, "seed": seed });
            let (small, big) = (draw_at("glyph", &p, 256, 256), draw_at("glyph", &p, 1024, 1024));
            let d = differing(&small, &half(&half(&big)));
            assert!(d < 0.012, "glyph {kind} seed {seed}: {:.2}% of the preview differs", d * 100.0);
        }
    }
    for layout in &PANEL_LAYOUTS[1..] {
        for seed in 0..6 {
            let p = json!({ "layout": layout, "seed": seed, "tabs": 1 });
            let (small, big) = (draw_at("panel", &p, 256, 256), draw_at("panel", &p, 1024, 1024));
            let d = differing(&small, &half(&half(&big)));
            assert!(d < 0.012, "panel {layout} seed {seed}: {:.2}% of the preview differs", d * 100.0);
        }
    }
}

fn inked(f: &Frame) -> usize {
    f.data.chunks_exact(4).filter(|p| p[3] > 127).count()
}

/// The fills: an outline is the solid design hollowed (inside it, and less of it); a plate is solid at its rim
/// with the design cut out of it; a plate outline adds the design's contour back.
#[test]
fn fills_are_what_they_say() {
    let n = 240;
    for kind in &GLYPH_KINDS[1..] {
        // Orbits' thin rings have no room for an outline.
        if *kind == "orbit" {
            continue;
        }
        for seed in 0..5 {
            let p = json!({ "kind": kind, "seed": seed, "weight": 0.18, "size": 0.9, "round": 0 });
            let solid = draw_at("glyph", &with(&p, &json!({ "fill": "solid" })), n, n);
            let outline = draw_at("glyph", &with(&p, &json!({ "fill": "outline" })), n, n);
            let plate = draw_at("glyph", &with(&p, &json!({ "fill": "plate" })), n, n);
            let both = draw_at("glyph", &with(&p, &json!({ "fill": "plate outline" })), n, n);
            let what = format!("{kind} seed {seed}");
            // Outline: within the solid, and hollow.
            let outside = outline.data.chunks_exact(4).zip(solid.data.chunks_exact(4)).filter(|(o, s)| o[3] > 127 && s[3] < 64).count();
            assert!(outside == 0, "{what}: {outside} outline pixels lie outside the solid design");
            assert!(inked(&outline) > 0 && inked(&outline) < inked(&solid), "{what}: outline {} of solid {}", inked(&outline), inked(&solid));
            // Plate: its rim is ink all the way round (bar the cut corners), and the design is a hole in it.
            let rim = if matches!(*kind, "stripes" | "barcode" | "dots" | "arrows") { None } else { Some(n * 5 / 100 + 3) };
            if let Some(m) = rim {
                for i in (n / 4)..(3 * n / 4) {
                    assert!(alpha(&plate, i, m) > 200 && alpha(&plate, i, n - 1 - m) > 200 && alpha(&plate, m, i) > 200 && alpha(&plate, n - 1 - m, i) > 200, "{what}: the plate's rim is broken at {i}");
                }
            }
            let area = inked(&plate);
            assert!(area > n * n / 50, "{what}: the plate is nearly empty ({area})");
            assert!(inked(&both) > area, "{what}: the plate outline adds nothing");
        }
    }
}

/// The share of pixels that differ between a picture and itself mapped by `to`.
fn asymmetry(f: &Frame, to: impl Fn(usize, usize) -> (usize, usize)) -> f64 {
    let mut n = 0;
    for y in 0..f.height {
        for x in 0..f.width {
            let (u, v) = to(x, y);
            if (alpha(f, x, y) as i32 - alpha(f, u, v) as i32).abs() > 85 {
                n += 1;
            }
        }
    }
    n as f64 / (f.width * f.height) as f64
}

/// The arrangements are the symmetries they are named for (a ring's teeth and a centre's dot cluster aside: those
/// lean and stack one way on purpose).
#[test]
fn arrangements_are_symmetric() {
    let n = 240;
    for seed in 0..25 {
        for overlap in [false, true] {
            let p = |arrange: &str, more: Value| with(&json!({ "kind": "emblem", "arrange": arrange, "seed": seed, "overlap": overlap, "fill": "solid", "studs": 0.5, "arcs": 2, "centre": "square" }), &more);
            let flip_x = |x: usize, y: usize| (n - 1 - x, y);
            let flip_y = |x: usize, y: usize| (x, n - 1 - y);
            let quarter = |x: usize, y: usize| (n - 1 - y, x);
            let mirror = draw_at("glyph", &p("mirror", json!({})), n, n);
            assert!(asymmetry(&mirror, flip_x) < 0.004, "mirror seed {seed}: not the same left and right");
            let quad = draw_at("glyph", &p("quad", json!({})), n, n);
            assert!(asymmetry(&quad, flip_x) < 0.004 && asymmetry(&quad, flip_y) < 0.004, "quad seed {seed}: not the same both ways");
            let radial = draw_at("glyph", &p("radial", json!({ "fold": 4, "arcs": 4 })), n, n);
            assert!(asymmetry(&radial, quarter) < 0.004 && asymmetry(&radial, flip_x) < 0.004, "radial seed {seed}: not the same turned or mirrored");
            let pinwheel = draw_at("glyph", &p("pinwheel", json!({ "fold": 4, "arcs": 4 })), n, n);
            assert!(asymmetry(&pinwheel, quarter) < 0.004, "pinwheel seed {seed}: not the same turned");
        }
    }
}

/// Whether two segments cross (touching ends apart).
fn crosses(a: (f64, f64), b: (f64, f64), c: (f64, f64), d: (f64, f64)) -> bool {
    let o = |p: (f64, f64), q: (f64, f64), r: (f64, f64)| (q.0 - p.0) * (r.1 - p.1) - (q.1 - p.1) * (r.0 - p.0);
    let (d1, d2, d3, d4) = (o(c, d, a), o(c, d, b), o(a, b, c), o(a, b, d));
    d1 * d2 < -1e-9 && d3 * d4 < -1e-9
}

fn panel(p: &Value) -> (Vec<(f64, f64)>, usize, usize, usize, Vec<(usize, (f64, f64), f64)>) {
    trace::take();
    draw_at("panel", p, 240, 240);
    match trace::take().into_iter().find(|r| matches!(r, Rec::Panel { .. })) {
        Some(Rec::Panel { pts, shoulders, cuts, notches, tabs }) => (pts, shoulders, cuts, notches, tabs),
        _ => panic!("no panel recorded"),
    }
}

/// A panel's outline never crosses itself, however many steps it is given and however deep.
#[test]
fn a_panel_outline_never_crosses_itself() {
    for layout in &PANEL_LAYOUTS[1..] {
        for seed in 0..60 {
            for (more, name) in [
                (json!({ "shoulders": 4, "notches": 6, "cuts": 4, "depth": 1, "shLen": 0.8, "ntLen": 0.5 }), "most"),
                (json!({ "shoulders": 4, "notches": 6, "cuts": 0, "depth": 1, "shLen": 0.8, "ntLen": 0.5, "ramp": "square", "prop": 0 }), "square"),
                (json!({ "shoulders": 2, "notches": 3, "cuts": 2, "depth": 0.5, "prop": 1 }), "some"),
            ] {
                let (pts, ..) = panel(&with(&json!({ "layout": layout, "seed": seed }), &more));
                let n = pts.len();
                assert!(n >= 4);
                for i in 0..n {
                    for j in i + 2..n {
                        if i == 0 && j == n - 1 {
                            continue;
                        }
                        assert!(!crosses(pts[i], pts[(i + 1) % n], pts[j], pts[(j + 1) % n]), "{layout} seed {seed} {name}: sides {i} and {j} cross");
                    }
                }
            }
        }
    }
}

/// A panel has the shoulders, cut corners and notches it is asked for (never more; with room, nearly always all).
#[test]
fn a_panel_has_the_steps_asked_for() {
    for layout in ["card", "square"] {
        let (mut all, mut n) = (0, 0);
        for seed in 0..80 {
            let (_, shoulders, cuts, notches, _) = panel(&json!({ "layout": layout, "seed": seed, "shoulders": 2, "cuts": 1, "notches": 2, "depth": 0.3, "shLen": 0.3, "ntLen": 0.15 }));
            assert!(shoulders <= 2 && cuts <= 1 && notches <= 2, "{layout} seed {seed}: more than asked ({shoulders}, {cuts}, {notches})");
            if (shoulders, cuts, notches) == (2, 1, 2) {
                all += 1;
            }
            n += 1;
        }
        assert!(all as f64 >= 0.9 * n as f64, "{layout}: only {all} of {n} panels got every step asked for");
    }
    // None asked, none given: a plain plate has four corners.
    let (pts, shoulders, cuts, notches, _) = panel(&json!({ "layout": "card", "seed": 3, "shoulders": 0, "cuts": 0, "notches": 0 }));
    assert_eq!((pts.len(), shoulders, cuts, notches), (4, 0, 0, 0));
}

/// Tabs sit whole inside the plate, in the corner chosen.
#[test]
fn tabs_fit_inside_the_plate_in_their_corner() {
    for layout in &PANEL_LAYOUTS[1..] {
        for (corner, name) in ["top left", "top right", "bottom right", "bottom left"].iter().enumerate() {
            let mut made = 0;
            for seed in 0..40 {
                let (pts, _, _, _, tabs) = panel(&json!({ "layout": layout, "seed": seed, "tabs": 1, "tabCorner": name, "shoulders": 3, "notches": 3, "cuts": 0, "round": 0 }));
                assert!(tabs.len() <= 1);
                for (at, (x0, y0), q) in &tabs {
                    assert_eq!(*at, corner, "{layout} seed {seed}: the tab is in corner {at}, {name} was asked for");
                    for (px, py) in [(0.02, 0.02), (0.98, 0.02), (0.98, 0.98), (0.02, 0.98), (0.5, 0.5)] {
                        assert!(inside(&pts, (x0 + q * px, y0 + q * py)), "{layout} seed {seed}: the tab pokes out of the plate");
                    }
                    made += 1;
                }
            }
            assert!(made >= 30, "{layout} {name}: only {made} of 40 panels got their tab");
        }
    }
}

//! Glyphs and panels: procedural cyber/techwear graphics in one ink colour, drawn from a seed. Glyphs are emblems
//! (thick bands on paths at multiples of 45°, with 45° tips and short jogs, mirrored or turned as a pinwheel),
//! chamfered bracket frames, chevron stacks, hazard stripes, barcodes, dot fields in brackets, arrow runs and
//! orbits; each solid, outlined (one contour round the union of its bands) or cut out of a plate. Panels are
//! chamfered plates (strips, cards, tall tags, badges) laid out in rows of wide titles, codes, fine print, barcodes,
//! hazard bars and small glyphs. Every shape is made here from the seed: nothing is traced or copied from any asset.

use crate::canvas::Ctx;
use crate::params::Params;
use crate::rng::{Rng, hash_str};
use std::f64::consts::PI;

/// The seeded random numbers a design is drawn from.
struct R(Rng);

impl R {
    fn new(key: &str) -> R {
        R(Rng::new(hash_str(key)))
    }
    fn f(&mut self) -> f64 {
        self.0.next()
    }
    fn range(&mut self, a: f64, b: f64) -> f64 {
        a + (b - a) * self.f()
    }
    fn int(&mut self, a: i64, b: i64) -> i64 {
        a + (self.f() * (b - a + 1) as f64).floor().min((b - a) as f64) as i64
    }
    fn chance(&mut self, p: f64) -> bool {
        self.f() < p
    }
    fn pick<'a, T>(&mut self, v: &'a [T]) -> &'a T {
        &v[(self.f() * v.len() as f64).floor().min(v.len() as f64 - 1.0) as usize]
    }
}

// ---------- shapes (unit space: the transform scales them) ----------

thread_local! {
    /// How far every shape is drawn inside its outline, as a share of its own width (so thin lines hollow too). An outlined glyph is drawn whole, then drawn
    /// again inset and cut away, leaving one contour round the union of its shapes. Set only by draw_glyph, for
    /// the length of one pass.
    static INSET: std::cell::Cell<f64> = const { std::cell::Cell::new(0.0) };
}

fn inset() -> f64 {
    INSET.with(|c| c.get())
}

thread_local! {
    /// How round corners are drawn (0 sharp, 1 round): where bands bend and at shapes' corners. Set by draw_glyph.
    static ROUND: std::cell::Cell<f64> = const { std::cell::Cell::new(0.0) };
}

fn round() -> f64 {
    ROUND.with(|c| c.get())
}

/// A path whose corners are rounded by `r` (at most half of either side), open or closed.
fn trace_round(x: &mut Ctx, pts: &[(f64, f64)], r: f64, closed: bool) {
    let n = pts.len();
    if r <= 1e-6 || n < 3 {
        trace(x, pts);
        if closed {
            x.close_path();
        }
        return;
    }
    if closed {
        return rounded_path(x, pts, r);
    }
    x.begin_path();
    x.move_to(pts[0].0, pts[0].1);
    for i in 1..n - 1 {
        let (p0, p1, p2) = (pts[i - 1], pts[i], pts[i + 1]);
        let toward = |a: (f64, f64), b: (f64, f64)| {
            let (dx, dy) = (b.0 - a.0, b.1 - a.1);
            let l = (dx * dx + dy * dy).sqrt().max(1e-9);
            let k = r.min(l / 2.0);
            (a.0 + dx / l * k, a.1 + dy / l * k)
        };
        let (a, b) = (toward(p1, p0), toward(p1, p2));
        x.line_to(a.0, a.1);
        let c1 = (a.0 + (p1.0 - a.0) * 2.0 / 3.0, a.1 + (p1.1 - a.1) * 2.0 / 3.0);
        let c2 = (b.0 + (p1.0 - b.0) * 2.0 / 3.0, b.1 + (p1.1 - b.1) * 2.0 / 3.0);
        x.bezier_to(c1.0, c1.1, c2.0, c2.1, b.0, b.1);
    }
    x.line_to(pts[n - 1].0, pts[n - 1].1);
}

/// A closed stroked outline `t` wide, inset as the rest.
fn closed_line(x: &mut Ctx, pts: &[(f64, f64)], t: f64) {
    let t = t * (1.0 - 2.0 * inset());
    if t <= 0.0 || pts.len() < 3 {
        return;
    }
    x.set_line_width(t);
    trace_round(x, pts, round() * t, true);
    x.stroke();
}

fn trace(x: &mut Ctx, pts: &[(f64, f64)]) {
    x.begin_path();
    for (i, (px, py)) in pts.iter().enumerate() {
        if i == 0 {
            x.move_to(*px, *py);
        } else {
            x.line_to(*px, *py);
        }
    }
}

/// A filled polygon (inset: pulled toward its middle).
fn poly(x: &mut Ctx, pts: &[(f64, f64)]) {
    let frac = inset();
    let pts: Vec<(f64, f64)> = if frac > 0.0 {
        let n = pts.len() as f64;
        let (cx, cy) = (pts.iter().map(|p| p.0).sum::<f64>() / n, pts.iter().map(|p| p.1).sum::<f64>() / n);
        let size = pts.iter().map(|p| ((p.0 - cx).powi(2) + (p.1 - cy).powi(2)).sqrt()).fold(f64::MAX, f64::min);
        let k = frac * size * 0.7;
        pts.iter()
            .map(|p| {
                let d = ((p.0 - cx).powi(2) + (p.1 - cy).powi(2)).sqrt().max(1e-9);
                let s = ((d - k * 1.41) / d).max(0.0);
                (cx + (p.0 - cx) * s, cy + (p.1 - cy) * s)
            })
            .collect()
    } else {
        pts.to_vec()
    };
    let n = pts.len();
    let side = (0..n).map(|i| ((pts[i].0 - pts[(i + 1) % n].0).powi(2) + (pts[i].1 - pts[(i + 1) % n].1).powi(2)).sqrt()).fold(f64::MAX, f64::min);
    trace_round(x, &pts, round() * 0.35 * side, true);
    x.fill();
}

/// A stroked path `t` wide (inset: thinner, and its ends drawn back).
fn line(x: &mut Ctx, pts: &[(f64, f64)], t: f64) {
    let k = inset() * t;
    let t = t - 2.0 * k;
    if t <= 0.0 || pts.len() < 2 {
        return;
    }
    let mut pts = pts.to_vec();
    if k == 0.0 {
        // A hair longer at each end, so pieces meeting end to end (mirror halves, tips) leave no seam.
        let ext = |a: (f64, f64), b: (f64, f64)| {
            let (dx, dy) = (a.0 - b.0, a.1 - b.1);
            let l = (dx * dx + dy * dy).sqrt().max(1e-9);
            (a.0 + dx / l * t * 0.03, a.1 + dy / l * t * 0.03)
        };
        let n = pts.len();
        pts[0] = ext(pts[0], pts[1]);
        pts[n - 1] = ext(pts[n - 1], pts[n - 2]);
    }
    if k > 0.0 {
        let back = |a: (f64, f64), b: (f64, f64)| {
            let (dx, dy) = (a.0 - b.0, a.1 - b.1);
            let l = (dx * dx + dy * dy).sqrt().max(1e-9);
            let m = (k / l).min(0.45);
            (a.0 - dx * m, a.1 - dy * m)
        };
        let n = pts.len();
        pts[0] = back(pts[0], pts[1]);
        pts[n - 1] = back(pts[n - 1], pts[n - 2]);
    }
    x.set_line_width(t);
    trace_round(x, &pts, round() * t.min(0.22), false);
    x.stroke();
}

/// A band: a path `t` wide whose ends are cut at 45° (`tips`: which side each end's cut leans to, 0 for square).
fn band(x: &mut Ctx, pts: &[(f64, f64)], t: f64, tips: (i8, i8)) {
    line(x, pts, t);
    let k = inset() * t;
    let t = t - 2.0 * k;
    if t <= 0.0 || pts.len() < 2 {
        return;
    }
    let n = pts.len();
    for (end, prev, side) in [(pts[n - 1], pts[n - 2], tips.1), (pts[0], pts[1], tips.0)] {
        if side == 0 {
            continue;
        }
        let (dx, dy) = (end.0 - prev.0, end.1 - prev.1);
        let l = (dx * dx + dy * dy).sqrt().max(1e-9);
        let (ux, uy) = (dx / l, dy / l);
        let (nx, ny) = (-uy * side as f64, ux * side as f64);
        // Drawn back by the inset like the line, so an outline closes round the tip.
        let e = (end.0 - ux * k, end.1 - uy * k);
        // A round tip.
        if side == 2 {
            x.begin_path();
            x.circle(e.0, e.1, t / 2.0);
            x.fill();
            continue;
        }
        let h = t / 2.0;
        // Starting a little inside the band so it overlaps the stroke (no seam).
        let b = (e.0 - ux * t * 0.05, e.1 - uy * t * 0.05);
        poly_raw(x, &[(b.0 + nx * h, b.1 + ny * h), (e.0 + nx * h + ux * t, e.1 + ny * h + uy * t), (e.0 - nx * h, e.1 - ny * h), (b.0 - nx * h, b.1 - ny * h)]);
    }
}

/// A filled polygon as given (no inset).
fn poly_raw(x: &mut Ctx, pts: &[(f64, f64)]) {
    trace(x, pts);
    x.close_path();
    x.fill();
}

/// A filled dot, and a ring (a stroked circle), inset as the rest.
fn dot(x: &mut Ctx, cx: f64, cy: f64, r: f64) {
    let r = r * (1.0 - 2.0 * inset());
    if r > 0.0 {
        x.begin_path();
        x.circle(cx, cy, r);
        x.fill();
    }
}

fn ring(x: &mut Ctx, cx: f64, cy: f64, rx: f64, ry: f64, t: f64) {
    let t = t * (1.0 - 2.0 * inset());
    if t > 0.0 {
        x.set_line_width(t);
        x.begin_path();
        x.ellipse(cx, cy, rx, ry);
        x.stroke();
    }
}

/// A filled rectangle, inset.
fn rect(x: &mut Ctx, x0: f64, y0: f64, w: f64, h: f64) {
    let k = inset() * w.min(h);
    if w > 2.0 * k && h > 2.0 * k {
        x.fill_rect(x0 + k, y0 + k, w - 2.0 * k, h - 2.0 * k);
    }
}

/// A rectangle with its corners cut at 45° (`c`: the cut, at most half the short side).
fn chamfer(x0: f64, y0: f64, w: f64, h: f64, c: f64) -> Vec<(f64, f64)> {
    let c = c.min(w / 2.0).min(h / 2.0).max(0.0);
    vec![(x0 + c, y0), (x0 + w - c, y0), (x0 + w, y0 + c), (x0 + w, y0 + h - c), (x0 + w - c, y0 + h), (x0 + c, y0 + h), (x0, y0 + h - c), (x0, y0 + c)]
}

/// A thick bar from a to b (a quad, square ends).
fn bar(x: &mut Ctx, a: (f64, f64), b: (f64, f64), t: f64) {
    line(x, &[a, b], t);
}

/// A chevron (a V) centred at (cx, cy), `w` wide and `h` deep, pointing down (h > 0) or up.
fn chevron(x: &mut Ctx, cx: f64, cy: f64, w: f64, h: f64, t: f64) {
    line(x, &[(cx - w / 2.0, cy - h / 2.0), (cx, cy + h / 2.0), (cx + w / 2.0, cy - h / 2.0)], t);
}

// ---------- glyphs ----------

pub const GLYPH_KINDS: [&str; 10] = ["any", "emblem", "frame", "chevrons", "slats", "stripes", "barcode", "dots", "arrows", "orbit"];
/// How an emblem's motif is repeated: turned and mirrored round the centre, turned only (a pinwheel), mirrored
/// left to right, mirrored both ways, in a row, a column or a grid of cells, or once.
pub const GLYPH_ARRANGE: [&str; 9] = ["any", "radial", "pinwheel", "mirror", "quad", "row", "column", "grid", "single"];
pub const GLYPH_FILLS: [&str; 5] = ["solid", "outline", "plate", "plate outline", "any"];
// Lists with "seed" leave the choice to the seed.
pub const GLYPH_TIPS: [&str; 5] = ["mixed", "cut", "square", "round", "seed"];
pub const GLYPH_CENTRES: [&str; 7] = ["seed", "none", "square", "diamond", "dot", "ring", "dots"];
pub const GLYPH_INSIDE: [&str; 6] = ["seed", "nothing", "emblem", "chevrons", "bars", "block"];
pub const GLYPH_ACC_SIDES: [&str; 3] = ["top", "bottom", "both"];
pub const GLYPH_MARKS: [&str; 4] = ["none", "ticks", "chevrons", "seed"];
pub const GLYPH_SIDES: [&str; 3] = ["all", "left right", "top bottom"];
pub const GLYPH_IN_OUT: [&str; 2] = ["in", "out"];
pub const GLYPH_ENCLOSE: [&str; 4] = ["none", "octagon", "brackets", "seed"];
pub const GLYPH_DIRS: [&str; 5] = ["seed", "up", "down", "left", "right"];
pub const GLYPH_DOT_SHAPES: [&str; 4] = ["round", "square", "diamond", "seed"];
pub const GLYPH_BRACKETS: [&str; 5] = ["both", "left", "right", "none", "seed"];
pub const GLYPH_ARROW_DIRS: [&str; 5] = ["seed", "right", "left", "outwards", "inwards"];
pub const GLYPH_CORES: [&str; 4] = ["seed", "emblem", "dot", "none"];

/// A kind's settings: the rack's, or the seed's (`free`: the kind itself was the seed's pick, or the design sits
/// inside another, as a frame's emblem).
struct Set<'a> {
    p: &'a Params,
    free: bool,
}

impl<'a> Set<'a> {
    fn loose(&self) -> Set<'a> {
        Set { p: self.p, free: true }
    }
    fn num(&self, r: &mut R, key: &str, lo: f64, hi: f64) -> f64 {
        if self.free { r.range(lo, hi) } else { self.p.num(key) }
    }
    fn int(&self, r: &mut R, key: &str, lo: i64, hi: i64) -> i64 {
        if self.free { r.int(lo, hi) } else { self.p.num(key).round() as i64 }
    }
    fn flag(&self, r: &mut R, key: &str, chance: f64) -> bool {
        if self.free { r.chance(chance) } else { self.p.bool(key) }
    }
    /// A list setting: the one chosen if it is one of `all` (bar "seed" and "any"), else the seed's pick of `random`.
    fn pick(&self, r: &mut R, key: &str, all: &[&'static str], random: &[&'static str]) -> &'static str {
        let v = if self.free { "seed" } else { self.p.str(key) };
        match all.iter().find(|o| **o == v && v != "seed" && v != "any") {
            Some(o) => o,
            None => *r.pick(random),
        }
    }
}

/// The glyph generator: one design from the seed, in the ink colour: solid, outlined (one contour round the union
/// of its bands), or cut out of a plate; with an optional background behind. Each kind has its own settings; with
/// the kind left to the seed, the seed picks those too.
pub fn draw_glyph(x: &mut Ctx, w: f64, h: f64, p: &Params) {
    let seed = p.num("seed");
    let mut r = R::new(&format!("glyph:{seed}"));
    let free = p.str("kind") == "any";
    let mut kind = p.str("kind").to_string();
    if free {
        kind = r.pick(&GLYPH_KINDS[1..]).to_string();
    }
    let mut fill = p.str("fill").to_string();
    if fill == "any" {
        // Orbits' rings are thin already: outlined, they'd be hairlines.
        let fills: &[&str] = if kind == "orbit" { &["solid", "solid", "plate"] } else { &["solid", "solid", "outline", "plate", "plate outline"] };
        fill = r.pick(fills).to_string();
    }
    let s = p.num("size").clamp(0.05, 1.0);
    let weight = p.num("weight");
    let set = Set { p, free };
    let wide = matches!(kind.as_str(), "stripes" | "barcode" | "dots" | "arrows");
    // Rows fill the width; their height is a share of it.
    let height = match kind.as_str() {
        _ if free => 0.5,
        "stripes" => p.num("stHeight"),
        "barcode" => p.num("bcHeight"),
        "arrows" => p.num("arHeight"),
        "dots" => 0.7,
        _ => 0.5,
    }
    .clamp(0.05, 1.0);
    let bw = w * s / 2.0;
    let bh = (h * s / 2.0).min(bw * 0.6 * height);
    let plate = fill.starts_with("plate");
    let ink = p.str("color").to_string();
    // One pass of the design (the same seed each time), inset by `k` of the line weight.
    let pass = |x: &mut Ctx, k: f64| {
        let mut r = R::new(&format!("glyph:{seed}:{kind}"));
        x.save();
        x.translate(w / 2.0, h / 2.0);
        x.rotate(p.num("rot") * PI / 180.0);
        INSET.with(|c| c.set(k));
        ROUND.with(|c| c.set(p.num("round").clamp(0.0, 1.0)));
        if wide {
            x.scale(bw, bh);
            glyph_row(x, &kind, &mut r, &set, weight, bw / bh);
        } else {
            // On a plate the design sits a little smaller, inside the plate's margin.
            let u = w.min(h) * s / 2.0 * if plate { 0.72 } else { 1.0 };
            x.scale(u, u);
            glyph_square(x, &kind, &mut r, &set, weight);
        }
        INSET.with(|c| c.set(0.0));
        ROUND.with(|c| c.set(0.0));
        x.restore();
    };
    x.set_alpha(p.num("alpha"));
    x.set_fill(&ink);
    x.set_stroke(&ink);
    let wall = p.num("wall").clamp(0.05, 0.45);
    match fill.as_str() {
        "outline" => {
            pass(x, 0.0);
            x.set_composite("destination-out");
            pass(x, wall);
            x.set_composite("source-over");
        }
        "plate" | "plate outline" => {
            // A chamfered plate (square for square designs, the row's shape for rows) with the design cut out.
            let u = w.min(h) * s / 2.0;
            let (pw, ph) = if wide { (2.0 * bw, 2.5 * bh) } else { (2.0 * u, 2.0 * u) };
            poly_raw(x, &chamfer((w - pw) / 2.0, (h - ph) / 2.0, pw, ph, pw.min(ph) * 0.09));
            x.set_composite("destination-out");
            pass(x, 0.0);
            x.set_composite("source-over");
            if fill == "plate outline" {
                pass(x, wall);
            }
        }
        _ => pass(x, 0.0),
    }
    if p.num("bgAlpha") > 0.0 {
        x.set_composite("destination-over");
        x.set_alpha(p.num("bgAlpha"));
        x.set_fill(p.str("bg"));
        x.fill_rect(0.0, 0.0, w, h);
        x.set_composite("source-over");
    }
}

/// A square glyph in the unit square (-1..1).
fn glyph_square(x: &mut Ctx, kind: &str, r: &mut R, s: &Set, weight: f64) {
    match kind {
        "frame" => frame(x, r, s, weight),
        "chevrons" => chevrons(x, r, s, weight),
        "slats" => slats(x, r, s),
        "orbit" => orbit(x, r, s, weight),
        _ => {
            let e = Emblem::of(s, r);
            emblem(x, r, &e, weight)
        }
    }
}

/// A row glyph in -1..1 across and down, `aspect` times wider than tall on screen.
fn glyph_row(x: &mut Ctx, kind: &str, r: &mut R, s: &Set, weight: f64, aspect: f64) {
    match kind {
        "stripes" => stripes(x, r, s, aspect),
        "barcode" => barcode(x, r, s),
        "dots" => dots(x, r, s, weight, aspect),
        _ => arrows(x, r, s, weight, aspect),
    }
}

type Pt = (f64, f64);
/// An affine map: x' = a·x + b·y + c, y' = d·x + e·y + f.
type Aff = [f64; 6];

fn apply(m: &Aff, p: Pt) -> Pt {
    (m[0] * p.0 + m[1] * p.1 + m[2], m[3] * p.0 + m[4] * p.1 + m[5])
}

/// m1 after m2.
fn compose(m1: &Aff, m2: &Aff) -> Aff {
    [
        m1[0] * m2[0] + m1[1] * m2[3],
        m1[0] * m2[1] + m1[1] * m2[4],
        m1[0] * m2[2] + m1[1] * m2[5] + m1[2],
        m1[3] * m2[0] + m1[4] * m2[3],
        m1[3] * m2[1] + m1[4] * m2[4],
        m1[3] * m2[2] + m1[4] * m2[5] + m1[5],
    ]
}

fn turn(a: f64) -> Aff {
    let (s, c) = a.sin_cos();
    [c, -s, 0.0, s, c, 0.0]
}

const ID: Aff = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0];
const FLIP_X: Aff = [-1.0, 0.0, 0.0, 0.0, 1.0, 0.0];
const FLIP_Y: Aff = [1.0, 0.0, 0.0, 0.0, -1.0, 0.0];

/// The nearest two segments come.
fn seg_dist(a: Pt, b: Pt, c: Pt, d: Pt) -> f64 {
    let pt = |p: Pt, a: Pt, b: Pt| {
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let l = dx * dx + dy * dy;
        let u = if l <= 1e-12 { 0.0 } else { (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / l).clamp(0.0, 1.0) };
        ((a.0 + dx * u - p.0).powi(2) + (a.1 + dy * u - p.1).powi(2)).sqrt()
    };
    let cross = |o: Pt, p: Pt, q: Pt| (p.0 - o.0) * (q.1 - o.1) - (p.1 - o.1) * (q.0 - o.0);
    let (d1, d2, d3, d4) = (cross(c, d, a), cross(c, d, b), cross(a, b, c), cross(a, b, d));
    // Crossing: each segment's ends strictly either side of the other (segments along one line never count: their
    // cross products are rounding noise, and their distance is their ends').
    let apart = |p: f64, q: f64| (p > 1e-12 && q < -1e-12) || (p < -1e-12 && q > 1e-12);
    if apart(d1, d2) && apart(d3, d4) {
        return 0.0;
    }
    pt(a, c, d).min(pt(b, c, d)).min(pt(c, a, b)).min(pt(d, a, b))
}

/// An emblem's settings.
struct Emblem {
    arrange: &'static str,
    /// Turns round the centre (radial, pinwheel), or cells along a row or a column.
    fold: usize,
    cols: usize,
    rows: usize,
    /// Bands in the motif, steps in a band, a straight run's length, how often a band jogs sideways.
    bands: usize,
    band_len: i64,
    seg: f64,
    jogs: f64,
    tips: &'static str,
    centre: &'static str,
    centre_size: f64,
    centre_dots: usize,
    /// The chance of blocks at the rim (radial arrangements).
    studs: f64,
    overlap: bool,
    spacing: f64,
    /// Bands drawn as so many side by side, the gap between them (in line weights), how much bands' weights
    /// differ, and how far runs favour diagonals (0 straight, 1 diagonal).
    parallel: usize,
    par_gap: f64,
    vary: f64,
    diag: f64,
    /// Brackets: pieces of an octagon round the centre (how many, how much of its share each covers, its radius,
    /// and how many rings of them).
    arcs: usize,
    arc_span: f64,
    arc_radius: f64,
    arc_rings: usize,
    /// A closed octagon ring, its width in line weights, and teeth outside it.
    ring: bool,
    ring_radius: f64,
    ring_width: f64,
    teeth: usize,
    /// Rows of dots above or below the design.
    acc_dots: usize,
    acc_rows: usize,
    acc_sides: &'static str,
    /// Wider (above 0) or taller (below) than square.
    aspect: f64,
}

impl Emblem {
    fn of(s: &Set, r: &mut R) -> Emblem {
        Emblem {
            arrange: s.pick(r, "arrange", &GLYPH_ARRANGE, &["radial", "radial", "pinwheel", "mirror", "quad", "row", "column", "grid", "single"]),
            fold: if s.free { *r.pick(&[3usize, 4, 4, 6, 8]) } else { s.p.num("fold").round().max(2.0) as usize },
            cols: s.int(r, "gridCols", 2, 3).clamp(1, 6) as usize,
            rows: s.int(r, "gridRows", 2, 3).clamp(1, 6) as usize,
            bands: s.int(r, "bands", 2, 4).clamp(0, 12) as usize,
            band_len: s.int(r, "bandLen", 2, 4).clamp(1, 8),
            seg: s.num(r, "segLen", 0.3, 0.5).clamp(0.05, 1.0),
            jogs: s.num(r, "jogs", 0.1, 0.35).clamp(0.0, 1.0),
            tips: s.pick(r, "tips", &GLYPH_TIPS, &["mixed", "mixed", "cut", "square", "round"]),
            centre: s.pick(r, "centre", &GLYPH_CENTRES, &["none", "square", "square", "diamond", "dot", "ring", "dots"]),
            centre_size: s.num(r, "centreSize", 0.1, 0.2).clamp(0.03, 0.45),
            centre_dots: s.int(r, "centreDots", 3, 5).clamp(1, 7) as usize,
            studs: s.num(r, "studs", 0.0, 0.4).clamp(0.0, 1.0),
            overlap: s.flag(r, "overlap", 0.3),
            spacing: s.num(r, "spacing", 0.2, 0.4).clamp(0.0, 1.0),
            parallel: if s.free { *r.pick(&[1usize, 1, 1, 2]) } else { s.p.num("parallel").round().clamp(1.0, 4.0) as usize },
            par_gap: s.num(r, "parGap", 0.3, 0.6).clamp(0.05, 3.0),
            vary: if s.free { *r.pick(&[0.0, 0.0, 0.3, 0.6]) } else { s.p.num("vary").clamp(0.0, 1.0) },
            diag: s.num(r, "diag", 0.3, 0.8).clamp(0.0, 1.0),
            arcs: if s.free { *r.pick(&[0usize, 0, 0, 2]) } else { s.p.num("arcs").round().clamp(0.0, 8.0) as usize },
            arc_span: s.num(r, "arcSpan", 0.5, 0.85).clamp(0.1, 0.95),
            arc_radius: s.num(r, "arcRadius", 0.6, 0.9).clamp(0.15, 0.97),
            arc_rings: s.int(r, "arcRings", 1, 1).clamp(1, 3) as usize,
            ring: s.flag(r, "ring", 0.12),
            ring_radius: s.num(r, "ringRadius", 0.45, 0.7).clamp(0.15, 0.97),
            ring_width: s.num(r, "ringWidth", 1.0, 1.6).clamp(0.3, 4.0),
            teeth: if s.free { *r.pick(&[0usize, 0, 6, 8]) } else { s.p.num("teeth").round().clamp(0.0, 16.0) as usize },
            acc_dots: if s.free { *r.pick(&[0usize, 0, 0, 3, 5]) } else { s.p.num("accDots").round().clamp(0.0, 9.0) as usize },
            acc_rows: s.int(r, "accRows", 1, 2).clamp(1, 3) as usize,
            acc_sides: s.pick(r, "accSides", &GLYPH_ACC_SIDES, &["top", "both", "bottom"]),
            aspect: if s.free { *r.pick(&[0.0, 0.0, 0.0, 0.4, -0.4]) } else { s.p.num("aspect").clamp(-1.0, 1.0) },
        }
    }
}

/// A path moved sideways by `d` (its corners mitred).
fn offset_path(pts: &[Pt], d: f64) -> Vec<Pt> {
    let n = pts.len();
    let nrm = |a: Pt, b: Pt| {
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let l = (dx * dx + dy * dy).sqrt().max(1e-9);
        (-dy / l, dx / l)
    };
    (0..n)
        .map(|i| {
            let n1 = if i > 0 { nrm(pts[i - 1], pts[i]) } else { nrm(pts[0], pts[1]) };
            let n2 = if i + 1 < n { nrm(pts[i], pts[i + 1]) } else { n1 };
            let k = (1.0 + n1.0 * n2.0 + n1.1 * n2.1).max(0.3);
            (pts[i].0 + (n1.0 + n2.0) / k * d, pts[i].1 + (n1.1 + n2.1) / k * d)
        })
        .collect()
}

/// A point of an octagon (its sides straight and diagonal, as the bands run) of radius `rad` at angle `a`.
fn oct_point(rad: f64, a: f64) -> Pt {
    let side = (a / (PI / 4.0)).round() * (PI / 4.0);
    let d = rad * (PI / 8.0).cos() / (a - side).cos();
    (d * a.cos(), d * a.sin())
}

/// A piece of that octagon from angle `a0` to `a1` (its corners between them included), stretched by `long` along
/// x and y (the middle sides lengthened, the diagonals kept at 45°).
fn oct_arc(rad: f64, a0: f64, a1: f64, long: Pt) -> Vec<Pt> {
    let mut at = vec![a0];
    let step = PI / 4.0;
    let mut k = ((a0 - PI / 8.0) / step).floor() + 1.0;
    while PI / 8.0 + k * step < a1 - 1e-9 {
        if PI / 8.0 + k * step > a0 + 1e-9 {
            at.push(PI / 8.0 + k * step);
        }
        k += 1.0;
    }
    at.push(a1);
    at.into_iter()
        .map(|a| {
            let p = oct_point(rad, a);
            let sign = |v: f64| if v > 1e-6 { 1.0 } else if v < -1e-6 { -1.0 } else { 0.0 };
            (p.0 + sign(p.0) * long.0, p.1 + sign(p.1) * long.1)
        })
        .collect()
}

/// An emblem built from bands: a motif of a few paths stepping at multiples of 45° (with short sideways jogs),
/// drawn as thick bands (one, or a few side by side) with cut, square or round tips, repeated by the arrangement:
/// turned and mirrored `fold` times round the centre (radial), turned only (pinwheel), mirrored left to right
/// (mirror) or both ways (quad), or a small mirrored motif repeated along a row, a column or a grid of cells, or
/// drawn once. Round the centre it can also have brackets (pieces of an octagon), a closed ring with teeth, a
/// centre piece (a block, a dot, a ring, a cluster of dots) and rows of dots above or below. Without overlap, a
/// band is placed where it stays `spacing` clear of everything else (its own copies included). Spacing also opens
/// the centre (radial, pinwheel), the gap down the axes (mirror, quad) and the gap between cells.
fn emblem(x: &mut Ctx, r: &mut R, e: &Emblem, weight: f64) {
    let t = weight.clamp(0.02, 0.4);
    let fold = e.fold.clamp(2, 12);
    let sp = e.spacing;
    let clear = 0.02 + sp * 0.25;
    let arrange = e.arrange;
    let cells = matches!(arrange, "row" | "column" | "grid");
    // The copies: maps from the motif's space to the glyph's.
    let mut copies: Vec<Aff> = vec![];
    // Motifs in a cell are drawn in -1..1 and scaled into it.
    let mut cell_scale = 1.0;
    match arrange {
        "pinwheel" => copies.extend((0..fold).map(|k| turn(k as f64 * 2.0 * PI / fold as f64))),
        "mirror" => copies.extend([ID, FLIP_X]),
        "quad" => copies.extend([ID, FLIP_X, FLIP_Y, compose(&FLIP_X, &FLIP_Y)]),
        "single" => copies.push(ID),
        "row" | "column" | "grid" => {
            let (n, m) = match arrange {
                "row" => (fold.clamp(2, 8), 1),
                "column" => (1, fold.clamp(2, 8)),
                _ => (e.cols, e.rows),
            };
            let h = 1.0 / n.max(m) as f64;
            let s = h * (1.0 - sp * 0.6);
            cell_scale = s;
            for i in 0..n {
                for j in 0..m {
                    let (cx, cy) = (((2 * i + 1) as f64 - n as f64) * h, ((2 * j + 1) as f64 - m as f64) * h);
                    let place: Aff = [s, 0.0, cx, 0.0, s, cy];
                    copies.push(place);
                    copies.push(compose(&place, &FLIP_X));
                }
            }
        }
        _ => {
            for k in 0..fold {
                let m = turn(k as f64 * 2.0 * PI / fold as f64);
                copies.push(m);
                copies.push(compose(&m, &FLIP_X));
            }
        }
    }
    let radial = matches!(arrange, "radial" | "pinwheel");
    // The design's half width and height: stretched wider or taller than square (cells stay square). What turns
    // round the centre keeps to the short side; brackets and the ring lengthen along the long one.
    let (ex, ey) = if cells {
        (1.0, 1.0)
    } else if e.aspect >= 0.0 {
        (1.0, 1.0 - 0.55 * e.aspect)
    } else {
        (1.0 + 0.55 * e.aspect, 1.0)
    };
    let short = ex.min(ey);
    let long = (ex - short, ey - short);
    // In cells the lines thin with the cell (at full weight only stubs fit a small cell).
    let thin = (cell_scale * 1.5).min(1.0);
    let (t, clear) = (t * thin, clear * thin);
    // Pinwheels keep their bands out of the middle: arms that meet at the centre, bent the same way round, could
    // make a swastika; hooks circling a ring can't. Mirrored arrangements can't make one (it has no mirror
    // symmetry). Spacing opens the centre further.
    let inner = (if arrange == "pinwheel" { 0.42 } else { 0.08 } + if radial { sp * 0.3 } else { 0.0 }) * short;
    let wedge = 2.0 * PI / fold as f64;
    let local_t = t / cell_scale;
    // What the bands keep clear of, with each thing's half width.
    let mut placed: Vec<(Pt, Pt, f64)> = vec![];
    // The centre piece, decided first so bands can keep clear of it.
    let centre = if radial || matches!(arrange, "quad" | "mirror" | "single") { e.centre } else { "none" };
    let cs = e.centre_size;
    // A cluster of dots: two staggered rows (the lower the longer), or one row of one or two.
    let cluster: Vec<Pt> = if centre == "dots" {
        let n = e.centre_dots;
        let (top, bottom) = if n <= 2 { (0, n) } else { (n / 2, n - n / 2) };
        let pitch = cs * 1.35;
        let row = |k: usize, y: f64| (0..k).map(move |i| ((i as f64 - (k as f64 - 1.0) / 2.0) * pitch, y));
        if top == 0 { row(bottom, 0.0).collect() } else { row(top, -pitch * 0.42).chain(row(bottom, pitch * 0.42)).collect() }
    } else {
        vec![]
    };
    let centre_r = match centre {
        "square" => cs * 1.42,
        "diamond" => cs * 1.2,
        "dot" => cs,
        "ring" => cs + t * 0.4,
        "dots" => cluster.iter().map(|p| (p.0 * p.0 + p.1 * p.1).sqrt()).fold(0.0, f64::max) + cs * 0.5,
        _ => 0.0,
    };
    // Rows of dots above or below (not in cells): the bands of mirrored designs start clear of them.
    let acc_r = 0.07;
    let mut accents: Vec<Pt> = vec![];
    let (mut top_room, mut bottom_room) = (0.0, 0.0);
    if !cells && e.acc_dots > 0 {
        let pitch = acc_r * 2.9;
        for (side, on) in [(-1.0, e.acc_sides != "bottom"), (1.0, e.acc_sides != "top")] {
            if !on {
                continue;
            }
            for j in 0..e.acc_rows {
                // The outer row the longest.
                let k = e.acc_dots.saturating_sub(j);
                for i in 0..k {
                    accents.push(((i as f64 - (k as f64 - 1.0) / 2.0) * pitch, side * (ey - acc_r - j as f64 * pitch * 0.85)));
                }
            }
            let room = e.acc_rows as f64 * pitch * 0.85 + acc_r;
            if side < 0.0 { top_room = room } else { bottom_room = room }
        }
        placed.extend(accents.iter().map(|p| (*p, *p, acc_r)));
    }
    // The ring: a closed octagon, with teeth outside it.
    let ring_w = t * e.ring_width;
    let mut ring_pts: Vec<Pt> = vec![];
    let mut teeth: Vec<(Pt, Pt)> = vec![];
    if !cells && e.ring {
        // Teeth reach out by most of the ring's width; ring and teeth stay inside the design.
        let reach = if e.teeth > 0 { ring_w * 1.25 } else { ring_w * 0.5 };
        let rad = (e.ring_radius * short).min(0.97 * short - reach).max(ring_w);
        ring_pts = oct_arc(rad, PI / 8.0, PI / 8.0 + 2.0 * PI - 1e-6, long);
        ring_pts.pop();
        let n = ring_pts.len();
        placed.extend((0..n).map(|i| (ring_pts[i], ring_pts[(i + 1) % n], ring_w / 2.0)));
        for k in 0..e.teeth {
            // Each leans on round the ring (a gear's teeth), along the bands' directions.
            let a = k as f64 * 2.0 * PI / e.teeth as f64;
            let base = oct_arc(rad + ring_w * 0.3, a, a, long)[0];
            let lean = ((a + PI / 4.0) / (PI / 4.0)).round() * (PI / 4.0);
            let tip = (base.0 + lean.cos() * ring_w * 0.55, base.1 + lean.sin() * ring_w * 0.55);
            teeth.push((base, tip));
            placed.push((base, tip, ring_w * 0.45));
        }
    }
    // Brackets: pieces of an octagon, each ring of them smaller and turned half a step.
    let tip = |r: &mut R| -> i8 {
        match e.tips {
            "cut" => *r.pick(&[1i8, -1]),
            "square" => 0,
            "round" => 2,
            _ => if r.chance(0.7) { *r.pick(&[1i8, -1]) } else { 0 },
        }
    };
    let mut arcs: Vec<(Vec<Pt>, (i8, i8))> = vec![];
    if !cells && e.arcs > 0 {
        for ring in 0..e.arc_rings {
            let rad = e.arc_radius * short * (1.0 - 0.32 * ring as f64);
            if rad < t * 1.5 {
                break;
            }
            let half = e.arc_span * PI / e.arcs as f64;
            // Each bracket is the same either side of its middle (its cut tips lean opposite ways); a pinwheel's lean
            // the same way round.
            let end = tip(r);
            let tips = if arrange == "pinwheel" || end.abs() != 1 { (end, end) } else { (end, -end) };
            for k in 0..e.arcs {
                let mid = k as f64 * 2.0 * PI / e.arcs as f64 + if ring % 2 == 1 { PI / e.arcs as f64 } else { 0.0 };
                let pts = oct_arc(rad, mid - half, mid + half, long);
                placed.extend(pts.windows(2).map(|w| (w[0], w[1], t / 2.0)));
                arcs.push((pts, tips));
            }
        }
    }
    let count = e.bands;
    let mut kept: Vec<(Vec<Pt>, (i8, i8), f64)> = vec![];
    let par = e.parallel.max(1);
    // A path's copies in the glyph's space, each end lengthened by the band's width (room for its tips).
    let copies_of = |pts: &[Pt], width: f64| -> Vec<Vec<(Pt, Pt)>> {
        copies
            .iter()
            .map(|m| {
                let q: Vec<Pt> = pts.iter().map(|p| apply(m, *p)).collect();
                let n = q.len();
                let mut s: Vec<(Pt, Pt)> = q.windows(2).map(|w| (w[0], w[1])).collect();
                let grow = |a: Pt, b: Pt| {
                    let (dx, dy) = (a.0 - b.0, a.1 - b.1);
                    let l = (dx * dx + dy * dy).sqrt().max(1e-9);
                    (a.0 + dx / l * width.min(t * 1.5), a.1 + dy / l * width.min(t * 1.5))
                };
                s[0].0 = grow(q[0], q[1]);
                let last = s.len() - 1;
                s[last].1 = grow(q[n - 1], q[n - 2]);
                s
            })
            .collect()
    };
    // Whether a path (two points or more, `hw` its half width) still keeps clear after its newest step: of what
    // was there before the bands (brackets, the ring, dots), of the bands placed, of its own other copies, of
    // itself (bar the step before) and of the centre piece. `relax` scales the room asked for. Only the newest
    // step is checked (the earlier ones were, as they were added), and where the copies are turns and mirrors of
    // each other, only the first copy's against the bands (the others' are the same checks, turned).
    let fixed_n = placed.len();
    let fits = |pts: &[Pt], placed: &[(Pt, Pt, f64)], relax: f64, hw: f64| -> bool {
        let clear = clear * relax;
        let segs = copies_of(pts, 2.0 * hw);
        let last = segs[0].len() - 1;
        let news: Vec<(Pt, Pt)> = segs.iter().map(|s| s[last]).collect();
        let (fixed, bands) = placed.split_at(fixed_n);
        let lead = if cells { news.len() } else { 1 };
        let hits_fixed = news.iter().any(|(a, b)| fixed.iter().any(|(c, d, w)| seg_dist(*a, *b, *c, *d) < hw + w + clear));
        let hits_kept = news[..lead].iter().any(|(a, b)| bands.iter().any(|(c, d, w)| seg_dist(*a, *b, *c, *d) < hw + w + clear));
        let hits_self = (0..lead).any(|i| (0..segs.len()).filter(|j| *j != i).any(|j| segs[j].iter().any(|(c, d)| seg_dist(news[i].0, news[i].1, *c, *d) < 2.0 * hw + clear)));
        let within = (0..last.saturating_sub(1)).any(|j| seg_dist(news[0].0, news[0].1, segs[0][j].0, segs[0][j].1) < 2.0 * hw + clear * 0.5);
        let hits_centre = centre_r > 0.0 && news.iter().any(|(a, b)| seg_dist(*a, *b, (0.0, 0.0), (0.0, 0.0)) < centre_r + hw + clear);
        !(hits_fixed || hits_kept || hits_self || within || hits_centre)
    };
    // Each band is placed, not dropped: a band that won't fit where it starts is moved (many starts are tried, the
    // roomiest of a few each time), every turn is tried at each step and a run shortened before the band ends
    // early, the longest try is kept, and the last tries squeeze in with less room.
    let turns: [i64; 4] = [1, -1, 2, -2];
    for _ in 0..count {
        // This band's weight, and its half width (all of its parallel lines).
        let bt = t * (1.0 + e.vary * r.range(-0.5, 1.5)).max(0.45);
        let hw = (par as f64 * bt + (par as f64 - 1.0) * e.par_gap * bt) / 2.0;
        // How far a band reaches past its path (its half width, and a tip), in the motif's units: paths stop that
        // short of the design's edge.
        let reach = (hw + 0.5 * bt) / cell_scale;
        let lim = (0.98 * short - reach).max(0.3 * short);
        let (lx, ly) = ((0.95 * ex - reach).max(0.3 * ex), (0.95 * ey - reach).max(0.3 * ey));
        let mut best: Vec<Pt> = vec![];
        let tries = if e.overlap { 6 } else { 110 };
        for attempt in 0..tries {
            let relax = if attempt < 30 { 1.0 } else if attempt < 60 { 0.5 } else if attempt < 90 { 0.15 } else { 0.0 };
            // A start: in the wedge (radial, pinwheel; angle 0 is straight up), or in the motif's own half or quarter.
            let start = |r: &mut R| -> Pt {
                let p = match arrange {
                    "radial" | "pinwheel" => {
                        let lo = if arrange == "pinwheel" { (0.5 * short).max(inner + 0.05) } else { (0.3 * short).max(inner + 0.05) };
                        let hi = lim.min(0.85 * short);
                        let rad = r.range(lo.min(hi - 0.01), hi);
                        let a = r.range(0.05, if arrange == "pinwheel" { 0.95 } else { 0.5 }) * wedge;
                        (rad * a.sin(), -rad * a.cos())
                    }
                    "quad" => ((r.range(sp * 0.4 + 0.05, 0.85) * ex).min(lx), (r.range(sp * 0.4 + 0.05, 0.85) * ey).min(ly)),
                    "single" => ((r.range(-0.8, 0.8) * ex).clamp(-lx, lx), (r.range(-0.8, 0.8) * ey).clamp(-ly, ly)),
                    _ => ((r.range(sp * 0.4 + 0.05, 0.85) * ex).min(lx), (r.range(-0.85, 0.85) * ey).clamp(-ly, ly)),
                };
                let grid = local_t * 0.5;
                ((p.0 / grid).round() * grid, (p.1 / grid).round() * grid)
            };
            let mut p = start(r);
            if !e.overlap && !placed.is_empty() {
                let room = |q: Pt| {
                    let g = apply(&copies[0], q);
                    placed.iter().map(|(c, d, w)| seg_dist(g, g, *c, *d) - w).fold(f64::MAX, f64::min)
                };
                let mut far = room(p);
                for _ in 0..5 {
                    let q = start(r);
                    let d = room(q);
                    if d > far {
                        (far, p) = (d, q);
                    }
                }
            }
            let first = r.int(0, 7);
            let mut dir = first;
            let mut pts = vec![p];
            let steps = r.int((e.band_len - 1).max(1), e.band_len.max(1));
            for i in 0..steps {
                let jog = i > 0 && r.chance(e.jogs);
                // The headings to try: any to begin with, then turns of 45° and 90°; diagonals or straights first,
                // as the bias has it.
                let ways: Vec<i64> = if i == 0 { (0..8).map(|k| (first + k * 3) % 8).collect() } else { turns.iter().map(|k| (dir + k).rem_euclid(8)).collect() };
                let mut heads: Vec<(f64, i64)> = ways
                    .into_iter()
                .map(|h| (r.f() * if h % 2 == 1 { e.diag } else { 1.0 - e.diag }, h))
                .collect();
                heads.sort_by(|a, b| b.0.total_cmp(&a.0));
                let lens: Vec<f64> = if jog {
                    vec![local_t * 1.3]
                } else {
                    let l = r.range(e.seg * 0.6, e.seg * 1.3);
                    [l, l * 0.65, l * 0.4].into_iter().filter(|x| *x >= local_t * 0.9 || *x == l).collect()
                };
                let mut grew = false;
                'find: for len in &lens {
                    for (_, d) in &heads {
                        let ang = *d as f64 * PI / 4.0;
                        let next = (p.0 + ang.cos() * len, p.1 + ang.sin() * len);
                        let inside = if radial {
                            let (sx, sy) = (next.0 - p.0, next.1 - p.1);
                            let u = (-(p.0 * sx + p.1 * sy) / (sx * sx + sy * sy).max(1e-12)).clamp(0.0, 1.0);
                            let near = ((p.0 + sx * u).powi(2) + (p.1 + sy * u).powi(2)).sqrt();
                            (next.0 * next.0 + next.1 * next.1).sqrt() <= lim && near >= inner
                        } else {
                            next.0.abs() <= lx && next.1 >= -ly + top_room && next.1 <= ly - bottom_room
                        };
                        if !inside {
                            continue;
                        }
                        pts.push(next);
                        if e.overlap || fits(&pts, &placed, relax, hw) {
                            p = next;
                            dir = if jog { (d + if r.chance(0.5) { 1 } else { -1 }).rem_euclid(8) } else { *d };
                            grew = true;
                            break 'find;
                        }
                        pts.pop();
                    }
                }
                if !grew {
                    break;
                }
            }
            let full = pts.len() as i64 > steps;
            if pts.len() > best.len() {
                best = pts;
            }
            if full {
                break;
            }
        }
        if best.len() < 2 {
            continue;
        }
        let pts = best;
        let tips = (tip(r), tip(r));
        if !e.overlap {
            placed.extend(copies_of(&pts, 2.0 * hw).into_iter().flatten().map(|(a, b)| (a, b, hw)));
        }
        kept.push((pts, tips, bt));
    }
    // Nothing at all: one plain band, so a seed never draws an empty glyph.
    if kept.is_empty() && count > 0 && arcs.is_empty() && ring_pts.is_empty() {
        let a = 0.25 * wedge;
        // (Square ended, and short of the edge by its own width.)
        let far = (0.95 * short - local_t).max(0.5 * short);
        let path = if radial { vec![(0.45 * short * a.sin(), -0.45 * short * a.cos()), (far * a.sin(), -far * a.cos())] } else { vec![(0.5 * ex, -0.5 * ey), (0.5 * ex, 0.5 * ey)] };
        kept.push((path, (0, 0), t));
    }
    // Studs at the rim (radial arrangements): without overlap, only where they stand clear of the rest.
    let stud = (radial && r.chance(e.studs)).then(|| (r.range(0.6, 0.85) * short, r.range(0.08, 0.14)));
    let stud = stud.filter(|(sr, ss)| e.overlap || !placed.iter().any(|(c, d, w)| seg_dist((0.0, -sr), (0.0, -sr), *c, *d) < ss * 1.42 + w + clear));
    #[cfg(test)]
    trace::LOG.with(|l| {
        let mut l = l.borrow_mut();
        for (band, (pts, _, bt)) in kept.iter().enumerate() {
            let hw = (par as f64 * bt + (par as f64 - 1.0) * e.par_gap * bt) / 2.0;
            for (copy, m) in copies.iter().enumerate() {
                l.push(trace::Rec::Band { band, copy, pts: pts.iter().map(|p| apply(m, *p)).collect(), hw });
            }
        }
        l.extend(placed[..fixed_n].iter().map(|(a, b, hw)| trace::Rec::Fixed { a: *a, b: *b, hw: *hw }));
        l.push(trace::Rec::Emblem { centre: centre_r, asked: count, kept: kept.len(), steps: kept.iter().map(|k| k.0.len() - 1).collect() });
    });
    for m in &copies {
        // A mirrored copy runs the other way round: its cut tips lean the other way.
        let flip = |v: i8| if v.abs() == 1 && m[0] * m[4] - m[1] * m[3] < 0.0 { -v } else { v };
        for (pts, tips, bt) in &kept {
            let q: Vec<Pt> = pts.iter().map(|p| apply(m, *p)).collect();
            for j in 0..par {
                let off = (j as f64 - (par as f64 - 1.0) / 2.0) * bt * (1.0 + e.par_gap);
                let line = if par > 1 { offset_path(&q, off) } else { q.clone() };
                band(x, &line, *bt, (flip(tips.0), flip(tips.1)));
            }
        }
    }
    for (pts, tips) in &arcs {
        band(x, pts, t, *tips);
    }
    if !ring_pts.is_empty() {
        closed_line(x, &ring_pts, ring_w);
        for (a, b) in &teeth {
            band(x, &[*a, *b], ring_w * 0.7, (0, 1));
        }
    }
    if let Some((sr, ss)) = stud {
        for k in 0..fold {
            x.save();
            x.rotate(k as f64 * wedge);
            poly(x, &chamfer(-ss, -sr - ss, 2.0 * ss, 2.0 * ss, ss * 0.5));
            x.restore();
        }
    }
    for p in &accents {
        dot(x, p.0, p.1, acc_r);
    }
    match centre {
        "square" => poly(x, &chamfer(-cs, -cs, 2.0 * cs, 2.0 * cs, cs * 0.5)),
        "diamond" => {
            let s = cs * 1.2;
            poly(x, &[(0.0, -s), (s, 0.0), (0.0, s), (-s, 0.0)]);
        }
        "dot" => dot(x, 0.0, 0.0, cs),
        "ring" => ring(x, 0.0, 0.0, cs, cs, t * 0.8),
        "dots" => {
            for p in &cluster {
                dot(x, p.0, p.1, cs * 0.5);
            }
        }
        _ => {}
    }
}

/// An emblem for the inside of another design: the seed's, turned round its centre, square, without dots outside.
fn inner_emblem(x: &mut Ctx, r: &mut R, s: &Set, weight: f64) {
    let mut e = Emblem::of(&s.loose(), r);
    if !matches!(e.arrange, "radial" | "pinwheel") {
        e.arrange = "radial";
    }
    (e.aspect, e.acc_dots) = (0.0, 0);
    emblem(x, r, &e, weight);
}

/// A chamfered bracket frame: its four corners (each with a slash outside it, or not), markers on its sides (ticks
/// across them, or chevrons pointing in or out, inside and outside), an inner frame, and a small design inside.
fn frame(x: &mut Ctx, r: &mut R, s: &Set, weight: f64) {
    let t = weight.clamp(0.01, 0.3);
    let shape = s.num(r, "frShape", 0.55, 1.0).clamp(0.2, 1.0);
    let (fw, fh) = (0.95, 0.95 * shape);
    // The cut: from a nick to most of the corner (a long diagonal with short arms).
    let c = (0.03 + s.num(r, "frCut", 0.2, 0.8).clamp(0.0, 1.0) * 0.7).min(fh * 0.8);
    let arm = s.num(r, "frArm", 0.35, 0.75).clamp(0.05, 1.0).max(c + 0.02);
    let (ax, ay) = (arm.min(fw), arm.min(fh));
    let slash = s.flag(r, "frSlash", 0.35);
    let slash_len = s.num(r, "frSlashLen", 0.5, 1.0).clamp(0.1, 1.5);
    let mark = s.pick(r, "frMark", &GLYPH_MARKS, &["none", "none", "ticks", "chevrons", "chevrons"]);
    let ticks = s.int(r, "frTicks", 1, 3).clamp(1, 8);
    let sides = s.pick(r, "frMarkSides", &GLYPH_SIDES, &["all", "all", "left right"]);
    let out = s.pick(r, "frMarkDir", &GLYPH_IN_OUT, &["in", "in", "out"]) == "out";
    let rings = s.int(r, "frMarkRings", 1, 2).clamp(1, 2);
    let size = s.num(r, "frMarkSize", 0.12, 0.2).clamp(0.04, 0.4);
    // Room outside the corners for slashes and outer markers.
    let fit = if slash || (mark == "chevrons" && rings > 1) { 0.8 } else { 1.0 };
    x.save();
    x.scale(fit, fit);
    for (sx, sy) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
        x.save();
        x.scale(sx, sy);
        line(x, &[(-fw, -fh + ay), (-fw, -fh + c), (-fw + c, -fh), (-fw + ax, -fh)], t);
        if slash {
            // A bar beside the cut, outside it.
            let q = std::f64::consts::FRAC_1_SQRT_2;
            let mid = (-fw + c / 2.0 - q * t * 1.7, -fh + c / 2.0 - q * t * 1.7);
            let half = slash_len * c * 0.55;
            line(x, &[(mid.0 - q * half, mid.1 + q * half), (mid.0 + q * half, mid.1 - q * half)], t);
        }
        x.restore();
    }
    // The sides: where each one's middle is, and the way in from it.
    let all: [(Pt, Pt, bool); 4] = [((0.0, -fh), (0.0, 1.0), false), ((0.0, fh), (0.0, -1.0), false), ((-fw, 0.0), (1.0, 0.0), true), ((fw, 0.0), (-1.0, 0.0), true)];
    for (at, inward, upright) in all {
        if (sides == "left right" && !upright) || (sides == "top bottom" && upright) {
            continue;
        }
        let along = (-inward.1, inward.0);
        match mark {
            "ticks" => {
                let pitch = 0.18_f64.min(1.2 * if upright { fh } else { fw } / ticks as f64);
                for i in 0..ticks {
                    let o = (i as f64 - (ticks - 1) as f64 / 2.0) * pitch;
                    let m = (at.0 + along.0 * o, at.1 + along.1 * o);
                    bar(x, (m.0 - inward.0 * t * 1.5, m.1 - inward.1 * t * 1.5), (m.0 + inward.0 * t * 1.5, m.1 + inward.1 * t * 1.5), t * 0.6);
                }
            }
            "chevrons" => {
                for ring in 0..rings {
                    // Inside the frame, then outside it.
                    let d = if ring == 0 { 0.26 } else { -0.16 };
                    let k = if ring == 0 { 1.0 } else { 0.75 };
                    let m = (at.0 + inward.0 * d, at.1 + inward.1 * d);
                    let point = if out { (-inward.0, -inward.1) } else { inward };
                    x.save();
                    x.translate(m.0, m.1);
                    x.rotate(point.1.atan2(point.0) - PI / 2.0);
                    chevron_flat(x, 0.0, 0.0, size * 2.0 * k, size * 0.9 * k, t * 0.9, 0.3);
                    x.restore();
                }
            }
            _ => {}
        }
    }
    if s.flag(r, "frInner", 0.35) {
        let k = 0.65;
        closed_line(x, &chamfer(-fw * k, -fh * k, 2.0 * fw * k, 2.0 * fh * k, c * k), t * 0.6);
    }
    let inside = s.pick(r, "frInside", &GLYPH_INSIDE, &["nothing", "emblem", "emblem", "chevrons", "bars", "block"]);
    let k = (s.num(r, "frInsideSize", 0.35, 0.55).clamp(0.1, 0.9)).min(fh * 0.9);
    x.save();
    x.scale(k, k);
    match inside {
        "emblem" => inner_emblem(x, r, s, weight * 0.7 / k),
        "chevrons" => chevrons(x, r, &s.loose(), weight * 0.5 / k),
        "bars" => {
            let n = r.int(2, 4);
            for i in 0..n {
                let y = (i as f64 - (n - 1) as f64 / 2.0) * 0.45;
                let l = r.range(0.5, 1.0);
                bar(x, (-l, y), (l, y), t * 2.0);
            }
        }
        // A solid badge (where a label would sit).
        "block" => poly(x, &chamfer(-1.0, -0.34, 2.0, 0.68, 0.2)),
        _ => {}
    }
    x.restore();
    x.restore();
}

/// A chevron whose middle is flat for `flat` of its width (0: a point).
fn chevron_flat(x: &mut Ctx, cx: f64, cy: f64, w: f64, h: f64, t: f64, flat: f64) {
    if flat <= 0.01 {
        return chevron(x, cx, cy, w, h, t);
    }
    let f = w / 2.0 * flat.min(0.9);
    line(x, &[(cx - w / 2.0, cy - h / 2.0), (cx - f, cy + h / 2.0), (cx + f, cy + h / 2.0), (cx + w / 2.0, cy - h / 2.0)], t);
}

/// Stacked chevrons, in columns, pointing any of four ways, pointed or flat, narrowing or not; inside an octagon
/// or corner brackets, or not; the first one's back filled solid, or not.
fn chevrons(x: &mut Ctx, r: &mut R, s: &Set, weight: f64) {
    let t = weight.clamp(0.02, 0.5) * 1.4;
    let n = s.int(r, "chCount", 2, 6).clamp(1, 12);
    let cols = s.int(r, "chCols", 1, 2).clamp(1, 4);
    let dir = s.pick(r, "chDir", &GLYPH_DIRS, &["up", "down"]);
    let depth = s.num(r, "chDepth", 0.3, 0.6).clamp(0.05, 1.0);
    let gap = s.num(r, "chGap", 0.15, 0.5).clamp(0.0, 1.0);
    let taper = s.num(r, "chTaper", 0.0, 0.12).clamp(0.0, 0.3);
    let flat = if s.free { *r.pick(&[0.0, 0.0, 0.35]) } else { s.p.num("chFlat").clamp(0.0, 0.85) };
    let enclose = s.pick(r, "chEnclose", &GLYPH_ENCLOSE, &["none", "none", "none", "octagon", "brackets"]);
    let cap = s.flag(r, "chCap", 0.15);
    let cw = 1.7 / cols as f64 - 0.12;
    // How deep one is: at full depth its arms run at 45°.
    let h = cw / 2.0 * depth;
    let mut pitch = t * 1.15 + gap * 0.45;
    if n > 1 && pitch * (n - 1) as f64 + h + t > 1.8 {
        pitch = ((1.8 - h - t) / (n - 1) as f64).max(t * 0.4);
    }
    x.save();
    match enclose {
        "octagon" => {
            let mut oct = oct_arc(0.96, PI / 8.0, PI / 8.0 + 2.0 * PI - 1e-6, (0.0, 0.0));
            oct.pop();
            closed_line(x, &oct, t * 0.6);
            x.scale(0.62, 0.62);
        }
        "brackets" => {
            for (sx, sy) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
                x.save();
                x.scale(sx, sy);
                line(x, &[(-0.95, -0.4), (-0.95, -0.67), (-0.67, -0.95), (-0.4, -0.95)], t * 0.6);
                x.restore();
            }
            x.scale(0.62, 0.62);
        }
        _ => {}
    }
    match dir {
        "left" => x.rotate(-PI / 2.0),
        "right" => x.rotate(PI / 2.0),
        _ => {}
    }
    // The chevron helper points down for a positive depth; up, left and right draw it pointing up, then turn it.
    let sign = if dir == "down" { 1.0 } else { -1.0 };
    for c in 0..cols {
        let cx = ((2 * c + 1) as f64 - cols as f64) / cols as f64 * 0.85;
        for i in 0..n {
            let y = (i as f64 - (n - 1) as f64 / 2.0) * pitch;
            let w = cw * (1.0 - taper * i as f64).max(0.25);
            chevron_flat(x, cx, y, w, h * sign, t, flat);
            // The cap: the back of the stack's rear chevron filled in.
            if cap && i == (if sign > 0.0 { 0 } else { n - 1 }) {
                let (back, front) = (y - sign * h / 2.0, y + sign * h / 2.0);
                let top = back - sign * pitch.max(t * 1.5) * 0.9;
                let f = w / 2.0 * flat.min(0.9);
                poly(x, &[(cx - w / 2.0 + t * 0.4, top), (cx + w / 2.0 - t * 0.4, top), (cx + w / 2.0, top + sign * t * 0.4), (cx + w / 2.0, back), (cx + f, front), (cx - f, front), (cx - w / 2.0, back), (cx - w / 2.0, top + sign * t * 0.4)]);
            }
        }
    }
    x.restore();
}

/// Slats: a stack of bars whose ends step up and down a diagonal, alternate ones shifted left and right.
fn slats(x: &mut Ctx, r: &mut R, s: &Set) {
    let n = s.int(r, "slCount", 3, 5).clamp(1, 16);
    let slant = s.num(r, "slSlant", 0.3, 0.8).clamp(0.0, 1.5);
    let shift = s.num(r, "slShift", 0.1, 0.35).clamp(0.0, 0.8);
    let gap = s.num(r, "slGap", 0.15, 0.35).clamp(0.02, 0.9);
    let tips = match s.pick(r, "slTips", &GLYPH_TIPS, &["cut", "cut", "round", "square"]) {
        "square" => (0, 0),
        "round" => (2, 2),
        _ => (-1, -1),
    };
    let pitch = 1.8 / n as f64;
    let th = pitch * (1.0 - gap);
    // How far an end rises (or falls) off its bar.
    let d = slant * pitch * 0.8;
    // Steep ends and long tips reach past the box: the whole stack is scaled to fit.
    let high = (n - 1) as f64 / 2.0 * pitch + d + th / 2.0;
    let wide = 0.95 + if tips.0 == 0 { 0.0 } else { th / 2.0 };
    let k = (0.97 / high).min(0.97 / wide).min(1.0);
    x.save();
    x.scale(k, k);
    for i in 0..n {
        let y = (i as f64 - (n - 1) as f64 / 2.0) * pitch;
        let off = if i % 2 == 0 { shift / 2.0 } else { -shift / 2.0 };
        let (xl, xr) = (-0.95 + shift / 2.0 + th / 2.0 + off, 0.95 - shift / 2.0 - th / 2.0 + off);
        // A short level stub at each end, a step below the bar on the left and above it on the right.
        let st = th * 0.5;
        let path: Vec<Pt> = if d > 0.01 { vec![(xl, y + d), (xl + st, y + d), (xl + st + d, y), (xr - st - d, y), (xr - st, y - d), (xr, y - d)] } else { vec![(xl, y), (xr, y)] };
        band(x, &path, th, tips);
    }
    x.restore();
}

/// Ellipses turned round a core (a small emblem, a dot or nothing).
fn orbit(x: &mut Ctx, r: &mut R, s: &Set, weight: f64) {
    let t = weight.clamp(0.01, 0.2) * s.num(r, "orWeight", 0.8, 1.2).clamp(0.1, 3.0);
    let n = s.int(r, "orRings", 1, 3).clamp(1, 8);
    let ry = s.num(r, "orWidth", 0.25, 0.5).clamp(0.05, 0.95);
    let spread = if s.free { 0.0 } else { s.p.num("orSpread") };
    let first = r.range(0.0, PI);
    for i in 0..n {
        let a = if spread > 0.0 { first + i as f64 * spread.to_radians() } else if i == 0 { first } else { r.range(0.0, PI) };
        x.save();
        x.rotate(a);
        ring(x, 0.0, 0.0, 0.95, ry, t);
        x.restore();
    }
    let core = s.pick(r, "orCore", &GLYPH_CORES, &["emblem", "emblem", "dot", "none"]);
    let k = s.num(r, "orCoreSize", 0.4, 0.55).clamp(0.1, 0.9);
    match core {
        "emblem" => {
            x.save();
            x.scale(k, k);
            inner_emblem(x, r, s, weight * 0.8 / k);
            x.restore();
        }
        "dot" => dot(x, 0.0, 0.0, k * 0.4),
        _ => {}
    }
}

/// Hazard stripes: slanted bars across, some missing.
fn stripes(x: &mut Ctx, r: &mut R, s: &Set, aspect: f64) {
    let n = s.int(r, "stCount", 6, 16).clamp(1, 60);
    let step = 2.0 / n as f64;
    let bw = step * s.num(r, "stWidth", 0.45, 0.65).clamp(0.05, 1.0);
    let slant = s.num(r, "stSlant", 0.4, 1.0).clamp(-2.0, 2.0) / aspect;
    let gaps = s.num(r, "stGaps", 0.0, 0.15).clamp(0.0, 0.95);
    // The slant leans the stripes half its width past each end: the row is narrowed to fit.
    x.save();
    x.scale(1.0 / (1.0 + slant.abs() / 2.0), 1.0);
    for i in 0..n {
        if r.chance(gaps) {
            continue;
        }
        let x0 = -1.0 + i as f64 * step + slant / 2.0;
        poly(x, &[(x0, -1.0), (x0 + bw, -1.0), (x0 + bw - slant, 1.0), (x0 - slant, 1.0)]);
    }
    x.restore();
}

/// A barcode: bars a few units wide with gaps, some full height (guard bars).
fn barcode(x: &mut Ctx, r: &mut R, s: &Set) {
    let units = s.int(r, "bcDensity", 25, 60).clamp(4, 200);
    let fill = s.num(r, "bcFill", 0.45, 0.65).clamp(0.05, 1.0);
    let widest = s.int(r, "bcWide", 2, 4).clamp(1, 12);
    let guard = s.num(r, "bcGuard", 0.05, 0.2).clamp(0.0, 1.0);
    let u = 2.0 / units as f64;
    let mut i = 0;
    while i < units {
        let bw = r.int(1, widest).min(units - i);
        if r.chance(fill) {
            let tall = r.chance(guard);
            rect(x, -1.0 + i as f64 * u, if tall { -1.0 } else { -0.75 }, bw as f64 * u, if tall { 2.0 } else { 1.5 });
        }
        i += bw + r.int(1, 2);
    }
}

/// Dots in a grid, between chamfered brackets or not.
fn dots(x: &mut Ctx, r: &mut R, s: &Set, weight: f64, aspect: f64) {
    let t = weight.clamp(0.02, 0.3) * 2.0 / aspect.max(1.0);
    let cols = s.int(r, "dtCols", 8, 20).clamp(1, 60);
    let rows = s.int(r, "dtRows", 2, 4).clamp(1, 12);
    let fill = s.num(r, "dtFill", 0.35, 0.6).clamp(0.0, 1.0);
    let size = s.num(r, "dtSize", 0.4, 0.7).clamp(0.05, 1.0);
    let shape = s.pick(r, "dtShape", &GLYPH_DOT_SHAPES, &["round", "round", "square", "diamond"]);
    let brackets = s.pick(r, "dtBrackets", &GLYPH_BRACKETS, &["both", "both", "none"]);
    let c = 0.1 + 0.5 * s.num(r, "dtCut", 0.3, 0.7).clamp(0.0, 1.0);
    let stagger = s.flag(r, "dtStagger", 0.3);
    // The brackets, drawn in square units at each end.
    for side in [-1.0, 1.0] {
        let on = match brackets {
            "both" => true,
            "left" => side < 0.0,
            "right" => side > 0.0,
            _ => false,
        };
        if on {
            x.save();
            // The upright at the row's end, its arms pointing in.
            x.translate(side * (1.0 - 0.06 / aspect), 0.0);
            x.scale(-side / aspect, 1.0);
            line(x, &[(0.2, -0.95), (-0.0, -0.95 + c), (-0.0, 0.95 - c), (0.2, 0.95)], t * aspect);
            x.restore();
        }
    }
    let (left, right) = (if matches!(brackets, "both" | "left") { -0.8 } else { -0.97 }, if matches!(brackets, "both" | "right") { 0.8 } else { 0.97 });
    let (cell_w, cell_h) = ((right - left) / cols as f64, 1.7 / rows as f64);
    // A dot's radius, in the row's height: it fits its cell both ways.
    let rad = cell_h.min(cell_w * aspect) / 2.0 * size;
    for cx in 0..cols {
        for cy in 0..rows {
            if !r.chance(fill) {
                continue;
            }
            // Staggered: every other row half a step along (and one dot shorter).
            let odd = stagger && cy % 2 == 1;
            if odd && cx == cols - 1 {
                continue;
            }
            let px = left + cell_w * (cx as f64 + if odd { 1.0 } else { 0.5 });
            let py = -0.85 + cell_h * (cy as f64 + 0.5);
            x.save();
            x.translate(px, py);
            x.scale(1.0 / aspect, 1.0);
            match shape {
                "square" => rect(x, -rad, -rad, 2.0 * rad, 2.0 * rad),
                "diamond" => poly(x, &[(0.0, -rad * 1.2), (rad * 1.2, 0.0), (0.0, rad * 1.2), (-rad * 1.2, 0.0)]),
                _ => dot(x, 0.0, 0.0, rad),
            }
            x.restore();
        }
    }
}

/// Runs of arrowheads (> >> >>>), in groups, pointing one way, outwards or inwards.
fn arrows(x: &mut Ctx, r: &mut R, s: &Set, weight: f64, aspect: f64) {
    let t = weight.clamp(0.02, 0.4) * 2.8;
    let group = s.int(r, "arGroup", 2, 4).clamp(1, 12);
    let group_gap = s.num(r, "arGroupGap", 1.5, 3.5).clamp(0.0, 10.0);
    let arrow_gap = s.num(r, "arGap", 0.9, 1.4).clamp(0.2, 5.0);
    let dir = s.pick(r, "arDir", &GLYPH_ARROW_DIRS, &["right", "right", "left", "outwards", "inwards"]);
    let half = s.num(r, "arAngle", 35.0, 55.0).clamp(15.0, 80.0).to_radians();
    // How far the head reaches back from its point (in the row's height).
    let dx = (0.7 / half.tan()).min(1.8);
    let u = (dx * 0.5 + 0.4) / aspect;
    let mut at: Vec<f64> = vec![];
    let mut px = -1.0 + u;
    while px < 1.0 - u {
        for _ in 0..r.int(1, group) {
            if px > 1.0 - u {
                break;
            }
            at.push(px);
            px += u * 1.3 * arrow_gap;
        }
        px += u * group_gap;
    }
    // Centred: the run rarely ends at the edge.
    let shift = at.last().map_or(0.0, |l| (1.0 - u - l) / 2.0);
    for px in at {
        let px = px + shift;
        let facing = match dir {
            "left" => -1.0,
            "outwards" => if px >= 0.0 { 1.0 } else { -1.0 },
            "inwards" => if px >= 0.0 { -1.0 } else { 1.0 },
            _ => 1.0,
        };
        x.save();
        x.translate(px, 0.0);
        x.scale(facing / aspect, 1.0);
        line(x, &[(-dx / 2.0, -0.7), (dx / 2.0, 0.0), (-dx / 2.0, 0.7)], t);
        x.restore();
    }
}

// ---------- panels ----------

pub const PANEL_LAYOUTS: [&str; 6] = ["any", "tag", "card", "square", "strip", "wide"];
pub const PANEL_FILLS: [&str; 2] = ["solid", "outline"];
pub const PANEL_RAMPS: [&str; 2] = ["45°", "square"];
pub const PANEL_CORNERS: [&str; 5] = ["any", "top left", "top right", "bottom right", "bottom left"];

/// One corner of the plate, clockwise from the top left: the direction the outline arrives in and leaves in.
const CORNERS: [((f64, f64), (f64, f64)); 4] = [((0.0, -1.0), (1.0, 0.0)), ((1.0, 0.0), (0.0, 1.0)), ((0.0, 1.0), (-1.0, 0.0)), ((-1.0, 0.0), (0.0, -1.0))];

/// What happens at a corner: nothing, a 45° cut, or a shoulder: one of its edges is stepped in by `d` for `a` from
/// the corner, back out down a ramp (`out`: the edge leaving the corner, as a tag's narrow top over its foot; else
/// the edge arriving).
#[derive(Clone, Copy)]
enum Corner {
    Plain,
    Cut(f64),
    Shoulder { a: f64, d: f64, out: bool },
}

/// The panel generator: a plate's outline from the seed (no text, no content): a rectangle of the layout's shape
/// with so many shoulders (stepped corners), notches along its edges and cut corners, their ramps at 45° or square,
/// its corners rounded; ink tabs with windows set into corners. Solid or outlined.
pub fn draw_panel(x: &mut Ctx, w: f64, h: f64, p: &Params) {
    let mut r = R::new(&format!("panel:{}", p.num("seed")));
    let mut layout = p.str("layout").to_string();
    if layout == "any" {
        layout = r.pick(&PANEL_LAYOUTS[1..]).to_string();
    }
    let (lo, hi) = match layout.as_str() {
        "tag" => (0.16, 0.3),
        "card" => (0.5, 0.72),
        "square" => (0.85, 1.2),
        "strip" => (3.0, 4.5),
        _ => (5.0, 8.0),
    };
    let aspect = lo + (hi - lo) * p.num("prop").clamp(0.0, 1.0);
    let s = p.num("size").clamp(0.05, 1.0);
    let (mut pw, mut ph) = (w * s, w * s / aspect);
    if ph > h * s {
        ph = h * s;
        pw = ph * aspect;
    }
    let (x0, y0) = ((w - pw) / 2.0, (h - ph) / 2.0);
    let short = pw.min(ph);
    let depth = p.num("depth").clamp(0.0, 1.0);
    let square = p.str("ramp") == "square";
    let outline = p.str("fill") == "outline";
    let tabs = if outline { 0 } else { p.num("tabs").round().clamp(0.0, 4.0) as usize };
    let tab_corner = PANEL_CORNERS.iter().position(|c| *c == p.str("tabCorner")).filter(|i| *i > 0).map(|i| i - 1);
    // Edge i runs from corner i to corner i + 1: the top, the right side, the bottom, the left side.
    let lens = [pw, ph, pw, ph];
    // The corners in the seed's order; a corner chosen for a tab stays plain.
    let mut order = [0usize, 1, 2, 3];
    for i in (1..4).rev() {
        order.swap(i, r.int(0, i as i64) as usize);
    }
    // The tabs' corners (the one chosen first), kept plain, with room for the tab along both their edges.
    let tab_side = if pw > ph * 2.0 { ph } else { short * p.num("tabSize").clamp(0.1, 0.6) };
    let tab_corners: Vec<usize> = tab_corner.into_iter().chain(order.iter().copied().filter(|c| Some(*c) != tab_corner)).take(tabs).collect();
    // (A tab as long as an edge, a strip's end, needs the corner at the edge's other end plain as well.)
    let mut plain = tab_corners.clone();
    for c in &tab_corners {
        if tab_side >= 0.9 * lens[*c] {
            plain.push((*c + 1) % 4);
        }
        if tab_side >= 0.9 * lens[(*c + 3) % 4] {
            plain.push((*c + 3) % 4);
        }
    }
    let mut open: Vec<usize> = order.iter().copied().filter(|c| !plain.contains(c)).collect();
    let mut corners = [Corner::Plain; 4];
    // What the corners take of each edge, at its start and at its end.
    let (mut head, mut tail) = ([0.0f64; 4], [0.0f64; 4]);
    for c in &tab_corners {
        head[*c] += tab_side * 1.05;
        tail[(*c + 3) % 4] += tab_side * 1.05;
        // A tab as long as an edge also lies along the edge past that edge's other corner.
        if tab_side >= 0.9 * lens[*c] {
            head[(*c + 1) % 4] += tab_side * 1.05;
        }
        if tab_side >= 0.9 * lens[(*c + 3) % 4] {
            tail[(*c + 2) % 4] += tab_side * 1.05;
        }
    }
    let shoulder_len = p.num("shLen").clamp(0.05, 0.9);
    // How deep each edge has been stepped in: steps on facing edges together never take more than 70% of the
    // plate between them (they would meet, and the outline cross itself).
    let mut deep = [0.0f64; 4];
    let across = [ph, pw, ph, pw];
    for _ in 0..(p.num("shoulders").round().max(0.0) as usize).min(open.len()) {
        let c = open.remove(0);
        // The edge arriving at the corner, and the stepped one: it, or the edge leaving.
        let arriving = (c + 3) % 4;
        let out = r.chance(0.4);
        let stepped = if out { c } else { arriving };
        let d = (short * r.range(0.08, 0.12 + 0.45 * depth).min(0.6)).min(0.7 * across[stepped] - deep[(stepped + 2) % 4]);
        if d < short * 0.04 {
            continue;
        }
        // The edge beside the stepped one is shortened by the step: it needs that much left.
        let beside = if out { arriving } else { c };
        if lens[beside] - head[beside] - tail[beside] - d < short * 0.08 {
            continue;
        }
        let room = lens[stepped] - head[stepped] - tail[stepped] - 2.0 * d - short * 0.1;
        let a = (lens[stepped] * shoulder_len * r.range(0.7, 1.15)).min(room);
        if a < short * 0.04 {
            continue;
        }
        corners[c] = Corner::Shoulder { a, d, out };
        deep[stepped] = deep[stepped].max(d);
        if out {
            head[c] += a + d;
            tail[arriving] += d;
        } else {
            tail[arriving] += a + d;
            head[c] += d;
        }
    }
    for _ in 0..(p.num("cuts").round().max(0.0) as usize).min(open.len()) {
        let c = open.remove(0);
        let k = short * r.range(0.06, 0.18);
        if lens[c] - head[c] - tail[c] < 2.0 * k || lens[(c + 3) % 4] - head[(c + 3) % 4] - tail[(c + 3) % 4] < 2.0 * k {
            continue;
        }
        corners[c] = Corner::Cut(k);
        head[c] += k;
        tail[(c + 3) % 4] += k;
    }
    // Notches: inset stretches along the edges, clear of the corners' steps and of each other.
    let want = p.num("notches").round().max(0.0) as usize;
    let notch_len = p.num("ntLen").clamp(0.03, 0.8);
    let mut notches: [Vec<(f64, f64, f64)>; 4] = Default::default();
    let mut made = 0;
    for _ in 0..want * 30 {
        if made >= want {
            break;
        }
        let e = r.int(0, 3) as usize;
        let len = lens[e];
        let d = short * r.range(0.04, 0.06 + 0.16 * depth);
        if d > 0.7 * across[e] - deep[(e + 2) % 4] {
            continue;
        }
        let half = len * notch_len / 2.0 * r.range(0.7, 1.2);
        let mid = r.range(0.2, 0.8) * len;
        let (s0, s1) = (mid - half, mid + half);
        let ramp = if square { 0.0 } else { d };
        if s0 > head[e] + d && s1 < len - tail[e] - d && s1 - s0 > 2.0 * ramp + d * 0.5 && notches[e].iter().all(|n| s1 < n.0 - d * 2.0 || s0 > n.1 + d * 2.0) {
            notches[e].push((s0, s1, d));
            deep[e] = deep[e].max(d);
            made += 1;
        }
    }
    for n in notches.iter_mut() {
        n.sort_by(|a, b| a.0.total_cmp(&b.0));
    }
    // The outline, clockwise from the top left: each corner's points, then the notches along the edge after it.
    let box_corners = [(x0, y0), (x0 + pw, y0), (x0 + pw, y0 + ph), (x0, y0 + ph)];
    let mut pts: Vec<(f64, f64)> = vec![];
    for i in 0..4 {
        let c = box_corners[i];
        let (u, v) = CORNERS[i];
        // The inward normals of the edge leaving this corner (direction v) and of the one arriving (u).
        let inward_v = (-v.1, v.0);
        let inward_u = (-u.1, u.0);
        match corners[i] {
            Corner::Plain => pts.push(c),
            Corner::Cut(k) => {
                pts.push((c.0 - u.0 * k, c.1 - u.1 * k));
                pts.push((c.0 + v.0 * k, c.1 + v.1 * k));
            }
            Corner::Shoulder { a, d, out: false } => {
                // The incoming edge steps in by d (down a ramp) `a` before the corner; the corner moves in with it.
                let ramp = if square { 0.0 } else { d };
                pts.push((c.0 - u.0 * (a + ramp), c.1 - u.1 * (a + ramp)));
                pts.push((c.0 - u.0 * a + inward_u.0 * d, c.1 - u.1 * a + inward_u.1 * d));
                pts.push((c.0 + inward_u.0 * d, c.1 + inward_u.1 * d));
            }
            Corner::Shoulder { a, d, out: true } => {
                // The outgoing edge is stepped in by d for `a` from the corner, then ramps back out.
                let ramp = if square { 0.0 } else { d };
                pts.push((c.0 + inward_v.0 * d, c.1 + inward_v.1 * d));
                pts.push((c.0 + inward_v.0 * d + v.0 * a, c.1 + inward_v.1 * d + v.1 * a));
                pts.push((c.0 + v.0 * (a + ramp), c.1 + v.1 * (a + ramp)));
            }
        }
        for &(s0, s1, d) in &notches[i] {
            let ramp = if square { 0.0 } else { d };
            let at = |s: f64| (c.0 + v.0 * s, c.1 + v.1 * s);
            let (a0, a1) = (at(s0), at(s1));
            pts.push(a0);
            pts.push((a0.0 + v.0 * ramp + inward_v.0 * d, a0.1 + v.1 * ramp + inward_v.1 * d));
            pts.push((a1.0 - v.0 * ramp + inward_v.0 * d, a1.1 - v.1 * ramp + inward_v.1 * d));
            pts.push(a1);
        }
    }
    pts.dedup_by(|a, b| (a.0 - b.0).abs() < 0.01 && (a.1 - b.1).abs() < 0.01);
    let round = p.num("round").clamp(0.0, 1.0) * short * 0.06;
    let ink = p.str("ink").to_string();
    let paper = p.str("paper").to_string();
    x.save();
    x.translate(w / 2.0, h / 2.0);
    x.rotate(p.num("rot") * PI / 180.0);
    x.translate(-w / 2.0, -h / 2.0);
    x.set_alpha(p.num("alpha"));
    rounded_path(x, &pts, round);
    if outline {
        x.set_stroke(&paper);
        x.set_line_width((short * 0.012 * p.num("line").clamp(0.1, 10.0)).max(1.0));
        x.stroke();
    } else {
        x.set_fill(&paper);
        x.fill();
    }
    // Ink tabs: blocks set into corners, each with a rounded window (clipped to the plate).
    #[allow(unused_mut)]
    let mut tab_log: Vec<(usize, (f64, f64), f64)> = vec![];
    if tabs > 0 {
        rounded_path(x, &pts, round);
        x.clip();
        let window = p.bool("tabWindow");
        for i in tab_corners.iter().copied() {
            if !matches!(corners[i], Corner::Plain) {
                continue;
            }
            // Square: on a strip, as tall as the strip.
            let q = tab_side;
            let c = box_corners[i];
            let tx = if c.0 > x0 + pw / 2.0 { c.0 - q } else { c.0 };
            let ty = if c.1 > y0 + ph / 2.0 { c.1 - q } else { c.1 };
            // Only where it fits whole: a step or notch near the corner would cut into it.
            let e = q * 0.01;
            let fits = (0..=8).all(|i| {
                let s = e + (q - 2.0 * e) * i as f64 / 8.0;
                [(tx + s, ty + e), (tx + s, ty + q - e), (tx + e, ty + s), (tx + q - e, ty + s)].iter().all(|at| inside(&pts, *at))
            });
            if !fits {
                continue;
            }
            tab_log.push((i, (tx, ty), q));
            x.set_fill(&ink);
            x.fill_rect(tx, ty, q, q);
            if window {
                let m = q * 0.14;
                x.set_fill(&paper);
                rounded_path(x, &chamfer(tx + m, ty + m, q - 2.0 * m, q - 2.0 * m, 0.0), q * 0.08);
                x.fill();
            }
        }
    }
    x.restore();
    #[cfg(test)]
    trace::LOG.with(|l| {
        l.borrow_mut().push(trace::Rec::Panel {
            pts: pts.clone(),
            shoulders: corners.iter().filter(|c| matches!(c, Corner::Shoulder { .. })).count(),
            cuts: corners.iter().filter(|c| matches!(c, Corner::Cut(_))).count(),
            notches: notches.iter().map(Vec::len).sum(),
            tabs: tab_log,
        })
    });
}

/// What a design was made of, kept for the tests (the geometry before it is drawn).
#[cfg(test)]
pub(crate) mod trace {
    #[derive(Clone, Debug)]
    pub enum Rec {
        /// One copy of an emblem's band: its path and half width.
        Band { band: usize, copy: usize, pts: Vec<(f64, f64)>, hw: f64 },
        /// What an emblem's bands keep clear of (a bracket, the ring, a dot): a segment and its half width.
        Fixed { a: (f64, f64), b: (f64, f64), hw: f64 },
        /// An emblem: its centre piece's radius, the bands asked for and placed, and each one's steps.
        Emblem { centre: f64, asked: usize, kept: usize, steps: Vec<usize> },
        /// A panel: its outline, what it was given, and its tabs (corner, top left, side).
        Panel { pts: Vec<(f64, f64)>, shoulders: usize, cuts: usize, notches: usize, tabs: Vec<(usize, (f64, f64), f64)> },
    }
    thread_local! {
        pub static LOG: std::cell::RefCell<Vec<Rec>> = const { std::cell::RefCell::new(Vec::new()) };
    }
    pub fn take() -> Vec<Rec> {
        LOG.with(|l| std::mem::take(&mut *l.borrow_mut()))
    }
}

/// Whether a point is inside a polygon (even-odd).
fn inside(pts: &[(f64, f64)], q: (f64, f64)) -> bool {
    let mut c = false;
    let n = pts.len();
    for i in 0..n {
        let (a, b) = (pts[i], pts[(i + n - 1) % n]);
        if (a.1 > q.1) != (b.1 > q.1) && q.0 < (b.0 - a.0) * (q.1 - a.1) / (b.1 - a.1) + a.0 {
            c = !c;
        }
    }
    c
}

/// A closed outline with each corner rounded by `r` (a curve from `r` before the corner to `r` after it, at most
/// half of either edge).
fn rounded_path(x: &mut Ctx, pts: &[(f64, f64)], r: f64) {
    let n = pts.len();
    x.begin_path();
    if n < 3 {
        return;
    }
    for i in 0..n {
        let (p0, p1, p2) = (pts[(i + n - 1) % n], pts[i], pts[(i + 1) % n]);
        let toward = |a: (f64, f64), b: (f64, f64)| {
            let (dx, dy) = (b.0 - a.0, b.1 - a.1);
            let l = (dx * dx + dy * dy).sqrt().max(1e-9);
            let k = r.min(l / 2.0);
            (a.0 + dx / l * k, a.1 + dy / l * k)
        };
        let (a, b) = (toward(p1, p0), toward(p1, p2));
        if i == 0 {
            x.move_to(a.0, a.1);
        } else {
            x.line_to(a.0, a.1);
        }
        // A quadratic through the corner, as a cubic.
        let c1 = (a.0 + (p1.0 - a.0) * 2.0 / 3.0, a.1 + (p1.1 - a.1) * 2.0 / 3.0);
        let c2 = (b.0 + (p1.0 - b.0) * 2.0 / 3.0, b.1 + (p1.1 - b.1) * 2.0 / 3.0);
        x.bezier_to(c1.0, c1.1, c2.0, c2.1, b.0, b.1);
    }
    x.close_path();
}

#[cfg(test)]
#[path = "hud_tests.rs"]
mod more_tests;

#[cfg(test)]
mod tests {
    use crate::generators::draw_generator;
    use serde_json::json;

    fn draw(kind: &str, p: serde_json::Value) -> crate::frame::Frame {
        draw_generator(kind, p.as_object().unwrap(), 160, 120)
    }

    fn inked(f: &crate::frame::Frame) -> usize {
        f.data.chunks_exact(4).filter(|p| p[3] > 0).count()
    }

    #[test]
    fn a_seed_is_one_design() {
        for kind in ["glyph", "panel"] {
            let a = draw(kind, json!({ "seed": 7 }));
            assert_eq!(a.data, draw(kind, json!({ "seed": 7 })).data, "{kind}: the same seed, the same picture");
            assert_ne!(a.data, draw(kind, json!({ "seed": 8 })).data, "{kind}: another seed, another picture");
        }
    }

    /// Pinwheels (turned, not mirrored) keep their bands out of the middle, so no arms meet at the centre: a ring
    /// round the centre piece stays empty for every seed.
    #[test]
    fn pinwheels_leave_the_middle_open() {
        let n = 240;
        for seed in 0..200 {
            let f = draw_generator("glyph", json!({ "seed": seed, "kind": "emblem", "arrange": "pinwheel", "fill": "solid", "size": 1.0, "centre": "none" }).as_object().unwrap(), n, n);
            let c = n as f64 / 2.0;
            for y in 0..n {
                for x in 0..n {
                    let d = ((x as f64 + 0.5 - c).powi(2) + (y as f64 + 0.5 - c).powi(2)).sqrt() / c;
                    if d > 0.25 && d < 0.28 {
                        assert!(f.data[(y * n + x) * 4 + 3] < 64, "seed {seed}: ink at {d:.3} of the radius");
                    }
                }
            }
        }
    }

    /// A kind's own settings change its picture, and are the seed's while the seed picks the kind.
    #[test]
    fn each_kind_has_its_own_settings() {
        for (kind, set) in [
            ("emblem", json!({ "bands": 7 })),
            ("frame", json!({ "frMark": "chevrons" })),
            ("slats", json!({ "slCount": 7 })),
            ("chevrons", json!({ "chCount": 7 })),
            ("stripes", json!({ "stSlant": -0.7 })),
            ("barcode", json!({ "bcDensity": 20 })),
            ("dots", json!({ "dtShape": "square" })),
            ("arrows", json!({ "arDir": "left" })),
            ("orbit", json!({ "orRings": 5 })),
        ] {
            let mut with = json!({ "seed": 3, "kind": kind });
            let (key, value) = set.as_object().unwrap().iter().next().unwrap();
            with[key] = value.clone();
            assert_ne!(draw("glyph", json!({ "seed": 3, "kind": kind })).data, draw("glyph", with).data, "{kind}: {key} changed nothing");
            let mut any = json!({ "seed": 3 });
            any[key] = value.clone();
            assert_eq!(draw("glyph", json!({ "seed": 3 })).data, draw("glyph", any).data, "the seed picks {key} when it picks the kind");
        }
        for set in [json!({ "shoulders": 3 }), json!({ "notches": 4 }), json!({ "cuts": 3 }), json!({ "ramp": "square" }), json!({ "tabs": 2 }), json!({ "prop": 1 }), json!({ "rot": 30 })] {
            let mut with = json!({ "seed": 3, "layout": "card" });
            let (key, value) = set.as_object().unwrap().iter().next().unwrap();
            with[key] = value.clone();
            assert_ne!(draw("panel", json!({ "seed": 3, "layout": "card" })).data, draw("panel", with).data, "panel: {key} changed nothing");
        }
    }

    #[test]
    fn every_kind_and_layout_draws() {
        for k in &super::GLYPH_KINDS {
            for seed in 1..6 {
                assert!(inked(&draw("glyph", json!({ "seed": seed, "kind": k }))) > 50, "glyph {k} seed {seed} drew nothing");
            }
        }
        for l in &super::PANEL_LAYOUTS {
            for seed in 1..6 {
                let f = draw("panel", json!({ "seed": seed, "layout": l, "size": 0.8 }));
                assert!(inked(&f) > 500, "panel {l} seed {seed} drew nothing");
                // Nothing past the plate: the frame's edge (10% around a plate of 80%) stays clear.
                let clear = (0..160).all(|x| f.data[x * 4 + 3] == 0 && f.data[((119 * 160) + x) * 4 + 3] == 0);
                assert!(clear, "panel {l} seed {seed} drew past its plate");
            }
        }
    }
}

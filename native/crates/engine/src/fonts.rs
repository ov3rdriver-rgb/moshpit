//! Text for the canvas: CSS font strings matched against the system's fonts (fontdb), glyph outlines from
//! ttf-parser filled as paths. Generic families map as Chromium maps them on Windows by default (Arial, Times
//! New Roman, Courier New). Glyphs a font lacks fall back to a short list of symbol fonts.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};
use tiny_skia::{Path, PathBuilder, Transform};

#[derive(Clone, Debug, PartialEq)]
pub struct FontSpec {
    pub weight: u16,
    pub size: f64,
    pub families: Vec<String>,
}

impl FontSpec {
    /// "[style] [weight] <size>px <family>[, <family>…]".
    pub fn parse(css: &str) -> FontSpec {
        let mut weight = 400;
        let mut size = 10.0;
        let mut rest = css.trim();
        loop {
            let (tok, tail) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
            if let Some(px) = tok.strip_suffix("px") {
                size = px.parse().unwrap_or(10.0);
                rest = tail.trim();
                break;
            }
            match tok {
                "bold" => weight = 700,
                "normal" | "italic" | "oblique" => {}
                t => {
                    if let Ok(w) = t.parse::<u16>() {
                        weight = w;
                    }
                }
            }
            if tail.is_empty() {
                rest = "";
                break;
            }
            rest = tail.trim();
        }
        let families = rest.split(',').map(|f| f.trim().trim_matches('"').trim_matches('\'').to_string()).filter(|f| !f.is_empty()).collect();
        FontSpec { weight, size, families }
    }
}

struct Fonts {
    db: fontdb::Database,
    data: Mutex<HashMap<fontdb::ID, Arc<(Vec<u8>, u32)>>>,
    glyphs: Mutex<HashMap<(fontdb::ID, u16), Option<Path>>>,
}

fn fonts() -> &'static Fonts {
    static F: OnceLock<Fonts> = OnceLock::new();
    F.get_or_init(|| {
        let mut db = fontdb::Database::new();
        db.load_system_fonts();
        db.set_sans_serif_family("Arial");
        db.set_serif_family("Times New Roman");
        db.set_monospace_family("Courier New");
        Fonts { db, data: Mutex::new(HashMap::new()), glyphs: Mutex::new(HashMap::new()) }
    })
}

/// Find the installed fonts now, and load the fallback faces every label draws with: the first frame with text
/// (a blob tracker's readouts, type) otherwise waits about 100 ms for it. The app calls it on a thread at startup.
pub fn warm() {
    let _ = layout(&FontSpec::parse("500 12px \"IBM Plex Mono\", ui-monospace, monospace"), "0123456789 WH");
}

/// The installed font families, sorted and without repeats (the text generator's font picker).
pub fn families() -> Vec<String> {
    let mut v: Vec<String> = fonts().db.faces().filter_map(|f| f.families.first().map(|(n, _)| n.clone())).collect();
    v.sort_by_key(|n| n.to_lowercase());
    v.dedup();
    v
}

fn family(name: &str) -> fontdb::Family<'_> {
    match name {
        "sans-serif" => fontdb::Family::SansSerif,
        "serif" => fontdb::Family::Serif,
        "monospace" => fontdb::Family::Monospace,
        "cursive" => fontdb::Family::Cursive,
        "fantasy" => fontdb::Family::Fantasy,
        n => fontdb::Family::Name(n),
    }
}

fn query(families: &[&str], weight: u16) -> Option<fontdb::ID> {
    let f = fonts();
    let fams: Vec<fontdb::Family> = families.iter().map(|n| family(n)).collect();
    f.db.query(&fontdb::Query { families: &fams, weight: fontdb::Weight(weight), ..Default::default() })
}

fn face_data(id: fontdb::ID) -> Option<Arc<(Vec<u8>, u32)>> {
    let f = fonts();
    if let Some(d) = f.data.lock().unwrap().get(&id) {
        return Some(d.clone());
    }
    let d = f.db.with_face_data(id, |data, index| Arc::new((data.to_vec(), index)))?;
    f.data.lock().unwrap().insert(id, d.clone());
    Some(d)
}

/// The face for a spec, then fallbacks for missing glyphs (looked up once per families and weight).
fn faces(spec: &FontSpec) -> Vec<fontdb::ID> {
    static SEEN: OnceLock<Mutex<HashMap<(Vec<String>, u16), Vec<fontdb::ID>>>> = OnceLock::new();
    let seen = SEEN.get_or_init(|| Mutex::new(HashMap::new()));
    let key = (spec.families.clone(), spec.weight);
    if let Some(v) = seen.lock().unwrap_or_else(|e| e.into_inner()).get(&key) {
        return v.clone();
    }
    let v = find_faces(spec);
    seen.lock().unwrap_or_else(|e| e.into_inner()).insert(key, v.clone());
    v
}

fn find_faces(spec: &FontSpec) -> Vec<fontdb::ID> {
    let fams: Vec<&str> = spec.families.iter().map(String::as_str).collect();
    let mut out = Vec::new();
    if let Some(id) = query(&fams, spec.weight).or_else(|| query(&["sans-serif"], spec.weight)) {
        out.push(id);
    }
    for fb in ["Segoe UI Symbol", "Segoe UI", "Arial", "MS Gothic", "DejaVu Sans", "Noto Sans"] {
        if let Some(id) = query(&[fb], 400) {
            if !out.contains(&id) {
                out.push(id);
            }
        }
    }
    out
}

struct Builder(PathBuilder);
impl ttf_parser::OutlineBuilder for Builder {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.move_to(x, -y);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.0.line_to(x, -y);
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        self.0.quad_to(x1, -y1, x, -y);
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        self.0.cubic_to(x1, -y1, x2, -y2, x, -y);
    }
    fn close(&mut self) {
        self.0.close();
    }
}

pub struct Laid {
    /// The text's outline in pixels, its baseline at y = 0, starting at x = 0.
    pub path: Option<Path>,
    pub width: f64,
    /// Em-box ascent and descent (normalised typo metrics, as Chrome's text baselines use), in pixels.
    pub ascent: f64,
    pub descent: f64,
}

/// Each char's face, glyph and advance (pixels).
fn shape(spec: &FontSpec, s: &str) -> (Vec<(fontdb::ID, u16, f64, f64)>, f64, f64) {
    let ids = faces(spec);
    let datas: Vec<(fontdb::ID, Arc<(Vec<u8>, u32)>)> = ids.iter().filter_map(|id| face_data(*id).map(|d| (*id, d))).collect();
    let parsed: Vec<(fontdb::ID, ttf_parser::Face)> = datas.iter().filter_map(|(id, d)| ttf_parser::Face::parse(&d.0, d.1).ok().map(|f| (*id, f))).collect();
    let (mut asc, mut desc) = (0.8 * spec.size, 0.2 * spec.size);
    if let Some((_, f)) = parsed.first() {
        let upem = f.units_per_em() as f64;
        let (a, d) = f
            .tables()
            .os2
            .map(|o| (o.typographic_ascender() as f64, -(o.typographic_descender() as f64)))
            .unwrap_or((f.ascender() as f64, -(f.descender() as f64)));
        let tot = (a + d).max(1.0);
        asc = a / tot * spec.size;
        desc = d / tot * spec.size;
        let _ = upem;
    }
    let mut out = Vec::new();
    for ch in s.chars() {
        let hit = parsed.iter().find_map(|(id, f)| f.glyph_index(ch).map(|g| (*id, f, g)));
        let (id, f, g) = match hit {
            Some(h) => h,
            None => match parsed.first() {
                Some((id, f)) => (*id, f, f.glyph_index(ch).unwrap_or(ttf_parser::GlyphId(0))),
                None => continue,
            },
        };
        let scale = spec.size / f.units_per_em() as f64;
        let adv = f.glyph_hor_advance(g).unwrap_or(0) as f64 * scale;
        out.push((id, g.0, adv, scale));
    }
    (out, asc, desc)
}

pub fn measure(spec: &FontSpec, s: &str) -> f64 {
    shape(spec, s).0.iter().map(|g| g.2).sum()
}

pub fn layout(spec: &FontSpec, s: &str) -> Option<Laid> {
    layout_spaced(spec, s, 0.0)
}

/// Layout with `spacing` pixels added after every character (CSS letter-spacing).
pub fn layout_spaced(spec: &FontSpec, s: &str, spacing: f64) -> Option<Laid> {
    let (glyphs, ascent, descent) = shape(spec, s);
    let f = fonts();
    let mut pb = PathBuilder::new();
    let mut x = 0.0;
    for (id, g, adv, scale) in &glyphs {
        let key = (*id, *g);
        let cached = f.glyphs.lock().unwrap().get(&key).cloned();
        let outline = match cached {
            Some(o) => o,
            None => {
                let o = face_data(*id).and_then(|d| {
                    let face = ttf_parser::Face::parse(&d.0, d.1).ok()?;
                    let mut b = Builder(PathBuilder::new());
                    face.outline_glyph(ttf_parser::GlyphId(*g), &mut b)?;
                    b.0.finish()
                });
                f.glyphs.lock().unwrap().insert(key, o.clone());
                o
            }
        };
        if let Some(p) = outline.and_then(|p| p.transform(Transform::from_row(*scale as f32, 0.0, 0.0, *scale as f32, x as f32, 0.0))) {
            pb.push_path(&p);
        }
        x += adv + spacing;
    }
    Some(Laid { path: pb.finish(), width: x, ascent, descent })
}

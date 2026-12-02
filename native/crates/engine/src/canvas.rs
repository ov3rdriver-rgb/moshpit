//! The slice of the Canvas 2D API the effects draw with (types.ts `Ctx2D`), on tiny-skia. Chrome's canvas is
//! Skia too, and tiny-skia ports Skia's raster pipeline, so composite ops, image sampling and coverage agree
//! closely. Text is drawn from the system's fonts (fonts.rs) and is close to Chrome, not exact.

use crate::fonts;
use crate::frame::Frame;
use rayon::prelude::*;
use tiny_skia::{
    BlendMode, Color, FillRule, FilterQuality, LineCap, LineJoin, Mask, Paint, PathBuilder, Pattern, Pixmap, PremultipliedColorU8, Rect,
    SpreadMode, Stroke, Transform,
};

/// A canvas: premultiplied pixels, like Chrome's backing store.
#[derive(Clone)]
pub struct Canvas {
    pub pix: Pixmap,
}

impl Canvas {
    /// A transparent canvas (never zero-sized).
    pub fn new(w: usize, h: usize) -> Canvas {
        Canvas { pix: Pixmap::new(w.max(1) as u32, h.max(1) as u32).unwrap() }
    }
    pub fn width(&self) -> usize {
        self.pix.width() as usize
    }
    pub fn height(&self) -> usize {
        self.pix.height() as usize
    }
    /// putImageData onto a fresh canvas.
    pub fn from_frame(f: &Frame) -> Canvas {
        let mut c = Canvas::new(f.width, f.height);
        let w = f.width.max(1);
        c.pix.pixels_mut().par_chunks_mut(w).zip(f.data.par_chunks(w * 4)).for_each(|(row, src)| {
            for (px, s) in row.iter_mut().zip(src.chunks_exact(4)) {
                *px = premul(s[0], s[1], s[2], s[3]);
            }
        });
        c
    }
    /// getImageData of the whole canvas.
    pub fn to_frame(&self) -> Frame {
        let w = self.width();
        let mut out = vec![0u8; w * self.height() * 4];
        out.par_chunks_mut(w * 4).zip(self.pix.pixels().par_chunks(w)).for_each(|(o, row)| {
            for (d, p) in o.chunks_exact_mut(4).zip(row) {
                let a = p.alpha();
                if a == 255 {
                    d.copy_from_slice(&[p.red(), p.green(), p.blue(), 255]);
                } else if a != 0 {
                    let un = |c: u8| ((c as f32 * 255.0 / a as f32) + 0.5).min(255.0) as u8;
                    d.copy_from_slice(&[un(p.red()), un(p.green()), un(p.blue()), a]);
                }
            }
        });
        Frame { width: self.width(), height: self.height(), data: out }
    }
    pub fn ctx(&mut self) -> Ctx<'_> {
        Ctx { c: self, st: State::default(), stack: Vec::new(), path: PathBuilder::new() }
    }
}

/// Skia's SkPremultiplyARGBInline: c·a/255, rounded.
#[inline]
fn premul(r: u8, g: u8, b: u8, a: u8) -> PremultipliedColorU8 {
    let m = |c: u8| {
        let p = c as u32 * a as u32 + 128;
        ((p + (p >> 8)) >> 8) as u8
    };
    PremultipliedColorU8::from_rgba(m(r), m(g), m(b), a).unwrap()
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Baseline {
    Alphabetic,
    Top,
    Middle,
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Align {
    Left,
    Center,
    Right,
}

/// A canvas gradient (createLinearGradient / createRadialGradient with an inner radius of 0 at the same centre).
#[derive(Clone, Debug, PartialEq)]
pub enum Gradient {
    Linear { x0: f64, y0: f64, x1: f64, y1: f64, stops: Vec<(f64, [u8; 4])> },
    Radial { cx: f64, cy: f64, r: f64, stops: Vec<(f64, [u8; 4])> },
}

impl Gradient {
    /// addColorStop: stops keep the order they were added in (equal offsets stay in that order).
    pub fn add_stop(&mut self, at: f64, css: &str) {
        let Some(c) = parse_color(css) else { return };
        let stops = match self {
            Gradient::Linear { stops, .. } | Gradient::Radial { stops, .. } => stops,
        };
        let i = stops.iter().position(|s| s.0 > at).unwrap_or(stops.len());
        stops.insert(i, (at.clamp(0.0, 1.0), c));
    }
}

#[derive(Clone)]
struct State {
    t: Transform,
    alpha: f32,
    op: BlendMode,
    fill: [u8; 4],
    gradient: Option<Gradient>,
    letter_spacing: f64,
    stroke: [u8; 4],
    line_width: f32,
    cap: LineCap,
    font: fonts::FontSpec,
    baseline: Baseline,
    align: Align,
    shadow: [u8; 4],
    shadow_blur: f32,
    clip: Option<Mask>,
}

impl Default for State {
    fn default() -> Self {
        State {
            t: Transform::identity(),
            alpha: 1.0,
            op: BlendMode::SourceOver,
            fill: [0, 0, 0, 255],
            gradient: None,
            letter_spacing: 0.0,
            stroke: [0, 0, 0, 255],
            line_width: 1.0,
            cap: LineCap::Butt,
            font: fonts::FontSpec::parse("10px sans-serif"),
            baseline: Baseline::Alphabetic,
            align: Align::Left,
            shadow: [0, 0, 0, 0],
            shadow_blur: 0.0,
            clip: None,
        }
    }
}

/// A 2D context on a canvas: state stack, current path, the drawing calls.
pub struct Ctx<'a> {
    c: &'a mut Canvas,
    st: State,
    stack: Vec<State>,
    path: PathBuilder,
}

/// A canvas `globalCompositeOperation`.
pub fn blend_mode(op: &str) -> BlendMode {
    match op {
        "difference" => BlendMode::Difference,
        "screen" => BlendMode::Screen,
        "multiply" => BlendMode::Multiply,
        "exclusion" => BlendMode::Exclusion,
        "overlay" => BlendMode::Overlay,
        "hard-light" => BlendMode::HardLight,
        "soft-light" => BlendMode::SoftLight,
        "lighter" => BlendMode::Plus,
        "hue" => BlendMode::Hue,
        "saturation" => BlendMode::Saturation,
        "color" => BlendMode::Color,
        "luminosity" => BlendMode::Luminosity,
        "color-dodge" => BlendMode::ColorDodge,
        "color-burn" => BlendMode::ColorBurn,
        "darken" => BlendMode::Darken,
        "lighten" => BlendMode::Lighten,
        "destination-out" => BlendMode::DestinationOut,
        "destination-over" => BlendMode::DestinationOver,
        "destination-in" => BlendMode::DestinationIn,
        "source-in" => BlendMode::SourceIn,
        "copy" => BlendMode::Source,
        _ => BlendMode::SourceOver,
    }
}

impl<'a> Ctx<'a> {
    pub fn width(&self) -> usize {
        self.c.width()
    }
    pub fn height(&self) -> usize {
        self.c.height()
    }
    pub fn save(&mut self) {
        self.stack.push(self.st.clone());
    }
    pub fn restore(&mut self) {
        if let Some(s) = self.stack.pop() {
            self.st = s;
        }
    }
    pub fn translate(&mut self, x: f64, y: f64) {
        self.st.t = self.st.t.pre_translate(x as f32, y as f32);
    }
    pub fn rotate(&mut self, a: f64) {
        let (s, c) = (a.sin() as f32, a.cos() as f32);
        self.st.t = self.st.t.pre_concat(Transform::from_row(c, s, -s, c, 0.0, 0.0));
    }
    pub fn scale(&mut self, x: f64, y: f64) {
        self.st.t = self.st.t.pre_scale(x as f32, y as f32);
    }
    pub fn set_composite(&mut self, op: &str) {
        self.st.op = blend_mode(op);
    }
    pub fn set_alpha(&mut self, a: f64) {
        // Out-of-range values are ignored, as in the browser.
        if (0.0..=1.0).contains(&a) {
            self.st.alpha = a as f32;
        }
    }
    pub fn set_fill(&mut self, css: &str) {
        if let Some(c) = parse_color(css) {
            self.st.fill = c;
            self.st.gradient = None;
        }
    }
    pub fn set_fill_gradient(&mut self, g: Gradient) {
        self.st.gradient = Some(g);
    }
    /// letterSpacing in pixels: added after every character.
    pub fn set_letter_spacing(&mut self, px: f64) {
        self.st.letter_spacing = if px.is_finite() { px } else { 0.0 };
    }

    /// The fill paint: the colour, or the gradient as a shader.
    fn fill_paint(&self) -> Paint<'static> {
        let mut p = self.paint_color(self.st.fill);
        let Some(g) = &self.st.gradient else { return p };
        let stop = |(at, c): &(f64, [u8; 4])| {
            tiny_skia::GradientStop::new(*at as f32, Color::from_rgba8(c[0], c[1], c[2], (c[3] as f32 * self.st.alpha).round() as u8))
        };
        let shader = match g {
            Gradient::Linear { x0, y0, x1, y1, stops } => tiny_skia::LinearGradient::new(
                tiny_skia::Point::from_xy(*x0 as f32, *y0 as f32),
                tiny_skia::Point::from_xy(*x1 as f32, *y1 as f32),
                stops.iter().map(stop).collect(),
                SpreadMode::Pad,
                Transform::identity(),
            ),
            Gradient::Radial { cx, cy, r, stops } => tiny_skia::RadialGradient::new(
                tiny_skia::Point::from_xy(*cx as f32, *cy as f32),
                tiny_skia::Point::from_xy(*cx as f32, *cy as f32),
                *r as f32,
                stops.iter().map(stop).collect(),
                SpreadMode::Pad,
                Transform::identity(),
            ),
        };
        if let Some(s) = shader {
            p.shader = s;
        }
        p
    }
    pub fn set_stroke(&mut self, css: &str) {
        if let Some(c) = parse_color(css) {
            self.st.stroke = c;
        }
    }
    pub fn set_line_width(&mut self, w: f64) {
        if w > 0.0 && w.is_finite() {
            self.st.line_width = w as f32;
        }
    }
    pub fn set_line_cap_round(&mut self) {
        self.st.cap = LineCap::Round;
    }
    pub fn set_font(&mut self, css: &str) {
        self.st.font = fonts::FontSpec::parse(css);
    }
    pub fn set_baseline(&mut self, b: Baseline) {
        self.st.baseline = b;
    }
    pub fn set_align(&mut self, a: Align) {
        self.st.align = a;
    }
    pub fn set_shadow(&mut self, css: &str, blur: f64) {
        if let Some(c) = parse_color(css) {
            self.st.shadow = c;
        }
        self.st.shadow_blur = blur.max(0.0) as f32;
    }

    fn paint_color(&self, c: [u8; 4]) -> Paint<'static> {
        let mut p = Paint::default();
        let a = (c[3] as f32 / 255.0) * self.st.alpha;
        p.set_color(Color::from_rgba(c[0] as f32 / 255.0, c[1] as f32 / 255.0, c[2] as f32 / 255.0, a).unwrap());
        p.blend_mode = self.st.op;
        p.anti_alias = true;
        p
    }

    // ---------- images ----------

    /// drawImage(img, dx, dy).
    pub fn draw_image(&mut self, src: &Pixmap, dx: f64, dy: f64) {
        let (w, h) = (src.width() as f64, src.height() as f64);
        self.draw_image_sub(src, 0.0, 0.0, w, h, dx, dy, w, h);
    }
    /// drawImage(img, dx, dy, dw, dh).
    pub fn draw_image_sized(&mut self, src: &Pixmap, dx: f64, dy: f64, dw: f64, dh: f64) {
        let (w, h) = (src.width() as f64, src.height() as f64);
        self.draw_image_sub(src, 0.0, 0.0, w, h, dx, dy, dw, dh);
    }
    /// drawImage(img, sx, sy, sw, sh, dx, dy, dw, dh).
    #[allow(clippy::too_many_arguments)]
    pub fn draw_image_sub(&mut self, src: &Pixmap, sx: f64, sy: f64, sw: f64, sh: f64, dx: f64, dy: f64, dw: f64, dh: f64) {
        // Negative sizes flip to positive ones covering the same area (the browser's normalisation).
        let (mut sx, mut sy, mut sw, mut sh, mut dx, mut dy, mut dw, mut dh) = (sx, sy, sw, sh, dx, dy, dw, dh);
        if sw < 0.0 {
            sx += sw;
            sw = -sw;
        }
        if sh < 0.0 {
            sy += sh;
            sh = -sh;
        }
        if dw < 0.0 {
            dx += dw;
            dw = -dw;
        }
        if dh < 0.0 {
            dy += dh;
            dh = -dh;
        }
        if sw == 0.0 || sh == 0.0 || dw == 0.0 || dh == 0.0 {
            return;
        }
        // The source rect is clipped to the image, and the destination with it (as Blink does).
        let (iw, ih) = (src.width() as f64, src.height() as f64);
        let (cx0, cy0, cx1, cy1) = (sx.max(0.0), sy.max(0.0), (sx + sw).min(iw), (sy + sh).min(ih));
        if cx1 <= cx0 || cy1 <= cy0 {
            return;
        }
        let (kx, ky) = (dw / sw, dh / sh);
        let (ndx, ndy, ndw, ndh) = (dx + (cx0 - sx) * kx, dy + (cy0 - sy) * ky, (cx1 - cx0) * kx, (cy1 - cy0) * ky);
        let (sx, sy, sw, sh, dx, dy, dw, dh) = (cx0, cy0, cx1 - cx0, cy1 - cy0, ndx, ndy, ndw, ndh);
        let (kx, ky) = (dw / sw, dh / sh);
        let t = self.st.t;
        // Exact copies at whole-pixel translations.
        let whole = !t.has_skew()
            && t.sx == 1.0
            && t.sy == 1.0
            && (kx - 1.0).abs() < 1e-9
            && (ky - 1.0).abs() < 1e-9
            && ((dx - sx + t.tx as f64).fract()).abs() < 1e-9
            && ((dy - sy + t.ty as f64).fract()).abs() < 1e-9;
        // Blink antialiases drawImage only when the transform turns or skews it (or it's under a pixel).
        let turned = t.kx != 0.0 || t.ky != 0.0;
        let dev_w = dw * (t.sx as f64).hypot(t.ky as f64);
        let dev_h = dh * (t.kx as f64).hypot(t.sy as f64);
        let aa = turned || dev_w < 1.0 || dev_h < 1.0;
        let Some(r) = Rect::from_xywh(dx as f32, dy as f32, dw as f32, dh as f32) else { return };
        // Source pixels → user space.
        let pat_t = Transform::from_row(kx as f32, 0.0, 0.0, ky as f32, (dx - sx * kx) as f32, (dy - sy * ky) as f32);
        let op = self.st.op;
        if whole && lowp_mode(op) {
            // A whole-pixel copy: the source pixels laid on the device, blended in Skia's 8-bit pipeline.
            let (ox, oy) = ((dx - sx + t.tx as f64).round() as i64, (dy - sy + t.ty as f64).round() as i64);
            let Some((x0, y0, x1, y1)) = self.device_rect(r) else { return };
            let mut layer = Pixmap::new((x1 - x0) as u32, (y1 - y0) as u32).unwrap();
            let (sw_, sh_) = (src.width() as i64, src.height() as i64);
            let (sp, lw) = (src.pixels(), (x1 - x0) as usize);
            for (j, px) in layer.pixels_mut().iter_mut().enumerate() {
                let (x, y) = (x0 + (j % lw) as i64 - ox, y0 + (j / lw) as i64 - oy);
                if x >= 0 && y >= 0 && x < sw_ && y < sh_ {
                    *px = sp[(y * sw_ + x) as usize];
                }
            }
            self.composite(&layer, x0, y0, None);
            return;
        }
        // Skia's legacy shader only takes opaque images (and scale-translate matrices): a translucent image, or a turned
        // one, goes through the raster pipeline's float sampler (found with Chrome probes).
        let translucent = src.pixels().iter().any(|p| p.alpha() < 255);
        if !whole && lowp_mode(op) && (turned || translucent) {
            // A turned draw leaves the legacy shader (it handles scale and translate only): Skia's float raster
            // pipeline samples and blends it.
            self.draw_highp(src, t.pre_concat(pat_t), r);
            return;
        }
        if !whole && op == BlendMode::SourceOver {
            // Chrome's software canvas draws source-over images through Skia's legacy bitmap shader: fixed-point
            // stepping and 4-bit bilinear weights. Sampled here into a device-space layer, then blended.
            self.draw_legacy(src, t.pre_concat(pat_t), r, aa);
            return;
        }
        let quality = if whole { FilterQuality::Nearest } else { FilterQuality::Bilinear };
        let shader = Pattern::new(src.as_ref(), SpreadMode::Pad, quality, self.st.alpha, pat_t);
        let paint = Paint { shader, blend_mode: op, anti_alias: aa, ..Paint::default() };
        self.fill_rect_paint(r, &paint);
    }

    /// The device pixels a non-antialiased user rect covers (edges rounded as Skia's), clipped to the canvas.
    fn device_rect(&self, r: Rect) -> Option<(i64, i64, i64, i64)> {
        let d = r.transform(self.st.t)?;
        let rd = |v: f32| (v + 0.5).floor() as i64;
        let (cw, ch) = (self.c.pix.width() as i64, self.c.pix.height() as i64);
        let (x0, y0, x1, y1) = (rd(d.left()).max(0), rd(d.top()).max(0), rd(d.right()).min(cw), rd(d.bottom()).min(ch));
        (x1 > x0 && y1 > y0).then_some((x0, y0, x1, y1))
    }

    /// Fill user-space rect `r` with `src` mapped to the device by `m`, sampled as Skia's legacy bilinear does.
    fn draw_legacy(&mut self, src: &Pixmap, m: Transform, r: Rect, aa: bool) {
        let t = self.st.t;
        let (cw, ch) = (self.c.pix.width() as i64, self.c.pix.height() as i64);
        let (x0, y0, x1, y1, cov) = if aa {
            let Some(dev) = PathBuilder::from_rect(r).transform(t) else { return };
            let b = dev.bounds();
            let mut m = Mask::new(cw as u32, ch as u32).unwrap();
            m.fill_path(&dev, FillRule::Winding, true, Transform::identity());
            (b.left().floor() as i64, b.top().floor() as i64, b.right().ceil() as i64, b.bottom().ceil() as i64, Some(m))
        } else {
            let Some((x0, y0, x1, y1)) = self.device_rect(r) else { return };
            (x0, y0, x1, y1, None)
        };
        let (x0, y0, x1, y1) = (x0.max(0), y0.max(0), x1.min(cw), y1.min(ch));
        if x1 <= x0 || y1 <= y0 {
            return;
        }
        let Some(layer) = legacy_sample(src, m, x0, y0, x1, y1) else { return };
        self.composite(&layer, x0, y0, cov.as_ref());
    }

    /// A draw of a turned or translucent `src` mapped to the device by `m` over user rect `r` (antialiased), as Skia's
    /// raster pipeline runs it: the inverse matrix in f32 with fused multiply-adds, bilinear taps clamped to the
    /// image with f32 weights, the paint alpha, source-over and the coverage lerp in f32, stored rounded.
    fn draw_highp(&mut self, src: &Pixmap, m: Transform, r: Rect) {
        let t = self.st.t;
        let (cw, ch) = (self.c.pix.width() as i64, self.c.pix.height() as i64);
        let Some(dev) = PathBuilder::from_rect(r).transform(t) else { return };
        let b = dev.bounds();
        let mut cov = Mask::new(cw as u32, ch as u32).unwrap();
        cov.fill_path(&dev, FillRule::Winding, true, Transform::identity());
        let (x0, y0) = ((b.left().floor() as i64).max(0), (b.top().floor() as i64).max(0));
        let (x1, y1) = ((b.right().ceil() as i64).min(cw), (b.bottom().ceil() as i64).min(ch));
        if x1 <= x0 || y1 <= y0 {
            return;
        }
        let (a, bb, c, d, e, f) = (m.sx as f64, m.ky as f64, m.kx as f64, m.sy as f64, m.tx as f64, m.ty as f64);
        let det = a * d - bb * c;
        if det == 0.0 || !det.is_finite() {
            return;
        }
        let (isx, iky, ikx, isy) = ((d / det) as f32, (-bb / det) as f32, (-c / det) as f32, (a / det) as f32);
        let (itx, ity) = (((c * f - d * e) / det) as f32, ((bb * e - a * f) / det) as f32);
        let op = self.st.op;
        let (sw, sh) = (src.width() as usize, src.height() as usize);
        let sp = src.pixels();
        let px = |x: f32, y: f32| -> [f32; 4] {
            let xi = x.clamp(0.0, (sw - 1) as f32) as usize;
            let yi = y.clamp(0.0, (sh - 1) as f32) as usize;
            let p = sp[yi * sw + xi];
            let k = 1.0f32 / 255.0;
            [p.red() as f32 * k, p.green() as f32 * k, p.blue() as f32 * k, p.alpha() as f32 * k]
        };
        // The paint alpha as 8 bits (from_float: ×255, rounded half up).
        let a8 = (self.st.alpha * 255.0 + 0.5) as u32;
        let clip = self.st.clip.as_ref().map(|m| m.data().to_vec());
        let covd = cov.data();
        let cov8 = |di: usize| -> u32 {
            let c = covd[di] as u32;
            match &clip {
                Some(cm) => (c * cm[di] as u32 + 255) >> 8,
                None => c,
            }
        };
        // The bilinear result to 8 bits: clamp, scale, round to nearest even (cvtps2dq).
        let store = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round_ties_even() as u8;
        let rows = self.c.pix.pixels_mut().par_chunks_mut(cw as usize).enumerate().skip(y0 as usize).take((y1 - y0) as usize);
        rows.for_each(|(y, line)| {
            let y = y as i64;
            for x in x0..x1 {
                let di = (y * cw + x) as usize;
                if cov8(di) == 0 {
                    continue;
                }
                let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
                let cx = fx.mul_add(isx, fy.mul_add(ikx, itx));
                let cy = fx.mul_add(iky, fy.mul_add(isy, ity));
                let (wx1, wy1) = ((cx + 0.5) - (cx + 0.5).floor(), (cy + 0.5) - (cy + 0.5).floor());
                let (wx, wy) = ([1.0 - wx1, wx1], [1.0 - wy1, wy1]);
                let mut s = [0f32; 4];
                let mut sy_ = cy - 0.5;
                for wyj in wy {
                    let mut sx_ = cx - 0.5;
                    for wxi in wx {
                        let p = px(sx_, sy_);
                        let w = wxi * wyj;
                        for k in 0..4 {
                            s[k] = w.mul_add(p[k], s[k]);
                        }
                        sx_ += 1.0;
                    }
                    sy_ += 1.0;
                }
                // Then Skia's 8-bit stages: the paint alpha (fast div255), source-over (div255_accurate), the
                // coverage lerp (fast div255).
                let div255 = |v: u32| (v + 255) >> 8;
                let div255_accurate = |v: u32| {
                    let v = v + 128;
                    (v + (v >> 8)) >> 8
                };
                let mut sv = [0u32; 4];
                for k in 0..4 {
                    sv[k] = store(s[k]) as u32;
                    if a8 < 255 {
                        sv[k] = div255(sv[k] * a8);
                    }
                }
                let dpx = line[x as usize];
                let dv = [dpx.red() as u32, dpx.green() as u32, dpx.blue() as u32, dpx.alpha() as u32];
                let c8 = cov8(di);
                let blended = if op == BlendMode::SourceOver {
                    std::array::from_fn(|k| sv[k] + div255_accurate(dv[k] * (255 - sv[3])))
                } else if op == BlendMode::Screen {
                    std::array::from_fn(|k| sv[k] + dv[k] - div255_accurate(sv[k] * dv[k]))
                } else {
                    lowp_blend(op, sv, dv)
                };
                let mut o = [0u8; 4];
                for k in 0..4 {
                    let so = blended[k];
                    let v = if c8 < 255 { div255(dv[k] * (255 - c8) + so * c8) } else { so };
                    o[k] = v.min(255) as u8;
                }
                let al = o[3];
                line[x as usize] = PremultipliedColorU8::from_rgba(o[0].min(al), o[1].min(al), o[2].min(al), al).unwrap();
            }
        });
    }

    /// Blend a device-space layer (premultiplied) onto the canvas at (x0, y0) with the current composite op,
    /// global alpha and clip, and an optional coverage mask (canvas-sized), in Skia's integer arithmetic:
    /// the legacy blitter's for source-over, the 8-bit raster pipeline's for the other separable modes.
    fn composite(&mut self, layer: &Pixmap, x0: i64, y0: i64, cov: Option<&Mask>) {
        let op = self.st.op;
        let cw = self.c.pix.width() as usize;
        let (lw, lh) = (layer.width() as usize, layer.height() as usize);
        let alpha = (self.st.alpha * 255.0 + 0.5) as u32;
        let clip = self.st.clip.as_ref().map(|m| m.data());
        let cov = cov.map(|m| m.data());
        let lp = layer.pixels();
        let div255 = |v: u32| (v + 255) >> 8;
        let rows = self.c.pix.pixels_mut().par_chunks_mut(cw).enumerate().skip(y0 as usize).take(lh);
        rows.for_each(|(yy, line)| {
            let y = yy - y0 as usize;
            for x in 0..lw {
                let di = yy * cw + x0 as usize + x;
                let s = lp[y * lw + x];
                let mut c = 255u32;
                if let Some(m) = cov {
                    c = m[di] as u32;
                }
                if let Some(m) = clip {
                    c = div255(c * m[di] as u32);
                }
                if c == 0 {
                    continue;
                }
                let d = line[x0 as usize + x];
                let sv = [s.red() as u32, s.green() as u32, s.blue() as u32, s.alpha() as u32];
                let dv = [d.red() as u32, d.green() as u32, d.blue() as u32, d.alpha() as u32];
                let out: [u32; 4] = if op == BlendMode::SourceOver {
                    // S32A_Blend: the source scaled by alpha (and coverage) as 1–256, then source-over.
                    let scale = |v: u32, a: u32| (v * (a + 1)) >> 8;
                    let mut s2 = sv;
                    let k = if alpha < 255 { alpha } else { 255 };
                    let k = if c < 255 { (k * (c + 1)) >> 8 } else { k };
                    if k < 255 {
                        for v in &mut s2 {
                            *v = scale(*v, k);
                        }
                    }
                    let ds = 256 - s2[3];
                    [s2[0] + ((dv[0] * ds) >> 8), s2[1] + ((dv[1] * ds) >> 8), s2[2] + ((dv[2] * ds) >> 8), s2[3] + ((dv[3] * ds) >> 8)]
                } else {
                    let mut s2 = sv;
                    if alpha < 255 {
                        for v in &mut s2 {
                            *v = div255(*v * alpha);
                        }
                    }
                    let mut o = lowp_blend(op, s2, dv);
                    if c < 255 {
                        for k in 0..4 {
                            o[k] = div255(dv[k] * (255 - c) + o[k] * c);
                        }
                    }
                    o
                };
                let a = out[3].min(255) as u8;
                let ch = |v: u32| (v.min(255) as u8).min(a);
                line[x0 as usize + x] = PremultipliedColorU8::from_rgba(ch(out[0]), ch(out[1]), ch(out[2]), a).unwrap();
            }
        });
    }
    fn fill_rect_paint(&mut self, r: Rect, paint: &Paint) {
        let t = self.st.t;
        let clip = self.st.clip.as_ref();
        if !paint.anti_alias && !t.has_skew() {
            // Skia's non-antialiased rect: each edge rounded to the nearest pixel (SkRect::round), so a pixel is
            // covered when its centre is inside. The shader keeps the transform.
            if let Some(d) = r.transform(t) {
                let rd = |v: f32| (v + 0.5).floor();
                let (l, tp, rt, b) = (rd(d.left()).max(0.0), rd(d.top()).max(0.0), rd(d.right()), rd(d.bottom()));
                if let Some(ir) = Rect::from_ltrb(l, tp, rt.min(self.c.pix.width() as f32), b.min(self.c.pix.height() as f32)) {
                    let mut p = paint.clone();
                    p.shader.transform(t);
                    self.c.pix.fill_rect(ir, &p, Transform::identity(), clip);
                }
            }
            return;
        }
        self.c.pix.fill_rect(r, paint, t, clip);
    }

    // ---------- rects and paths ----------

    pub fn fill_rect(&mut self, x: f64, y: f64, w: f64, h: f64) {
        let Some(r) = norm_rect(x, y, w, h) else { return };
        let path = PathBuilder::from_rect(r);
        self.fill_path_with_shadow(&path);
    }
    pub fn stroke_rect(&mut self, x: f64, y: f64, w: f64, h: f64) {
        let Some(r) = norm_rect(x, y, w, h) else { return };
        let path = PathBuilder::from_rect(r);
        let paint = self.paint_color(self.st.stroke);
        let stroke = self.stroke_style();
        let clip = self.st.clip.clone();
        self.c.pix.stroke_path(&path, &paint, &stroke, self.st.t, clip.as_ref());
    }
    pub fn begin_path(&mut self) {
        self.path = PathBuilder::new();
    }
    pub fn move_to(&mut self, x: f64, y: f64) {
        self.path.move_to(x as f32, y as f32);
    }
    pub fn line_to(&mut self, x: f64, y: f64) {
        if self.path.is_empty() {
            self.path.move_to(x as f32, y as f32);
        } else {
            self.path.line_to(x as f32, y as f32);
        }
    }
    /// A cubic Bézier from the current point (bezierCurveTo).
    pub fn bezier_to(&mut self, c1x: f64, c1y: f64, c2x: f64, c2y: f64, x: f64, y: f64) {
        if self.path.is_empty() {
            self.path.move_to(c1x as f32, c1y as f32);
        }
        self.path.cubic_to(c1x as f32, c1y as f32, c2x as f32, c2y as f32, x as f32, y as f32);
    }
    /// Close the current sub-path (closePath).
    pub fn close_path(&mut self) {
        self.path.close();
    }
    /// A full circle (arc(x, y, r, 0, 2π)): the only arc the effects draw.
    pub fn circle(&mut self, x: f64, y: f64, r: f64) {
        self.path.push_circle(x as f32, y as f32, r as f32);
    }
    /// A full ellipse (ellipse(x, y, rx, ry, 0, 0, 2π)).
    pub fn ellipse(&mut self, x: f64, y: f64, rx: f64, ry: f64) {
        if let Some(r) = Rect::from_xywh((x - rx) as f32, (y - ry) as f32, (2.0 * rx) as f32, (2.0 * ry) as f32) {
            self.path.push_oval(r);
        }
    }
    fn current_path(&self) -> Option<tiny_skia::Path> {
        self.path.clone().finish()
    }
    pub fn fill(&mut self) {
        if let Some(p) = self.current_path() {
            self.fill_path_with_shadow(&p);
        }
    }
    pub fn stroke(&mut self) {
        if let Some(p) = self.current_path() {
            let paint = self.paint_color(self.st.stroke);
            let stroke = self.stroke_style();
            let clip = self.st.clip.clone();
            self.c.pix.stroke_path(&p, &paint, &stroke, self.st.t, clip.as_ref());
        }
    }
    /// Intersect the clip with the current path (anti-aliased, as Chrome's).
    pub fn clip(&mut self) {
        let Some(p) = self.current_path() else { return };
        let (w, h) = (self.c.pix.width(), self.c.pix.height());
        match &mut self.st.clip {
            Some(m) => m.intersect_path(&p, FillRule::Winding, true, self.st.t),
            None => {
                let mut m = Mask::new(w, h).unwrap();
                m.fill_path(&p, FillRule::Winding, true, self.st.t);
                self.st.clip = Some(m);
            }
        }
    }
    fn stroke_style(&self) -> Stroke {
        Stroke { width: self.st.line_width, miter_limit: 10.0, line_cap: self.st.cap, line_join: LineJoin::Miter, dash: None }
    }

    fn fill_path_with_shadow(&mut self, path: &tiny_skia::Path) {
        let clip = self.st.clip.clone();
        if self.st.shadow[3] > 0 && self.st.shadow_blur > 0.0 {
            self.draw_shadow(|pm, t| {
                let mut p = Paint::default();
                p.set_color_rgba8(255, 255, 255, 255);
                p.anti_alias = true;
                pm.fill_path(path, &p, FillRule::Winding, t, None);
            });
        }
        let paint = self.fill_paint();
        self.c.pix.fill_path(path, &paint, FillRule::Winding, self.st.t, clip.as_ref());
    }

    /// Blink's shadow: the shape's coverage blurred (sigma = shadowBlur / 2) in the shadow colour, drawn first.
    fn draw_shadow(&mut self, draw: impl Fn(&mut Pixmap, Transform)) {
        let (w, h) = (self.c.pix.width(), self.c.pix.height());
        let mut m = Pixmap::new(w, h).unwrap();
        draw(&mut m, self.st.t);
        let mut a: Vec<f32> = m.pixels().iter().map(|p| p.alpha() as f32 / 255.0).collect();
        gaussian(&mut a, w as usize, h as usize, self.st.shadow_blur / 2.0);
        let s = self.st.shadow;
        let mut layer = Pixmap::new(w, h).unwrap();
        for (i, px) in layer.pixels_mut().iter_mut().enumerate() {
            let cov = (a[i] * s[3] as f32 / 255.0).clamp(0.0, 1.0);
            let al = (cov * 255.0 + 0.5) as u8;
            *px = premul(s[0], s[1], s[2], al);
        }
        let paint = tiny_skia::PixmapPaint { opacity: self.st.alpha, blend_mode: self.st.op, quality: FilterQuality::Nearest };
        let clip = self.st.clip.clone();
        self.c.pix.draw_pixmap(0, 0, layer.as_ref(), &paint, Transform::identity(), clip.as_ref());
    }

    // ---------- text ----------

    pub fn measure_text(&self, s: &str) -> f64 {
        fonts::measure(&self.st.font, s)
    }
    pub fn fill_text(&mut self, s: &str, x: f64, y: f64) {
        let font = self.st.font.clone();
        let Some(laid) = fonts::layout_spaced(&font, s, self.st.letter_spacing) else { return };
        let ox = match self.st.align {
            Align::Left => x,
            Align::Center => x - laid.width / 2.0,
            Align::Right => x - laid.width,
        };
        let oy = match self.st.baseline {
            Baseline::Alphabetic => y,
            Baseline::Top => y + laid.ascent,
            Baseline::Middle => y + (laid.ascent - laid.descent) / 2.0,
        };
        let Some(path) = laid.path.and_then(|p| p.transform(Transform::from_translate(ox as f32, oy as f32))) else { return };
        if self.st.shadow[3] > 0 && self.st.shadow_blur > 0.0 {
            self.draw_shadow(|pm, t| {
                let mut p = Paint::default();
                p.set_color_rgba8(255, 255, 255, 255);
                p.anti_alias = true;
                pm.fill_path(&path, &p, FillRule::Winding, t, None);
            });
        }
        // Glyph coverage boosted (coverage^(1/1.6)), approximating the weight of Chrome's Windows text: plain
        // area coverage reads lighter. Tuned on the parity tests; hinting is not reproduced.
        let (w, h) = (self.c.pix.width(), self.c.pix.height());
        // Only the text's box (with a pixel of anti-aliasing round it) is touched: outside it the coverage is 0,
        // so the gamma, the clip and the fill change nothing there, and a label costs its own size, not the frame's.
        let Some(b) = path.clone().transform(self.st.t).map(|p| p.bounds()) else { return };
        let (x0, y0) = ((b.left().floor() as i64 - 2).max(0) as u32, (b.top().floor() as i64 - 2).max(0) as u32);
        let (x1, y1) = ((b.right().ceil() as i64 + 2).min(w as i64).max(0) as u32, (b.bottom().ceil() as i64 + 2).min(h as i64).max(0) as u32);
        if x1 <= x0 || y1 <= y0 {
            return;
        }
        // A blank mask the canvas' size, kept per thread: only the box is drawn in, and it is blanked again after.
        let mut m = TEXT_MASK.with(|s| s.borrow_mut().take()).filter(|m| m.width() == w && m.height() == h).unwrap_or_else(|| Mask::new(w, h).unwrap());
        m.fill_path(&path, FillRule::Winding, true, self.st.t);
        let lut = text_lut();
        let clip = self.st.clip.as_ref().map(|c| c.data());
        let data = m.data_mut();
        for y in y0..y1 {
            let row = (y * w) as usize;
            for i in row + x0 as usize..row + x1 as usize {
                let mut v = lut[data[i] as usize];
                if let Some(c) = clip {
                    v = ((v as u32 * c[i] as u32 + 127) / 255) as u8;
                }
                data[i] = v;
            }
        }
        let mut paint = self.fill_paint();
        paint.anti_alias = false;
        self.c.pix.fill_rect(Rect::from_xywh(x0 as f32, y0 as f32, (x1 - x0) as f32, (y1 - y0) as f32).unwrap(), &paint, Transform::identity(), Some(&m));
        let data = m.data_mut();
        for y in y0..y1 {
            let row = (y * w) as usize;
            data[row + x0 as usize..row + x1 as usize].fill(0);
        }
        TEXT_MASK.with(|s| *s.borrow_mut() = Some(m));
    }
}

const TEXT_GAMMA: f32 = 1.6;

thread_local! {
    /// fill_text's scratch mask (all zero between uses).
    static TEXT_MASK: std::cell::RefCell<Option<Mask>> = const { std::cell::RefCell::new(None) };
}

/// Coverage to drawn alpha for text (`TEXT_GAMMA`), made once.
fn text_lut() -> &'static [u8; 256] {
    static L: std::sync::OnceLock<[u8; 256]> = std::sync::OnceLock::new();
    L.get_or_init(|| std::array::from_fn(|v| ((v as f32 / 255.0).powf(1.0 / TEXT_GAMMA) * 255.0 + 0.5) as u8))
}

fn norm_rect(x: f64, y: f64, w: f64, h: f64) -> Option<Rect> {
    let (x, w) = if w < 0.0 { (x + w, -w) } else { (x, w) };
    let (y, h) = if h < 0.0 { (y + h, -h) } else { (y, h) };
    Rect::from_xywh(x as f32, y as f32, w as f32, h as f32)
}

/// The composite ops Skia runs in its 8-bit ("lowp") pipeline, which `composite` reproduces.
fn lowp_mode(op: BlendMode) -> bool {
    matches!(
        op,
        BlendMode::SourceOver
            | BlendMode::Multiply
            | BlendMode::Screen
            | BlendMode::Difference
            | BlendMode::Exclusion
            | BlendMode::Plus
            | BlendMode::HardLight
            | BlendMode::Overlay
            | BlendMode::Darken
            | BlendMode::Lighten
    )
}

/// Skia's lowp blend formulas on premultiplied 0–255 channels ([r, g, b, a]); u16 arithmetic, div255 as
/// (v + 255) >> 8. The first group applies the same rule to alpha; the rest use source-over for alpha.
fn lowp_blend(op: BlendMode, s: [u32; 4], d: [u32; 4]) -> [u32; 4] {
    let div255 = |v: u32| ((v & 0xffff) + 255) >> 8;
    let (sa, da) = (s[3], d[3]);
    let inv = |v: u32| 255 - v;
    let ch = |s: u32, d: u32, sa: u32, da: u32| -> u32 {
        let w = |v: u32| v & 0xffff;
        match op {
            BlendMode::Multiply => div255(w(s * inv(da) + d * inv(sa) + s * d)),
            BlendMode::Screen => s + d - div255(s * d),
            BlendMode::Plus => (s + d).min(255),
            BlendMode::Difference => s + d - 2 * div255((s * da).min(d * sa)),
            BlendMode::Exclusion => s + d - 2 * div255(s * d),
            BlendMode::Darken => s + d - div255((s * da).max(d * sa)),
            BlendMode::Lighten => s + d - div255((s * da).min(d * sa)),
            BlendMode::HardLight => {
                let x = if 2 * s <= sa { 2 * s * d } else { w((sa * da).wrapping_sub(2 * (sa - s) * (da - d))) };
                div255(w(s * inv(da) + d * inv(sa) + x))
            }
            BlendMode::Overlay => {
                let x = if 2 * d <= da { 2 * s * d } else { w((sa * da).wrapping_sub(2 * (sa - s) * (da - d))) };
                div255(w(s * inv(da) + d * inv(sa) + x))
            }
            _ => s + div255(d * inv(sa)),
        }
    };
    let same_alpha = matches!(op, BlendMode::Multiply | BlendMode::Screen | BlendMode::Plus);
    let a = if same_alpha { ch(sa, da, sa, da) } else { sa + div255(da * inv(sa)) };
    [ch(s[0], d[0], sa, da), ch(s[1], d[1], sa, da), ch(s[2], d[2], sa, da), a]
}

/// Skia's legacy bilinear sampler (SkBitmapProcState): the inverse matrix in f32, 32.32 fixed-point stepping
/// along each row from its first pixel, 4-bit weights, truncation, clamped edges, premultiplied pixels. It
/// reproduces Chrome's canvas downscales bit for bit (tests/canvas.rs). Returns the device rect [x0,x1)×[y0,y1).
pub fn legacy_sample(src: &Pixmap, m: Transform, x0: i64, y0: i64, x1: i64, y1: i64) -> Option<Pixmap> {
    // Invert in double, store as float (SkMatrix::invert).
    let (a, b, c, d, e, f) = (m.sx as f64, m.ky as f64, m.kx as f64, m.sy as f64, m.tx as f64, m.ty as f64);
    let det = a * d - b * c;
    if det == 0.0 || !det.is_finite() {
        return None;
    }
    let inv = |v: f64| v as f32;
    let (isx, iky, ikx, isy) = (inv(d / det), inv(-b / det), inv(-c / det), inv(a / det));
    let itx = inv((c * f - d * e) / det);
    let ity = inv((b * e - a * f) / det);
    let (w, h) = ((x1 - x0) as u32, (y1 - y0) as u32);
    let mut out = Pixmap::new(w, h)?;
    let sp = src.pixels();
    let sw = src.width() as usize;
    let (maxx, maxy) = (src.width() as i64 - 1, src.height() as i64 - 1);
    let frac = |v: f32| (v as f64 * 4294967296.0) as i64;
    let half = 0x8000i64 << 16;
    let (dx, dy) = (frac(isx), frac(iky));
    out.pixels_mut().par_chunks_mut(w as usize).enumerate().for_each(|(row, line)| {
        let y = y0 + row as i64;
        let (px, py) = (x0 as f32 + 0.5, y as f32 + 0.5);
        let ptx = px * isx + (py * ikx + itx);
        let pty = px * iky + (py * isy + ity);
        let (mut fx, mut fy) = (frac(ptx) - half, frac(pty) - half);
        for x in 0..w as usize {
            let (gx, gy) = (fx >> 16, fy >> 16);
            let (xa, xb) = ((gx >> 16).clamp(0, maxx) as usize, ((gx + 0x10000) >> 16).clamp(0, maxx) as usize);
            let (ya, yb) = ((gy >> 16).clamp(0, maxy) as usize, ((gy + 0x10000) >> 16).clamp(0, maxy) as usize);
            let (wx, wy) = (((gx >> 12) & 0xF) as u32, ((gy >> 12) & 0xF) as u32);
            let (p00, p01, p10, p11) = (sp[ya * sw + xa], sp[ya * sw + xb], sp[yb * sw + xa], sp[yb * sw + xb]);
            let (w00, w01, w10, w11) = ((16 - wx) * (16 - wy), wx * (16 - wy), (16 - wx) * wy, wx * wy);
            let mix = |a: u8, b: u8, c: u8, d: u8| ((a as u32 * w00 + b as u32 * w01 + c as u32 * w10 + d as u32 * w11) >> 8) as u8;
            let al = mix(p00.alpha(), p01.alpha(), p10.alpha(), p11.alpha());
            let r = mix(p00.red(), p01.red(), p10.red(), p11.red()).min(al);
            let g = mix(p00.green(), p01.green(), p10.green(), p11.green()).min(al);
            let bl = mix(p00.blue(), p01.blue(), p10.blue(), p11.blue()).min(al);
            line[x] = PremultipliedColorU8::from_rgba(r, g, bl, al).unwrap();
            fx += dx;
            fy += dy;
        }
    });
    Some(out)
}
/// In-place gaussian blur of a coverage plane (three box passes, as Skia approximates large sigmas).
fn gaussian(a: &mut [f32], w: usize, h: usize, sigma: f32) {
    if sigma <= 0.0 {
        return;
    }
    // Box sizes for three passes approximating a gaussian (W3C filter effects).
    let d = ((sigma * 3.0 * (2.0 * std::f32::consts::PI).sqrt() / 4.0) + 0.5).floor().max(1.0) as usize;
    let r = d / 2;
    let mut tmp = vec![0f32; a.len()];
    for _ in 0..3 {
        for y in 0..h {
            box_line(&a[y * w..(y + 1) * w], &mut tmp[y * w..(y + 1) * w], r);
        }
        let mut col = vec![0f32; h];
        let mut out = vec![0f32; h];
        for x in 0..w {
            for y in 0..h {
                col[y] = tmp[y * w + x];
            }
            box_line(&col, &mut out, r);
            for y in 0..h {
                a[y * w + x] = out[y];
            }
        }
    }
}
fn box_line(inp: &[f32], out: &mut [f32], r: usize) {
    let n = inp.len() as i64;
    let r = r as i64;
    let at = |i: i64| if i < 0 || i >= n { 0.0 } else { inp[i as usize] };
    let mut sum: f32 = (-r..=r).map(at).sum();
    let k = 1.0 / (2 * r + 1) as f32;
    for i in 0..n {
        out[i as usize] = sum * k;
        sum += at(i + r + 1) - at(i - r);
    }
}

/// A CSS colour: #rgb, #rrggbb, rgb(), rgba(), hsl(), or a few names. Alpha in 0–255.
pub fn parse_color(s: &str) -> Option<[u8; 4]> {
    let s = s.trim().to_ascii_lowercase();
    if let Some(h) = s.strip_prefix('#') {
        let v: Vec<u8> = h.chars().map(|c| c.to_digit(16).map(|d| d as u8)).collect::<Option<_>>()?;
        return match v.len() {
            3 => Some([v[0] * 17, v[1] * 17, v[2] * 17, 255]),
            4 => Some([v[0] * 17, v[1] * 17, v[2] * 17, v[3] * 17]),
            6 => Some([v[0] * 16 + v[1], v[2] * 16 + v[3], v[4] * 16 + v[5], 255]),
            8 => Some([v[0] * 16 + v[1], v[2] * 16 + v[3], v[4] * 16 + v[5], v[6] * 16 + v[7]]),
            _ => None,
        };
    }
    let args = |name: &str| -> Option<Vec<String>> {
        let inner = s.strip_prefix(name)?.trim().strip_prefix('(')?.strip_suffix(')')?;
        Some(inner.split([',', ' ', '/']).map(str::trim).filter(|x| !x.is_empty()).map(String::from).collect())
    };
    let alpha = |v: Option<&String>| -> u8 {
        match v {
            None => 255,
            Some(a) if a.ends_with('%') => (a.trim_end_matches('%').parse::<f64>().unwrap_or(100.0) / 100.0 * 255.0).round().clamp(0.0, 255.0) as u8,
            Some(a) => (a.parse::<f64>().unwrap_or(1.0) * 255.0).round().clamp(0.0, 255.0) as u8,
        }
    };
    for name in ["rgba", "rgb"] {
        if let Some(a) = args(name) {
            if a.len() < 3 {
                return None;
            }
            let c = |x: &String| -> u8 {
                if let Some(p) = x.strip_suffix('%') {
                    (p.parse::<f64>().unwrap_or(0.0) * 2.55).round().clamp(0.0, 255.0) as u8
                } else {
                    x.parse::<f64>().unwrap_or(0.0).round().clamp(0.0, 255.0) as u8
                }
            };
            return Some([c(&a[0]), c(&a[1]), c(&a[2]), alpha(a.get(3))]);
        }
    }
    for name in ["hsla", "hsl"] {
        if let Some(a) = args(name) {
            if a.len() < 3 {
                return None;
            }
            let h = a[0].trim_end_matches("deg").parse::<f64>().unwrap_or(0.0);
            let sat = a[1].trim_end_matches('%').parse::<f64>().unwrap_or(0.0) / 100.0;
            let l = a[2].trim_end_matches('%').parse::<f64>().unwrap_or(0.0) / 100.0;
            let [r, g, b] = hsl_to_rgb(h, sat, l);
            return Some([r, g, b, alpha(a.get(3))]);
        }
    }
    match s.as_str() {
        "white" => Some([255, 255, 255, 255]),
        "black" => Some([0, 0, 0, 255]),
        "transparent" => Some([0, 0, 0, 0]),
        _ => None,
    }
}

/// CSS hsl() to 8-bit RGB, rounded as Blink does.
pub fn hsl_to_rgb(h: f64, s: f64, l: f64) -> [u8; 3] {
    let s = s.clamp(0.0, 1.0);
    let l = l.clamp(0.0, 1.0);
    let h = ((h % 360.0) + 360.0) % 360.0 / 60.0;
    let t2 = if l <= 0.5 { l * (s + 1.0) } else { l + s - l * s };
    let t1 = l * 2.0 - t2;
    let f = |mut hue: f64| -> f64 {
        if hue < 0.0 {
            hue += 6.0;
        }
        if hue >= 6.0 {
            hue -= 6.0;
        }
        if hue < 1.0 {
            (t2 - t1) * hue + t1
        } else if hue < 3.0 {
            t2
        } else if hue < 4.0 {
            (t2 - t1) * (4.0 - hue) + t1
        } else {
            t1
        }
    };
    let c = |v: f64| (v * 255.0).round().clamp(0.0, 255.0) as u8;
    [c(f(h + 2.0)), c(f(h)), c(f(h - 2.0))]
}

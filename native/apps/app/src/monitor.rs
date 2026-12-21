//! The monitor: the comp at the playhead, rendered on a background thread (only the newest request is rendered;
//! older ones are dropped), shown fitted over the comp's background. While playing, the player's frames come in
//! through `show_frame`.

use crate::{Action, Snap};
use crate::theme::T;
use control::Control;
use eframe::egui::{self, Color32, ColorImage, Rect, TextureHandle, TextureOptions, pos2, vec2};
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

#[derive(Clone, Debug, PartialEq)]
struct Key {
    rev: u64,
    comp: String,
    frame: f64,
    long: f64,
    /// Counts up while a live source plays into a still playhead, so each render is a new request.
    tick: u64,
    /// A trim being previewed (its edit), empty for the document itself.
    peek: String,
}

struct Req {
    key: Key,
    project: Value,
}

struct Done {
    key: Key,
    result: Result<engine::Frame, String>,
    ms: f64,
}

pub struct Monitor {
    tx: Sender<Req>,
    rx: Receiver<Done>,
    tex: Option<TextureHandle>,
    shown: Option<Key>,
    pending: Option<Key>,
    error: Option<String>,
    long: f64,
    ms: f64,
    tick: u64,
    /// Keep each new picture for 	ake_fresh (while Spout sends).
    pub keep: bool,
    fresh: Option<engine::Frame>,
    /// The picture shown, for picking colours.
    last: Option<engine::Frame>,
    /// View: zoom over the fitted size (1 fits) and the picture's offset from the centre, in points.
    zoom: f32,
    pan: egui::Vec2,
    /// Where the monitor was last drawn (for the control API).
    area: Rect,
    /// The Fit handles show over the selected clip, and a handle drag in progress.
    pub gizmo: bool,
    gdrag: Option<crate::gizmo::Drag>,
    /// A drag of the mask being placed (maskgizmo).
    mdrag: Option<crate::maskgizmo::Drag>,
    /// Where the picture was last drawn.
    pic: Rect,
    /// The preview size chosen: None fits the monitor; Some(0) is the comp's full size; else a long side.
    pub cap: Option<f64>,
    /// A clip being trimmed: this frame of this project (the edit applied) is shown instead of the playhead's, so
    /// the edge being dragged can be seen (as an editor's trim view does). Keyed by the edit.
    pub preview: Option<(Value, f64, String)>,
    /// Before: the frame with every effect off (while paused), to compare with the look.
    pub before: bool,
    /// The guide drawn over the picture (one of `GUIDES`' keys; empty: none).
    pub guides: String,
}

/// The guides: (key, name). Thirds, a centre cross, safe areas, and crops for covers and social formats.
pub const GUIDES: [(&str, &str); 8] = [("", "None"), ("thirds", "Thirds"), ("centre", "Centre"), ("safe", "Safe areas"), ("1:1", "Square 1:1"), ("4:5", "Portrait 4:5"), ("9:16", "Vertical 9:16"), ("16:9", "Wide 16:9")];

/// The largest rectangle of a shape (width over height) centred in another.
pub fn crop_rect(pic: Rect, ratio: f32) -> Rect {
    let (w, h) = (pic.width(), pic.height());
    let size = if w / h.max(1e-6) > ratio { vec2(h * ratio, h) } else { vec2(w, w / ratio.max(1e-6)) };
    Rect::from_center_size(pic.center(), size)
}

/// A project with every effect switched off: each clip's chain, each track's insert, the final chain and the
/// chains inside graphs. Sources, base mixes, fits and blends stay.
pub fn without_effects(project: &Value) -> Value {
    fn walk(v: &mut Value) {
        match v {
            Value::Object(o) => {
                for (k, x) in o.iter_mut() {
                    if (k == "chain" || k == "finalChain") && x.is_array() {
                        for fx in x.as_array_mut().into_iter().flatten() {
                            if fx.is_object() {
                                fx["on"] = json!(false);
                            }
                        }
                    } else {
                        walk(x);
                    }
                }
            }
            Value::Array(a) => a.iter_mut().for_each(walk),
            _ => {}
        }
    }
    let mut p = project.clone();
    walk(&mut p);
    p
}

fn draw_guides(p: &egui::Painter, pic: Rect, guide: &str) {
    let line = egui::Stroke::new(1.0, Color32::from_white_alpha(150));
    let shade = egui::Stroke::new(1.0, Color32::from_black_alpha(150));
    let both = |a: egui::Pos2, b: egui::Pos2| {
        p.line_segment([a + vec2(1.0, 1.0), b + vec2(1.0, 1.0)], shade);
        p.line_segment([a, b], line);
    };
    let frame = |r: Rect| {
        p.rect_stroke(r.translate(vec2(1.0, 1.0)), 0.0, shade, egui::StrokeKind::Inside);
        p.rect_stroke(r, 0.0, line, egui::StrokeKind::Inside);
    };
    match guide {
        "thirds" => {
            for i in 1..3 {
                let (x, y) = (pic.left() + pic.width() * i as f32 / 3.0, pic.top() + pic.height() * i as f32 / 3.0);
                both(pos2(x, pic.top()), pos2(x, pic.bottom()));
                both(pos2(pic.left(), y), pos2(pic.right(), y));
            }
        }
        "centre" => {
            let c = pic.center();
            both(pos2(c.x, pic.top()), pos2(c.x, pic.bottom()));
            both(pos2(pic.left(), c.y), pos2(pic.right(), c.y));
        }
        "safe" => {
            frame(Rect::from_center_size(pic.center(), pic.size() * 0.9));
            frame(Rect::from_center_size(pic.center(), pic.size() * 0.8));
        }
        g => {
            let Some((a, b)) = g.split_once(':').and_then(|(a, b)| Some((a.parse::<f32>().ok()?, b.parse::<f32>().ok()?))) else { return };
            if a <= 0.0 || b <= 0.0 {
                return;
            }
            // A crop: what falls outside it is dimmed.
            let r = crop_rect(pic, a / b);
            let dim = Color32::from_black_alpha(140);
            p.rect_filled(Rect::from_min_max(pic.min, pos2(pic.right(), r.top())), 0.0, dim);
            p.rect_filled(Rect::from_min_max(pos2(pic.left(), r.bottom()), pic.max), 0.0, dim);
            p.rect_filled(Rect::from_min_max(pos2(pic.left(), r.top()), pos2(r.left(), r.bottom())), 0.0, dim);
            p.rect_filled(Rect::from_min_max(pos2(r.right(), r.top()), pos2(pic.right(), r.bottom())), 0.0, dim);
            frame(r);
        }
    }
}

/// A setting waiting for a click on the monitor: a colour (from the picture shown) or a point (0-1 across and down).
/// Each of `sets` is the args of a `name` command, the value going at `slot` (a point's second set takes y).
#[derive(Clone, Debug)]
pub struct Pick {
    pub color: bool,
    pub label: String,
    pub name: String,
    pub slot: String,
    pub sets: Vec<Value>,
}

impl Monitor {
    pub fn new(ctl: Arc<Control>, ctx: &egui::Context) -> Monitor {
        let (tx, jobs) = channel::<Req>();
        let (done, rx) = channel::<Done>();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            while let Ok(mut req) = jobs.recv() {
                while let Ok(newer) = jobs.try_recv() {
                    req = newer;
                }
                let t = std::time::Instant::now();
                // The monitor shows the masks whose Show mask is ticked; nothing else that renders does.
                engine::mask::view(&mut req.project);
                let result = serde_json::from_value::<model::Project>(req.project).map_err(|e| e.to_string()).and_then(|p| ctl.render(&p, &req.key.comp, req.key.frame, req.key.long));
                if done.send(Done { key: req.key, result, ms: t.elapsed().as_secs_f64() * 1000.0 }).is_err() {
                    return;
                }
                ctx.request_repaint();
            }
        });
        Monitor { tx, rx, tex: None, shown: None, pending: None, error: None, long: 960.0, ms: 0.0, tick: 0, keep: false, fresh: None, last: None, zoom: 1.0, pan: egui::Vec2::ZERO, area: Rect::NOTHING, gizmo: false, gdrag: None, mdrag: None, pic: Rect::NOTHING, cap: None, preview: None, before: false, guides: String::new() }
    }

    /// The picture shown last (for bug reports).
    pub fn last_frame(&self) -> Option<&engine::Frame> {
        self.last.as_ref()
    }

    /// The long side previews render at (the monitor's size in pixels, at most the comp's, in steps of 64).
    pub fn preview_size(&self) -> f64 {
        self.long
    }

    fn upload(&mut self, ctx: &egui::Context, img: &engine::Frame) {
        let ci = ColorImage::from_rgba_unmultiplied([img.width, img.height], &img.data);
        match &mut self.tex {
            Some(t) => t.set(ci, TextureOptions::LINEAR),
            None => self.tex = Some(ctx.load_texture("monitor", ci, TextureOptions::LINEAR)),
        }
    }

    /// Ask for the frame the document is on (when it isn't already shown or on its way).
    /// With live (a camera or the audio input feeds the picture), a new render follows each one done.
    pub fn request(&mut self, ctx: &egui::Context, _ctl: &Control, s: &Snap, avail: egui::Vec2, live: bool) {
        while let Ok(d) = self.rx.try_recv() {
            if self.pending.as_ref() == Some(&d.key) {
                self.pending = None;
            }
            match d.result {
                Ok(img) => {
                    self.upload(ctx, &img);
                    if self.keep {
                        self.fresh = Some(img.clone());
                    }
                    self.last = Some(img);
                    self.shown = Some(d.key);
                    self.error = None;
                    self.ms = d.ms;
                }
                Err(e) => {
                    self.error = Some(e);
                    self.shown = Some(d.key);
                }
            }
        }
        let comp_long = s.comp["longSide"].as_f64().unwrap_or(1024.0);
        // Zoomed in, previews render bigger (up to the comp's size), so they stay sharp.
        let px = (avail.x.max(avail.y) * ctx.pixels_per_point() * self.zoom) as f64;
        self.long = match self.cap {
            None => ((px / 64.0).ceil() * 64.0).clamp(128.0, comp_long.max(128.0)),
            Some(c) if c <= 0.0 => comp_long,
            Some(c) => c.min(comp_long),
        };
        if live && self.pending.is_none() {
            self.tick += 1;
            ctx.request_repaint_after(std::time::Duration::from_millis(15));
        }
        let comp = s.comp["id"].as_str().unwrap_or("").to_string();
        let (frame, peek) = match &self.preview {
            Some((_, f, edit)) => (*f, edit.clone()),
            None => (s.frame, if self.before { "before".to_string() } else { String::new() }),
        };
        let key = Key { rev: s.rev, comp, frame, long: self.long, tick: self.tick, peek };
        if self.shown.as_ref() != Some(&key) && self.pending.as_ref() != Some(&key) {
            self.pending = Some(key.clone());
            let project = match &self.preview {
                Some(p) => p.0.clone(),
                None if self.before => without_effects(&s.project),
                None => s.project.clone(),
            };
            let _ = self.tx.send(Req { key, project });
        }
    }

    /// A frame from the player.
    pub fn show_frame(&mut self, ctx: &egui::Context, img: engine::Frame, rev: u64, frame: f64) {
        self.upload(ctx, &img);
        if self.keep {
            self.fresh = Some(img.clone());
        }
        self.last = Some(img);
        self.shown = Some(Key { rev, comp: String::new(), frame, long: self.long, tick: self.tick, peek: String::new() });
        self.error = None;
    }

    /// Picking: a crosshair over the picture; a click sets the setting (one undo step) and ends it.
    fn picking(&self, ui: &mut egui::Ui, rect: Rect, p: &Pick, actions: &mut Vec<Action>) {
        let r = ui.interact(rect, ui.scope_id().with("monitor-pick"), egui::Sense::click());
        let r = r.on_hover_cursor(egui::CursorIcon::Crosshair);
        let painter = ui.painter_at(rect);
        painter.rect_stroke(rect, 0.0, egui::Stroke::new(2.0, T.accent), egui::StrokeKind::Inside);
        let Some(at) = r.hover_pos() else { return };
        let (u, v) = (((at.x - rect.min.x) / rect.width()).clamp(0.0, 1.0) as f64, ((at.y - rect.min.y) / rect.height()).clamp(0.0, 1.0) as f64);
        let colour = self.last.as_ref().map(|img| sample(img, u, v));
        // What a click would set, shown by the pointer.
        let tip = match (&colour, p.color) {
            (Some(c), true) => {
                let (r8, g8, b8) = (u8::from_str_radix(&c[1..3], 16).unwrap_or(0), u8::from_str_radix(&c[3..5], 16).unwrap_or(0), u8::from_str_radix(&c[5..7], 16).unwrap_or(0));
                painter.rect_filled(Rect::from_min_size(at + vec2(14.0, 14.0), vec2(22.0, 22.0)), 3.0, Color32::from_rgb(r8, g8, b8));
                c.clone()
            }
            _ => format!("{u:.3}, {v:.3}"),
        };
        painter.text(at + vec2(40.0, 18.0), egui::Align2::LEFT_CENTER, format!("{} {tip}", p.label), egui::FontId::proportional(12.0), T.text);
        if r.clicked() {
            self.pick_at(p, u, v, actions);
        }
    }

    /// Set a picked setting from (u, v) on the picture shown (one undo step), and end the pick.
    pub fn pick_at(&self, p: &Pick, u: f64, v: f64, actions: &mut Vec<Action>) {
        let values = if p.color { self.last.as_ref().map(|img| vec![json!(sample(img, u, v))]).unwrap_or_default() } else { vec![engine::params::num_value(round3(u)), engine::params::num_value(round3(v))] };
        let key = format!("pick:{}:{}", p.name, p.slot);
        for (set, val) in p.sets.iter().zip(values) {
            let mut args = set.clone();
            match args.pointer_mut(&p.slot) {
                Some(slot) => *slot = val,
                None => args["value"] = val,
            }
            actions.push(Action::Merged(p.name.clone(), args, key.clone()));
        }
        actions.push(Action::EndMerge);
        actions.push(Action::Pick(None));
    }

    /// The view, for the control API: `{rect: [x0, y0, x1, y1], zoom, pan: [x, y]}`.
    pub fn view(&self) -> serde_json::Value {
        json!({ "rect": [self.area.left(), self.area.top(), self.area.right(), self.area.bottom()], "picture": [self.pic.left(), self.pic.top(), self.pic.right(), self.pic.bottom()], "zoom": self.zoom, "pan": [self.pan.x, self.pan.y], "handles": self.gizmo, "preview": self.cap,
            // The frame on screen, and whether it is a trim's edge (not the playhead's).
            "shown": self.shown.as_ref().map(|k| k.frame), "trimming": self.shown.as_ref().is_some_and(|k| !k.peek.is_empty() && k.peek != "before"),
            "before": self.before, "guides": self.guides })
    }

    /// The newest picture since the last call (only while keep is set).
    pub fn take_fresh(&mut self) -> Option<engine::Frame> {
        self.fresh.take()
    }

    /// The picture shown (for the output window).
    pub fn texture(&self) -> Option<TextureHandle> {
        self.tex.clone()
    }

    /// The monitor's menu (its View button and a right-click).
    fn menu(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        if ui.selectable_label(self.before, "Before: effects off  \\").on_hover_text("Show this frame with every effect off, to compare with the look (while paused; playback always shows the look)").clicked() {
            self.before = !self.before;
            ui.close();
        }
        ui.menu_button("Guides", |ui| {
            for (key, name) in GUIDES {
                if ui.selectable_label(self.guides == key, name).clicked() {
                    self.guides = key.to_string();
                    ui.close();
                }
            }
        });
        if ui.button("Monitor alone  `").on_hover_text("Hide the rack, the bin and the timeline so the monitor fills the window (` again brings them back)").clicked() {
            actions.push(Action::MonitorOnly(None));
            ui.close();
        }
        if ui.button("Fit the picture").on_hover_text("Back to the whole picture (also a double-click)").clicked() {
            self.zoom = 1.0;
            self.pan = egui::Vec2::ZERO;
            ui.close();
        }
        ui.separator();
        if ui.button("Copy picture").on_hover_text("This frame at the comp's full size, on the clipboard: paste it into a chat, a design tool or a document").clicked() {
            actions.push(Action::CopyFrame);
            ui.close();
        }
    }

    pub fn show(&mut self, ui: &mut egui::Ui, s: &Snap, pick: Option<&Pick>, actions: &mut Vec<Action>) {
        let area = ui.available_rect_before_wrap();
        self.area = area;
        let painter = ui.painter_at(area);
        painter.rect_filled(area, 0.0, T.bg);
        let Some(tex) = &self.tex else {
            painter.text(area.center(), egui::Align2::CENTER_CENTER, "rendering…", egui::FontId::proportional(14.0), T.dim);
            return;
        };
        let size = tex.size_vec2();
        let scale = ((area.width() - 16.0) / size.x).min((area.height() - 16.0) / size.y).max(0.01);
        // Wheel zooms at the pointer, middle-drag pans, double-click fits again.
        let view = ui.interact(area, ui.scope_id().with("monitor-view"), egui::Sense::click_and_drag());
        if let Some(p) = ui.input(|i| i.pointer.hover_pos()).filter(|p| area.contains(*p)) {
            let wheel = ui.input(|i| i.smooth_scroll_delta.y);
            if wheel != 0.0 {
                let z = (self.zoom * (wheel * 0.003).exp()).clamp(1.0, 16.0);
                let at = p - area.center();
                self.pan = at - (at - self.pan) * (z / self.zoom);
                self.zoom = z;
                if z <= 1.0 {
                    self.pan = egui::Vec2::ZERO;
                }
            }
        }
        if view.dragged_by(egui::PointerButton::Middle) && self.zoom > 1.0 {
            self.pan += view.drag_delta();
        }
        if view.double_clicked() {
            self.zoom = 1.0;
            self.pan = egui::Vec2::ZERO;
        }
        let rect = Rect::from_center_size(area.center() + self.pan, size * scale * self.zoom);
        self.pic = rect;
        let painter = painter.with_clip_rect(area);
        match s.comp["background"].as_str() {
            Some("white") => {
                painter.rect_filled(rect, 0.0, Color32::WHITE);
            }
            Some("black") => {
                painter.rect_filled(rect, 0.0, Color32::BLACK);
            }
            _ => checker(&painter, rect),
        }
        painter.image(tex.id(), rect, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
        draw_guides(&painter, rect, &self.guides);
        if self.before && !s.playing && self.preview.is_none() {
            painter.text(area.left_top() + vec2(8.0, 8.0), egui::Align2::LEFT_TOP, "BEFORE: effects off  (\\ goes back)", egui::FontId::proportional(12.0), T.warn);
        }
        view.context_menu(|ui| self.menu(ui, actions));
        if let Some(p) = pick {
            self.picking(ui, rect, p, actions);
        } else if !s.playing {
            // A mask being placed takes the monitor (Esc ends it); otherwise the Fit handles, when on.
            let masked = crate::rack::mask_edit(ui.ctx()).is_some_and(|fid| {
                if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    crate::rack::set_mask_edit(ui.ctx(), None);
                    return false;
                }
                crate::maskgizmo::show(ui, rect, s, &fid, &mut self.mdrag, actions)
            });
            if !masked && self.gizmo {
                crate::gizmo::show(ui, rect, s, &mut self.gdrag, actions);
            }
        }
        // The preview size, top right (what previews and playback render at).
        let vb = Rect::from_min_size(pos2(area.right() - 268.0, area.top() + 6.0), vec2(48.0, 20.0));
        ui.scope_builder(egui::UiBuilder::new().max_rect(vb), |ui| {
            ui.menu_button("View", |ui| self.menu(ui, actions)).response.on_hover_text("Before / after, guides, the monitor alone, and copying the picture (also on a right-click of the monitor)");
        });
        let cb = Rect::from_min_size(pos2(area.right() - 214.0, area.top() + 6.0), vec2(134.0, 20.0));
        let mut cap = self.cap;
        let name = |c: Option<f64>| match c {
            None => "preview: fit".to_string(),
            Some(x) if x <= 0.0 => "preview: full".to_string(),
            Some(x) => format!("preview: {x:.0}"),
        };
        ui.put(cb, |ui: &mut egui::Ui| {
            egui::ComboBox::from_id_salt("preview-size").selected_text(name(cap)).width(124.0).show_ui(ui, |ui| {
                for c in [None, Some(0.0), Some(1080.0), Some(720.0), Some(540.0), Some(360.0)] {
                    ui.selectable_value(&mut cap, c, name(c));
                }
            }).response.on_hover_text("The long side previews and playback render at: fit the monitor, the comp's full size, or smaller for speed")
        });
        self.cap = cap;
        // The Fit handles toggle, top right.
        let tb = Rect::from_min_size(pos2(area.right() - 74.0, area.top() + 6.0), vec2(68.0, 20.0));
        let tr = ui.put(tb, egui::Button::selectable(self.gizmo, "Handles")).on_hover_text("Fit handles on the selected clip: move, scale and rotate its source on the monitor");
        if tr.clicked() {
            self.gizmo = !self.gizmo;
        }
        let note = if let Some(e) = &self.error {
            Some((e.clone(), T.warn))
        } else if self.pending.is_some() && !s.playing {
            Some(("rendering…".to_string(), T.dim))
        } else if !s.playing && self.ms > 0.0 {
            Some((if self.zoom > 1.0 { format!("{:.0} ms · {:.0}% (double-click fits)", self.ms, self.zoom * 100.0) } else { format!("{:.0} ms", self.ms) }, T.dim))
        } else {
            None
        };
        if let Some((text, color)) = note {
            painter.text(area.left_bottom() + vec2(8.0, -8.0), egui::Align2::LEFT_BOTTOM, text, egui::FontId::proportional(11.0), color);
        }
    }
}

fn round3(x: f64) -> f64 {
    (x * 1000.0).round() / 1000.0
}

/// The colour at (u, v) of a picture, as #rrggbb.
pub fn sample(img: &engine::Frame, u: f64, v: f64) -> String {
    let x = ((u * img.width as f64) as usize).min(img.width.saturating_sub(1));
    let y = ((v * img.height as f64) as usize).min(img.height.saturating_sub(1));
    let i = (y * img.width + x) * 4;
    let px = img.data.get(i..i + 3).unwrap_or(&[0, 0, 0]);
    format!("#{:02x}{:02x}{:02x}", px[0], px[1], px[2])
}

/// A transparency checkerboard.
fn checker(p: &egui::Painter, r: Rect) {
    p.rect_filled(r, 0.0, Color32::from_gray(54));
    let c = 12.0;
    let (nx, ny) = ((r.width() / c).ceil() as i32, (r.height() / c).ceil() as i32);
    for y in 0..ny {
        for x in 0..nx {
            if (x + y) % 2 == 0 {
                let a = r.min + vec2(x as f32 * c, y as f32 * c);
                p.rect_filled(Rect::from_min_max(a, (a + vec2(c, c)).min(r.max)), 0.0, Color32::from_gray(70));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn before_switches_every_chain_off_and_nothing_else() {
        let p = json!({ "comps": [{ "finalChain": [{ "id": "a", "type": "rgb", "on": true, "params": {} }], "finalGraph": { "nodes": [{ "kind": "stack", "chain": [{ "id": "g", "type": "rgb" }] }] },
            "tracks": [{ "chain": [{ "id": "b", "type": "rgb", "on": true }], "mute": false, "clips": [{ "id": "k", "on": true, "base": { "mode": "blocks" }, "chain": [{ "id": "c", "type": "sort", "on": true, "params": { "on": true } }, { "id": "d", "type": "rgb", "on": false }] }] }] }] });
        let q = without_effects(&p);
        let c = &q["comps"][0];
        assert_eq!(c["finalChain"][0]["on"], false);
        assert_eq!(c["finalGraph"]["nodes"][0]["chain"][0]["on"], false);
        assert_eq!(c["tracks"][0]["chain"][0]["on"], false);
        let k = &c["tracks"][0]["clips"][0];
        assert_eq!((&k["chain"][0]["on"], &k["chain"][1]["on"]), (&json!(false), &json!(false)));
        // Settings named "on", the clip and its base mix are untouched.
        assert_eq!(k["chain"][0]["params"]["on"], true);
        assert_eq!((&k["on"], &k["base"]["mode"]), (&json!(true), &json!("blocks")));
        // The project given is not changed.
        assert_eq!(p["comps"][0]["finalChain"][0]["on"], true);
    }

    #[test]
    fn crops_are_the_largest_centred_shape() {
        let pic = Rect::from_min_size(pos2(10.0, 20.0), vec2(1600.0, 900.0));
        let sq = crop_rect(pic, 1.0);
        assert_eq!((sq.width(), sq.height(), sq.center()), (900.0, 900.0, pic.center()));
        let tall = crop_rect(pic, 9.0 / 16.0);
        assert!((tall.width() - 506.25).abs() < 0.01 && tall.height() == 900.0);
        // The picture's own shape fills it; a wider one is limited by the width.
        let same = crop_rect(pic, 16.0 / 9.0);
        assert!((same.width() - 1600.0).abs() < 0.01 && (same.height() - 900.0).abs() < 0.01);
        let wide = crop_rect(Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 800.0)), 16.0 / 9.0);
        assert_eq!((wide.width(), wide.height()), (800.0, 450.0));
    }
}

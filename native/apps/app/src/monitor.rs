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
    /// Where the picture was last drawn.
    pic: Rect,
    /// The preview size chosen: None fits the monitor; Some(0) is the comp's full size; else a long side.
    pub cap: Option<f64>,
    /// A clip being trimmed: this frame of this project (the edit applied) is shown instead of the playhead's, so
    /// the edge being dragged can be seen (as an editor's trim view does). Keyed by the edit.
    pub preview: Option<(Value, f64, String)>,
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
                let result = serde_json::from_value::<model::Project>(req.project).map_err(|e| e.to_string()).and_then(|p| ctl.render(&p, &req.key.comp, req.key.frame, req.key.long));
                if done.send(Done { key: req.key, result, ms: t.elapsed().as_secs_f64() * 1000.0 }).is_err() {
                    return;
                }
                ctx.request_repaint();
            }
        });
        Monitor { tx, rx, tex: None, shown: None, pending: None, error: None, long: 960.0, ms: 0.0, tick: 0, keep: false, fresh: None, last: None, zoom: 1.0, pan: egui::Vec2::ZERO, area: Rect::NOTHING, gizmo: false, gdrag: None, pic: Rect::NOTHING, cap: None, preview: None }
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
            None => (s.frame, String::new()),
        };
        let key = Key { rev: s.rev, comp, frame, long: self.long, tick: self.tick, peek };
        if self.shown.as_ref() != Some(&key) && self.pending.as_ref() != Some(&key) {
            self.pending = Some(key.clone());
            let project = self.preview.as_ref().map_or_else(|| s.project.clone(), |p| p.0.clone());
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
            "shown": self.shown.as_ref().map(|k| k.frame), "trimming": self.shown.as_ref().is_some_and(|k| !k.peek.is_empty()) })
    }

    /// The newest picture since the last call (only while keep is set).
    pub fn take_fresh(&mut self) -> Option<engine::Frame> {
        self.fresh.take()
    }

    /// The picture shown (for the output window).
    pub fn texture(&self) -> Option<TextureHandle> {
        self.tex.clone()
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
        if let Some(p) = pick {
            self.picking(ui, rect, p, actions);
        } else if self.gizmo && !s.playing {
            crate::gizmo::show(ui, rect, s, &mut self.gdrag, actions);
        }
        // The preview size, top right (what previews and playback render at).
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

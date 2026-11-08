//! The monitor: the comp at the playhead, rendered on a background thread (only the newest request is rendered;
//! older ones are dropped), shown fitted over the comp's background. While playing, the player's frames come in
//! through `show_frame`.

use crate::Snap;
use crate::theme::T;
use control::Control;
use eframe::egui::{self, Color32, ColorImage, Rect, TextureHandle, TextureOptions, pos2, vec2};
use serde_json::Value;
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
        Monitor { tx, rx, tex: None, shown: None, pending: None, error: None, long: 960.0, ms: 0.0, tick: 0, keep: false, fresh: None }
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
                        self.fresh = Some(img);
                    }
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
        let px = (avail.x.max(avail.y) * ctx.pixels_per_point()) as f64;
        self.long = ((px / 64.0).ceil() * 64.0).clamp(128.0, comp_long.max(128.0));
        if live && self.pending.is_none() {
            self.tick += 1;
            ctx.request_repaint_after(std::time::Duration::from_millis(15));
        }
        let key = Key { rev: s.rev, comp: s.comp["id"].as_str().unwrap_or("").into(), frame: s.frame, long: self.long, tick: self.tick };
        if self.shown.as_ref() != Some(&key) && self.pending.as_ref() != Some(&key) {
            self.pending = Some(key.clone());
            let _ = self.tx.send(Req { key, project: s.project.clone() });
        }
    }

    /// A frame from the player.
    pub fn show_frame(&mut self, ctx: &egui::Context, img: engine::Frame, rev: u64, frame: f64) {
        self.upload(ctx, &img);
        if self.keep {
            self.fresh = Some(img);
        }
        self.shown = Some(Key { rev, comp: String::new(), frame, long: self.long, tick: self.tick });
        self.error = None;
    }

    /// The newest picture since the last call (only while keep is set).
    pub fn take_fresh(&mut self) -> Option<engine::Frame> {
        self.fresh.take()
    }

    /// The picture shown (for the output window).
    pub fn texture(&self) -> Option<TextureHandle> {
        self.tex.clone()
    }

    pub fn show(&mut self, ui: &mut egui::Ui, s: &Snap) {
        let area = ui.available_rect_before_wrap();
        let painter = ui.painter_at(area);
        painter.rect_filled(area, 0.0, T.bg);
        let Some(tex) = &self.tex else {
            painter.text(area.center(), egui::Align2::CENTER_CENTER, "rendering…", egui::FontId::proportional(14.0), T.dim);
            return;
        };
        let size = tex.size_vec2();
        let scale = ((area.width() - 16.0) / size.x).min((area.height() - 16.0) / size.y).max(0.01);
        let rect = Rect::from_center_size(area.center(), size * scale);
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
        let note = if let Some(e) = &self.error {
            Some((e.clone(), T.warn))
        } else if self.pending.is_some() && !s.playing {
            Some(("rendering…".to_string(), T.dim))
        } else if !s.playing && self.ms > 0.0 {
            Some((format!("{:.0} ms", self.ms), T.dim))
        } else {
            None
        };
        if let Some((text, color)) = note {
            painter.text(area.left_bottom() + vec2(8.0, -8.0), egui::Align2::LEFT_BOTTOM, text, egui::FontId::proportional(11.0), color);
        }
    }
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

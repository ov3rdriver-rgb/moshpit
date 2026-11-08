//! Variations (Stage.tsx `Variations`): six seeds of the frame at the playhead, rendered side by side. Clicking one
//! keeps it: a take of the target clip (the selected clip, else the top clip under the playhead), or the comp's
//! seed when no clip is in play. Roll again for six more; Esc closes.

use crate::{Action, Snap};
use control::Control;
use eframe::egui::{self, Color32, ColorImage, Rect, TextureHandle, TextureOptions, pos2};
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};

const SIZE: f64 = 400.0;

struct Tile {
    seed: i64,
    tex: Option<TextureHandle>,
    failed: bool,
}

pub struct Variations {
    tiles: Vec<Tile>,
    rx: Receiver<(i64, Result<engine::Frame, String>)>,
    clip: Option<String>,
}

/// The clip a take goes to: the selected clip, else the top clip under the playhead.
pub fn target_clip(s: &Snap) -> Option<String> {
    if let Some((_, c)) = s.selected_clip() {
        return c["id"].as_str().map(str::to_string);
    }
    s.comp["tracks"].as_array()?.iter().filter(|t| t["mute"] != true).find_map(|t| {
        t["clips"].as_array()?.iter().find(|k| {
            let st = k["start"].as_f64().unwrap_or(0.0);
            s.frame >= st && s.frame < st + k["length"].as_f64().unwrap_or(0.0)
        })
    })?["id"]
        .as_str()
        .map(str::to_string)
}

fn seeds() -> Vec<i64> {
    let mut x = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.as_nanos() as u64) | 1;
    (0..6)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x % 999_999) as i64
        })
        .collect()
}

impl Variations {
    pub fn new(s: &Snap, ctl: &Arc<Control>, ctx: &egui::Context) -> Variations {
        let (tx, rx) = channel();
        let clip = target_clip(s);
        let seeds = seeds();
        let cid = s.comp["id"].as_str().unwrap_or("").to_string();
        let long = SIZE.min(s.comp["longSide"].as_f64().unwrap_or(SIZE));
        for &seed in &seeds {
            // The project with this seed on the clip (or the comp).
            let mut p: Value = s.project.clone();
            for c in p["comps"].as_array_mut().into_iter().flatten().filter(|c| c["id"] == cid.as_str()) {
                match &clip {
                    Some(k) => {
                        for kv in c["tracks"].as_array_mut().into_iter().flatten().flat_map(|t| t["clips"].as_array_mut().into_iter().flatten()).filter(|x| x["id"] == k.as_str()) {
                            kv["seed"] = json!(seed);
                        }
                    }
                    None => c["seed"] = json!(seed),
                }
            }
            let (tx, ctl, ctx, cid, frame) = (tx.clone(), ctl.clone(), ctx.clone(), cid.clone(), s.frame);
            std::thread::spawn(move || {
                let r = serde_json::from_value::<model::Project>(p).map_err(|e| e.to_string()).and_then(|p| ctl.render(&p, &cid, frame, long));
                let _ = tx.send((seed, r));
                ctx.request_repaint();
            });
        }
        Variations { tiles: seeds.into_iter().map(|seed| Tile { seed, tex: None, failed: false }).collect(), rx, clip }
    }

    /// Draw the grid. Returns false when it should close (a pick, Close, or Esc).
    pub fn show(&mut self, ctx: &egui::Context, s: &Snap, ctl: &Arc<Control>, actions: &mut Vec<Action>) -> bool {
        while let Ok((seed, r)) = self.rx.try_recv() {
            if let Some(t) = self.tiles.iter_mut().find(|t| t.seed == seed) {
                match r {
                    Ok(img) => t.tex = Some(ctx.load_texture(format!("var{seed}"), ColorImage::from_rgba_unmultiplied([img.width, img.height], &img.data), TextureOptions::LINEAR)),
                    Err(_) => t.failed = true,
                }
            }
        }
        let mut open = true;
        let mut roll = false;
        let title = if self.clip.is_some() { "Takes · click one to keep it on the clip (Shift+R cycles them)" } else { "Variations · click one to keep its seed" };
        egui::Window::new(title).collapsible(false).resizable(true).default_size([980.0, 620.0]).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
            ui.horizontal(|ui| {
                if ui.button("Roll again").on_hover_text("Six new seeds").clicked() {
                    roll = true;
                }
                if ui.button("Close").on_hover_text("Close without changing the seed (Esc)").clicked() {
                    open = false;
                }
            });
            let cols = 3;
            let w = (ui.available_width() - 16.0) / cols as f32;
            egui::Grid::new("vgrid").spacing([8.0, 8.0]).show(ui, |ui| {
                for (i, t) in self.tiles.iter().enumerate() {
                    let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, w * 0.62 + 18.0), egui::Sense::click());
                    let pic = Rect::from_min_size(rect.min, egui::vec2(w, w * 0.62));
                    let p = ui.painter_at(rect);
                    p.rect_filled(pic, 4.0, Color32::from_gray(20));
                    let label = match &t.tex {
                        Some(tex) => {
                            let sz = tex.size_vec2();
                            let sc = (pic.width() / sz.x).min(pic.height() / sz.y);
                            p.image(tex.id(), Rect::from_center_size(pic.center(), sz * sc), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
                            format!("seed {}", t.seed)
                        }
                        None if t.failed => format!("seed {} · failed", t.seed),
                        None => format!("seed {} · rendering…", t.seed),
                    };
                    if resp.hovered() {
                        p.rect_stroke(pic, 4.0, egui::Stroke::new(2.0, crate::theme::T.accent), egui::StrokeKind::Inside);
                    }
                    p.text(pos2(rect.left() + 2.0, rect.bottom() - 2.0), egui::Align2::LEFT_BOTTOM, label, egui::FontId::proportional(12.0), crate::theme::T.dim);
                    if resp.clicked() {
                        match &self.clip {
                            Some(k) => actions.push(Action::Run("clip.take".into(), json!({ "clip": k, "seed": t.seed }))),
                            None => actions.push(Action::Run("comp.set".into(), json!({ "comp": s.comp["id"], "seed": t.seed }))),
                        }
                        actions.push(Action::Status(format!("Kept seed {}.", t.seed)));
                        open = false;
                    }
                    if (i + 1) % cols == 0 {
                        ui.end_row();
                    }
                }
            });
        });
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            open = false;
        }
        if roll {
            *self = Variations::new(s, ctl, ctx);
        }
        open
    }
}

//! The timeline: a ruler (with markers), picture tracks (top first, as they composite last) and audio tracks. Click
//! a clip to select it, drag it to move it (to another track of the same kind too), drag an edge to trim it; click
//! or drag the ruler (or empty space) to scrub. Wheel or middle-drag scrolls, Ctrl+wheel zooms. S splits at the playhead, Delete
//! removes, Shift+Delete ripple-deletes, Ctrl+D duplicates; right-click a clip for the rest.

use crate::theme::T;
use crate::{Action, Snap};
use eframe::egui::{self, Color32, Key, Pos2, Rect, Sense, Stroke, StrokeKind, pos2, vec2};
use serde_json::{Value, json};

const HEADER: f32 = 150.0;
const RULER: f32 = 22.0;
const EDGE: f32 = 8.0;

#[derive(Clone, Copy, PartialEq)]
enum DragKind {
    Move,
    TrimStart,
    TrimEnd,
    Scrub,
}

struct Drag {
    kind: DragKind,
    clip: String,
    audio: bool,
    start: f64,
    length: f64,
    track: usize,
    grab: f64,
    now: f64,
    to_track: usize,
}

#[derive(Default)]
pub struct View {
    /// Pixels per frame (0: fit the comp).
    ppf: f32,
    /// First frame shown.
    scroll: f64,
    drag: Option<Drag>,
    menu: Option<(String, bool)>,
}

/// A clip as drawn: where, and what.
struct Hit {
    rect: Rect,
    id: String,
    audio: bool,
    track: usize,
    start: f64,
    length: f64,
}

fn clips(t: &Value) -> Vec<Value> {
    t["clips"].as_array().cloned().unwrap_or_default()
}

fn label(s: &Snap, k: &Value, audio: bool) -> String {
    let mid = if audio { k["media"].as_str() } else { k["sources"].get(0).and_then(|x| x["media"].as_str()) };
    if let Some(n) = mid.and_then(|m| s.media(m)).and_then(|m| m["name"].as_str()) {
        return n.to_string();
    }
    if !audio && k["sources"].get(0).is_some_and(|x| x.get("comp").is_some()) {
        return "Comp".into();
    }
    if !audio && k["sources"].as_array().is_none_or(|a| a.is_empty()) {
        return "(no source)".into();
    }
    "Tracks below".into()
}

/// Whether `id` is an audio clip of the comp.
fn is_audio(s: &Snap, id: &str) -> bool {
    s.comp["audio"].as_array().into_iter().flatten().any(|t| clips(t).iter().any(|k| k["id"] == id))
}

impl View {
    pub fn shortcuts(&mut self, ctx: &egui::Context, s: &Snap, actions: &mut Vec<Action>) {
        let Some(sel) = s.selected.clone() else { return };
        let audio = is_audio(s, &sel);
        ctx.input(|i| {
            let split = (i.key_pressed(Key::S) && i.modifiers.is_none()) || (i.key_pressed(Key::B) && i.modifiers.command);
            if split {
                actions.push(Action::Run(if audio { "audio.splitClip" } else { "clip.split" }.into(), json!({ "clip": sel, "frame": s.frame })));
            }
            if i.key_pressed(Key::Delete) || i.key_pressed(Key::Backspace) {
                if i.modifiers.shift && !audio {
                    actions.push(Action::Run("clip.rippleDelete".into(), json!({ "clip": sel })));
                } else {
                    actions.push(Action::Run(if audio { "audio.removeClip" } else { "clip.remove" }.into(), json!({ "clip": sel })));
                }
                actions.push(Action::Select(None));
            }
            if i.key_pressed(Key::D) && i.modifiers.command && !audio {
                actions.push(Action::Run("clip.duplicate".into(), json!({ "clip": sel })));
            }
            if i.key_pressed(Key::Escape) {
                actions.push(Action::Select(None));
            }
        });
    }

    pub fn show(&mut self, ui: &mut egui::Ui, s: &Snap, actions: &mut Vec<Action>) {
        let comp = &s.comp;
        let cid = comp["id"].clone();
        let frames = comp["frames"].as_f64().unwrap_or(1.0).max(1.0);
        let tracks = comp["tracks"].as_array().cloned().unwrap_or_default();
        let audio = comp["audio"].as_array().cloned().unwrap_or_default();

        // Toolbar.
        ui.horizontal(|ui| {
            if ui.button("+ Track").clicked() {
                actions.push(Action::Run("track.add".into(), json!({ "comp": cid })));
            }
            if ui.button("+ Audio track").clicked() {
                actions.push(Action::Run("audio.addTrack".into(), json!({ "comp": cid })));
            }
            ui.separator();
            let sel = s.selected.clone();
            let on = sel.is_some();
            let audio_sel = sel.as_deref().is_some_and(|x| is_audio(s, x));
            if ui.add_enabled(on, egui::Button::new("Split (S)")).clicked() {
                actions.push(Action::Run(if audio_sel { "audio.splitClip" } else { "clip.split" }.into(), json!({ "clip": sel, "frame": s.frame })));
            }
            if ui.add_enabled(on, egui::Button::new("Delete")).clicked() {
                actions.push(Action::Run(if audio_sel { "audio.removeClip" } else { "clip.remove" }.into(), json!({ "clip": sel })));
                actions.push(Action::Select(None));
            }
            if ui.add_enabled(on && !audio_sel, egui::Button::new("Ripple delete")).clicked() {
                actions.push(Action::Run("clip.rippleDelete".into(), json!({ "clip": sel })));
                actions.push(Action::Select(None));
            }
            ui.separator();
            if ui.button("Fit").on_hover_text("Show the whole comp").clicked() {
                self.ppf = 0.0;
                self.scroll = 0.0;
            }
            ui.label(egui::RichText::new("wheel or middle-drag: scroll · Ctrl+wheel: zoom · drag a clip edge: trim").small().color(T.dim));
        });

        let avail = ui.available_rect_before_wrap();
        let (resp, painter) = ui.allocate_painter(avail.size(), Sense::click_and_drag());
        let area = resp.rect;
        let lane = Rect::from_min_max(pos2(area.left() + HEADER, area.top()), area.max);
        if self.ppf <= 0.0 {
            self.ppf = (lane.width() / frames as f32).max(0.02);
        }
        // Wheel: scroll; Ctrl+wheel: zoom around the pointer.
        if resp.hovered() {
            let (wheel, zoom, pos) = ui.input(|i| (i.smooth_scroll_delta, i.zoom_delta(), i.pointer.hover_pos()));
            if zoom != 1.0 {
                let at = pos.map_or(s.frame, |p| self.scroll + ((p.x - lane.left()) / self.ppf) as f64);
                self.ppf = (self.ppf * zoom).clamp(0.02, 60.0);
                self.scroll = at - pos.map_or(0.0, |p| ((p.x - lane.left()) / self.ppf) as f64);
            } else if wheel.y != 0.0 || wheel.x != 0.0 {
                self.scroll -= ((wheel.x + wheel.y) / self.ppf) as f64;
            }
            self.scroll = self.scroll.clamp(0.0, (frames - (lane.width() / self.ppf) as f64 * 0.5).max(0.0));
        }
        // Keep the playhead in view while playing.
        if s.playing {
            let view = (lane.width() / self.ppf) as f64;
            if s.frame < self.scroll || s.frame > self.scroll + view {
                self.scroll = (s.frame - view * 0.1).max(0.0);
            }
        }
        let (ppf, scroll) = (self.ppf, self.scroll);
        let x_of = |f: f64| lane.left() + ((f - scroll) as f32) * ppf;
        let f_of = |x: f32| scroll + ((x - lane.left()) / ppf) as f64;

        painter.rect_filled(area, 0.0, T.bg);
        // Rows: picture tracks, then audio tracks, sharing the height.
        let rows = tracks.len() + audio.len();
        let body = Rect::from_min_max(pos2(area.left(), area.top() + RULER), area.max);
        let row_h = (body.height() / rows.max(1) as f32).clamp(18.0, 44.0);
        let row_rect = |i: usize| Rect::from_min_size(pos2(body.left(), body.top() + i as f32 * row_h), vec2(body.width(), row_h - 2.0));

        // The ruler: frame ticks, seconds, markers.
        let ruler = Rect::from_min_max(pos2(lane.left(), area.top()), pos2(lane.right(), area.top() + RULER));
        painter.rect_filled(ruler, 0.0, T.raised);
        let fps = comp["fps"].as_f64().unwrap_or(30.0);
        let every = [1.0, 2.0, 5.0, 10.0, 15.0, 30.0, 60.0, 120.0, 300.0, 600.0, 1800.0, 3600.0].into_iter().find(|n| *n as f32 * ppf >= 60.0).unwrap_or(7200.0);
        let mut f = (self.scroll / every).floor() * every;
        while x_of(f) < lane.right() {
            if f >= 0.0 && f <= frames {
                let x = x_of(f);
                painter.line_segment([pos2(x, ruler.bottom() - 6.0), pos2(x, ruler.bottom())], Stroke::new(1.0, T.dim));
                let secs = f / fps;
                let text = if every >= fps { format!("{:.0}:{:02.0}", (secs / 60.0).floor(), secs % 60.0) } else { format!("{f:.0}") };
                painter.text(pos2(x + 3.0, ruler.top() + 2.0), egui::Align2::LEFT_TOP, text, egui::FontId::proportional(10.0), T.dim);
            }
            f += every;
        }
        for m in s.project["markers"].as_array().into_iter().flatten() {
            let mf = m["frame"].as_f64().unwrap_or(0.0);
            let x = x_of(mf);
            if let Some(len) = m["length"].as_f64() {
                painter.rect_filled(Rect::from_min_max(pos2(x, ruler.top()), pos2(x_of(mf + len), ruler.top() + 4.0)), 0.0, T.accent.gamma_multiply(0.6));
            }
            painter.line_segment([pos2(x, ruler.top()), pos2(x, ruler.bottom())], Stroke::new(1.0, T.accent));
        }
        // End of the comp.
        let end_x = x_of(frames);
        if end_x < lane.right() {
            painter.rect_filled(Rect::from_min_max(pos2(end_x, body.top()), pos2(lane.right(), body.bottom())), 0.0, Color32::from_black_alpha(90));
        }

        // Tracks and clips.
        let mut hits: Vec<Hit> = vec![];
        let all: Vec<(bool, usize, &Value)> = tracks.iter().enumerate().map(|(i, t)| (false, i, t)).chain(audio.iter().enumerate().map(|(i, t)| (true, i, t))).collect();
        for (row, (is_a, ti, t)) in all.iter().enumerate() {
            let r = row_rect(row);
            let head = Rect::from_min_size(r.min, vec2(HEADER - 4.0, r.height()));
            painter.rect_filled(head, 2.0, T.raised);
            painter.rect_filled(Rect::from_min_max(pos2(lane.left(), r.top()), pos2(lane.right(), r.bottom())), 0.0, T.panel);
            let name = t["name"].as_str().unwrap_or("");
            painter.text(head.left_center() + vec2(6.0, 0.0), egui::Align2::LEFT_CENTER, name, egui::FontId::proportional(12.0), if *is_a { T.sound.gamma_multiply(1.6) } else { T.text });
            // Mute, solo, lock toggles.
            let tid = t["id"].clone();
            let toggles: &[(&str, &str)] = if *is_a { &[("M", "mute"), ("S", "solo")] } else { &[("M", "mute"), ("S", "solo"), ("L", "locked")] };
            for (j, (txt, key)) in toggles.iter().enumerate() {
                let br = Rect::from_min_size(pos2(head.right() - 18.0 * (toggles.len() - j) as f32 - 2.0, head.center().y - 8.0), vec2(16.0, 16.0));
                let on = t[*key] == true;
                let b = ui.interact(br, egui::Id::unique(("tog", row, j)), Sense::click());
                painter.rect_filled(br, 2.0, if on { T.accent } else { T.bg });
                painter.text(br.center(), egui::Align2::CENTER_CENTER, *txt, egui::FontId::proportional(10.0), if on { Color32::BLACK } else { T.dim });
                if b.clicked() {
                    let cmd = if *is_a { "audio.setTrack" } else { "track.set" };
                    actions.push(Action::Run(cmd.into(), json!({ "track": tid, *key: !on })));
                }
            }
            for k in clips(t) {
                let (start, length) = (k["start"].as_f64().unwrap_or(0.0), k["length"].as_f64().unwrap_or(1.0));
                let cr = Rect::from_min_max(pos2(x_of(start).max(lane.left()), r.top() + 1.0), pos2(x_of(start + length).min(lane.right()), r.bottom() - 1.0));
                let id = k["id"].as_str().unwrap_or("").to_string();
                let dragging = self.drag.as_ref().is_some_and(|d| d.clip == id && d.kind != DragKind::Scrub);
                if cr.width() > 0.0 {
                    let fill = if *is_a {
                        T.sound
                    } else if k["kind"] == "mosh" {
                        T.mosh
                    } else {
                        T.clip
                    };
                    let fill = if k["disabled"] == true { fill.gamma_multiply(0.35) } else { fill };
                    painter.rect_filled(cr, 3.0, if dragging { fill.gamma_multiply(0.4) } else { fill });
                    if s.selected.as_deref() == Some(id.as_str()) {
                        painter.rect_stroke(cr, 3.0, Stroke::new(1.5, T.selected), StrokeKind::Inside);
                    }
                    let mut text = label(s, &k, *is_a);
                    if k.get("link").is_some_and(|l| l.is_string()) {
                        text = format!("[link] {text}");
                    }
                    if k.get("transition").is_some_and(|t| t.is_object()) {
                        text = format!("{text}  > {}", k["transition"]["type"].as_str().unwrap_or(""));
                    }
                    painter.with_clip_rect(cr.shrink(2.0)).text(cr.left_center() + vec2(5.0, 0.0), egui::Align2::LEFT_CENTER, text, egui::FontId::proportional(11.0), T.text);
                }
                hits.push(Hit { rect: cr, id, audio: *is_a, track: *ti, start, length });
            }
        }

        // The ghost of a clip being moved or trimmed.
        if let Some(d) = &self.drag {
            if d.kind != DragKind::Scrub {
                let delta = (d.now - d.grab).round();
                let (st, len) = match d.kind {
                    DragKind::Move => ((d.start + delta).max(0.0), d.length),
                    DragKind::TrimStart => {
                        let ns = (d.start + delta).clamp(0.0, d.start + d.length - 1.0);
                        (ns, d.start + d.length - ns)
                    }
                    _ => (d.start, (d.length + delta).max(1.0)),
                };
                let row = if d.audio { tracks.len() + d.to_track } else { d.to_track };
                let r = row_rect(row);
                let g = Rect::from_min_max(pos2(x_of(st), r.top() + 1.0), pos2(x_of(st + len), r.bottom() - 1.0));
                painter.rect_stroke(g, 3.0, Stroke::new(2.0, T.accent), StrokeKind::Inside);
                painter.text(g.left_top() + vec2(4.0, 2.0), egui::Align2::LEFT_TOP, format!("{st:.0} · {len:.0}"), egui::FontId::proportional(10.0), T.accent);
            }
        }

        // The playhead.
        let px = x_of(s.frame);
        if px >= lane.left() && px <= lane.right() {
            painter.line_segment([pos2(px, area.top()), pos2(px, area.bottom())], Stroke::new(1.5, T.playhead));
        }

        // Pointer: what's under it, and the cursor it gets. A clip's edges (its real ones, not where the view cuts it)
        // grab within EDGE px on either side, at most a third of a short clip each.
        let hit_at = |p: Pos2| hits.iter().find(|h| h.rect.contains(p) && p.x >= lane.left());
        let edge_at = |p: Pos2| -> Option<(&Hit, DragKind)> {
            hits.iter().find_map(|h| {
                if p.y < h.rect.top() || p.y > h.rect.bottom() {
                    return None;
                }
                let (l, r) = (x_of(h.start), x_of(h.start + h.length));
                let zone = EDGE.min((r - l) / 3.0).max(2.0);
                if (p.x - l).abs() <= zone && l >= lane.left() {
                    Some((h, DragKind::TrimStart))
                } else if (p.x - r).abs() <= zone && r <= lane.right() {
                    Some((h, DragKind::TrimEnd))
                } else {
                    None
                }
            })
        };
        if let Some(p) = resp.hover_pos() {
            if edge_at(p).is_some() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
            } else if hit_at(p).is_some() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
            }
        }
        // Middle-drag pans the view.
        if resp.dragged_by(egui::PointerButton::Middle) {
            self.scroll = (self.scroll - (resp.drag_delta().x / ppf) as f64).clamp(0.0, (frames - (lane.width() / ppf) as f64 * 0.5).max(0.0));
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        }
        let row_of = |y: f32, sound: bool| -> usize {
            let r = ((y - body.top()) / row_h).floor().max(0.0) as usize;
            if sound { r.saturating_sub(tracks.len()).min(audio.len().saturating_sub(1)) } else { r.min(tracks.len().saturating_sub(1)) }
        };
        if resp.drag_started_by(egui::PointerButton::Primary) {
            // Where the button went down, not where the pointer is once the drag registers (a few pixels on).
            if let Some(p) = ui.input(|i| i.pointer.press_origin()).or_else(|| resp.interact_pointer_pos()) {
                let f = f_of(p.x);
                let on_lane = p.y >= body.top() && p.x >= lane.left();
                let grab = if on_lane { edge_at(p).or_else(|| hit_at(p).map(|h| (h, DragKind::Move))) } else { None };
                self.drag = match grab {
                    Some((h, kind)) => {
                        actions.push(Action::Select(Some(h.id.clone())));
                        Some(Drag { kind, clip: h.id.clone(), audio: h.audio, start: h.start, length: h.length, track: h.track, grab: f, now: f, to_track: h.track })
                    }
                    None => Some(Drag { kind: DragKind::Scrub, clip: String::new(), audio: false, start: 0.0, length: 0.0, track: 0, grab: f, now: f, to_track: 0 }),
                };
            }
        }
        if let Some(d) = &mut self.drag {
            if let Some(p) = resp.interact_pointer_pos() {
                d.now = f_of(p.x);
                if d.kind == DragKind::Move {
                    d.to_track = row_of(p.y, d.audio);
                }
                if d.kind == DragKind::Scrub {
                    actions.push(Action::Seek(d.now.clamp(0.0, frames - 1.0)));
                }
            }
        }
        if resp.drag_stopped_by(egui::PointerButton::Primary) {
            if let Some(d) = self.drag.take() {
                let delta = (d.now - d.grab).round();
                let (move_cmd, trim_cmd) = if d.audio { ("audio.moveClip", "audio.trimClip") } else { ("clip.move", "clip.trim") };
                match d.kind {
                    DragKind::Move if delta != 0.0 || d.to_track != d.track => {
                        let list = if d.audio { &audio } else { &tracks };
                        let mut args = json!({ "clip": d.clip, "start": (d.start + delta).max(0.0) });
                        if d.to_track != d.track {
                            args["track"] = list[d.to_track]["id"].clone();
                        }
                        actions.push(Action::Run(move_cmd.into(), args));
                    }
                    DragKind::TrimStart if delta != 0.0 => {
                        actions.push(Action::Run(trim_cmd.into(), json!({ "clip": d.clip, "edge": "start", "frame": (d.start + delta).clamp(0.0, d.start + d.length - 1.0) })));
                    }
                    DragKind::TrimEnd if delta != 0.0 => {
                        actions.push(Action::Run(trim_cmd.into(), json!({ "clip": d.clip, "edge": "end", "frame": (d.start + d.length + delta).max(d.start + 1.0) })));
                    }
                    _ => {}
                }
            }
        }
        if resp.clicked() {
            if let Some(p) = resp.interact_pointer_pos() {
                match hit_at(p) {
                    Some(h) if p.y >= body.top() => actions.push(Action::Select(Some(h.id.clone()))),
                    _ => {
                        if p.y >= body.top() {
                            actions.push(Action::Select(None));
                        }
                        if p.x >= lane.left() {
                            actions.push(Action::Seek(f_of(p.x).clamp(0.0, frames - 1.0)));
                        }
                    }
                }
            }
        }
        if resp.secondary_clicked() {
            self.menu = resp.interact_pointer_pos().and_then(|p| hit_at(p)).map(|h| (h.id.clone(), h.audio));
            if let Some((id, _)) = &self.menu {
                actions.push(Action::Select(Some(id.clone())));
            }
        }
        let menu = self.menu.clone();
        resp.context_menu(|ui| {
            let Some((id, audio)) = &menu else {
                if ui.button("Add a marker at the playhead").clicked() {
                    actions.push(Action::Run("marker.add".into(), json!({ "frame": s.frame })));
                    ui.close();
                }
                return;
            };
            let clip = json!({ "clip": id });
            if ui.button("Split at the playhead (S)").clicked() {
                actions.push(Action::Run(if *audio { "audio.splitClip" } else { "clip.split" }.into(), json!({ "clip": id, "frame": s.frame })));
                ui.close();
            }
            if !audio {
                if ui.button("Duplicate (Ctrl+D)").clicked() {
                    actions.push(Action::Run("clip.duplicate".into(), clip.clone()));
                    ui.close();
                }
                let disabled = s.comp["tracks"].as_array().into_iter().flatten().flat_map(clips).any(|k| k["id"] == *id && k["disabled"] == true);
                if ui.button(if disabled { "Enable" } else { "Disable" }).clicked() {
                    actions.push(Action::Run("clip.set".into(), json!({ "clip": id, "disabled": !disabled })));
                    ui.close();
                }
                ui.menu_button("Transition into the next clip", |ui| {
                    for t in ["none", "dissolve", "wipe", "bleed", "stutter", "slitscan"] {
                        if ui.button(t).clicked() {
                            actions.push(Action::Run("clip.transition".into(), json!({ "clip": id, "type": t })));
                            ui.close();
                        }
                    }
                });
                if ui.button("Ripple delete (Shift+Delete)").clicked() {
                    actions.push(Action::Run("clip.rippleDelete".into(), clip.clone()));
                    actions.push(Action::Select(None));
                    ui.close();
                }
            }
            if ui.button("Delete (Delete)").clicked() {
                actions.push(Action::Run(if *audio { "audio.removeClip" } else { "clip.remove" }.into(), clip.clone()));
                actions.push(Action::Select(None));
                ui.close();
            }
        });
    }
}

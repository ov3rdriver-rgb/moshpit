//! Fit handles over the monitor (Gizmo.tsx): the selected clip's source as a box you drag to move (Shift locks an
//! axis), scale by its corners, and rotate by the handle above it (Shift snaps to 15°); double-click resets. Edits
//! go through `base.set` on the clip's fit params (px, py, scale, turn), one undo step a drag.

use crate::theme::T;
use crate::{Action, Snap};
use eframe::egui::{self, Color32, Pos2, Rect, Sense, Stroke, pos2, vec2};
use serde_json::json;

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Move,
    Scale,
    Rot,
}

/// A drag in progress: what it does, and the fit it started from.
#[derive(Clone, Copy)]
pub struct Drag {
    kind: Kind,
    px: f64,
    py: f64,
    scale: f64,
    turn: f64,
    d0: f32,
    a0: f32,
}

fn round(v: f64, step: f64) -> f64 {
    (v / step).round() * step
}

/// Draw the handles of the selected clip over `pic` (where the comp's picture shows) and handle drags.
pub fn show(ui: &mut egui::Ui, pic: Rect, s: &Snap, drag: &mut Option<Drag>, actions: &mut Vec<Action>) {
    let Some((_, clip)) = s.selected_clip() else { return };
    let Some(src) = clip["sources"].as_array().and_then(|xs| xs.iter().find(|x| x.get("below").is_none())) else { return };
    let (w, h) = commands::doc::comp_size(&s.project, &s.comp, s.comp["longSide"].as_f64().unwrap_or(1024.0), 0);
    let (w, h) = (w as f64, h as f64);
    // The source's own size: a picture's, or a nested comp's.
    let (mut sw, mut sh) = (w, h);
    if let Some(m) = src["media"].as_str().and_then(|id| s.media(id)) {
        if m["width"].as_f64().unwrap_or(0.0) > 0.0 {
            (sw, sh) = (m["width"].as_f64().unwrap_or(w), m["height"].as_f64().unwrap_or(h));
        }
    } else if let Some(c) = src["comp"].as_str().and_then(|id| s.project["comps"].as_array()?.iter().find(|c| c["id"] == id)) {
        let (a, b) = commands::doc::comp_size(&s.project, c, c["longSide"].as_f64().unwrap_or(1024.0), 1);
        (sw, sh) = (a as f64, b as f64);
    }
    let given: model::Obj = serde_json::from_value(clip["base"].clone()).unwrap_or_default();
    let fit = engine::params::Params(engine::params::resolve(engine::basemix::base_params(), &given));
    let (cx, cy, rw, rh, rot) = engine::pipeline::fit_rect(sw, sh, w, h, &fit);
    let k = pic.width() as f64 / w;
    let centre = pos2(pic.left() + (cx * k) as f32, pic.top() + (cy * k) as f32);
    let (hw, hh) = ((rw * k / 2.0) as f32, (rh * k / 2.0) as f32);
    let (sin, cos) = (rot as f32).sin_cos();
    let at = |x: f32, y: f32| centre + vec2(x * cos - y * sin, x * sin + y * cos);
    let corners = [at(-hw, -hh), at(hw, -hh), at(hw, hh), at(-hw, hh)];
    let painter = ui.painter_at(pic.expand(40.0));
    let line = Stroke::new(1.5, T.accent);
    for i in 0..4 {
        painter.line_segment([corners[i], corners[(i + 1) % 4]], line);
    }
    let top = at(0.0, -hh);
    let knob = at(0.0, -hh - 22.0);
    painter.line_segment([top, knob], line);

    let kid = clip["id"].as_str().unwrap_or("").to_string();
    let key = format!("gizmo:{kid}");
    let set = |actions: &mut Vec<Action>, name: &str, v: f64| actions.push(Action::Merged("base.set".into(), json!({ "clip": kid, "key": name, "value": v }), key.clone()));
    let start = |kind: Kind, p: Pos2| Drag {
        kind,
        px: fit.num("px"),
        py: fit.num("py"),
        scale: fit.num("scale"),
        turn: fit.num("turn"),
        d0: (p - centre).length().max(1.0),
        a0: (p.y - centre.y).atan2(p.x - centre.x),
    };
    // Handles first (they sit over the box's edge), then the box itself.
    let mut handles: Vec<(Rect, Kind, usize)> = corners.iter().enumerate().map(|(i, c)| (Rect::from_center_size(*c, vec2(10.0, 10.0)), Kind::Scale, i)).collect();
    handles.push((Rect::from_center_size(knob, vec2(12.0, 12.0)), Kind::Rot, 9));
    let bounds = Rect::from_points(&corners);
    let body = ui.interact(bounds, ui.scope_id().with(("gizmo-box", &kid)), Sense::click_and_drag()).on_hover_text("Drag to move (Shift locks an axis); corners scale; the top handle rotates (Shift snaps to 15°); double-click resets");
    let mut responses = vec![(body, Kind::Move)];
    for (r, kind, i) in &handles {
        painter.rect_filled(*r, 2.0, if *kind == Kind::Rot { T.accent } else { Color32::WHITE });
        painter.rect_stroke(*r, 2.0, Stroke::new(1.0, T.accent), egui::StrokeKind::Inside);
        let resp = ui.interact(*r, ui.scope_id().with(("gizmo-h", &kid, *i)), Sense::drag());
        if resp.hovered() {
            ui.ctx().set_cursor_icon(if *kind == Kind::Rot { egui::CursorIcon::Alias } else { egui::CursorIcon::ResizeNwSe });
        }
        responses.push((resp, *kind));
    }
    let shift = ui.input(|i| i.modifiers.shift);
    for (resp, kind) in responses {
        if resp.drag_started()
            && let Some(p) = resp.interact_pointer_pos()
        {
            *drag = Some(start(kind, p));
        }
        if let (true, Some(d), Some(p)) = (resp.dragged(), *drag, resp.interact_pointer_pos())
            && d.kind == kind
        {
            match kind {
                Kind::Move => {
                    let o = resp.interact_pointer_pos().unwrap_or(p) - ui.input(|i| i.pointer.press_origin()).unwrap_or(p);
                    let (mut px, mut py) = (d.px + o.x as f64 / pic.width() as f64, d.py + o.y as f64 / pic.height() as f64);
                    if shift {
                        if (px - d.px).abs() > (py - d.py).abs() {
                            py = d.py;
                        } else {
                            px = d.px;
                        }
                    }
                    set(actions, "px", round(px, 0.005).clamp(-1.0, 1.0));
                    set(actions, "py", round(py, 0.005).clamp(-1.0, 1.0));
                }
                Kind::Scale => {
                    let sc = d.scale * ((p - centre).length() / d.d0) as f64;
                    set(actions, "scale", round(sc, 0.01).clamp(0.05, 8.0));
                }
                Kind::Rot => {
                    let mut deg = d.turn + (((p.y - centre.y).atan2(p.x - centre.x) - d.a0) as f64).to_degrees();
                    deg = (deg + 180.0).rem_euclid(360.0) - 180.0;
                    set(actions, "turn", round(deg, if shift { 15.0 } else { 0.5 }).clamp(-180.0, 180.0));
                }
            }
        }
        if resp.drag_stopped() && drag.is_some_and(|d| d.kind == kind) {
            *drag = None;
            actions.push(Action::EndMerge);
        }
        if kind == Kind::Move && resp.double_clicked() {
            for (name, v) in [("px", 0.0), ("py", 0.0), ("scale", 1.0), ("turn", 0.0)] {
                set(actions, name, v);
            }
            actions.push(Action::EndMerge);
        }
    }
}

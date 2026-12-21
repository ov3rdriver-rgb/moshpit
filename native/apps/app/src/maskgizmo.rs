//! An effect's mask over the monitor (engine::mask): a rectangle or ellipse is a box you drag to move, size by
//! its corners (Shift keeps its proportions) and turn by the handle above it (Shift snaps to 15°); a path is
//! points: click to add one (on the nearest edge), drag one to move it, right-click one to remove it, drag
//! anywhere else to move the whole path. Edits are `param.set` on the effect's mask settings, one undo step a drag.

use crate::theme::T;
use crate::{Action, Snap};
use eframe::egui::{self, Color32, Pos2, Rect, Sense, Stroke, pos2, vec2};
use serde_json::{Value, json};

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Move,
    Size,
    Rot,
    Point(usize),
}

/// A drag in progress: what it does, and the settings it started from.
#[derive(Clone, Copy)]
pub struct Drag {
    kind: Kind,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    rot: f64,
    d0: f32,
    a0: f32,
}

fn round(v: f64, step: f64) -> f64 {
    (v / step).round() * step
}

fn points_json(pts: &[(f64, f64)]) -> Value {
    Value::Array(pts.iter().map(|p| json!([round(p.0, 0.0001), round(p.1, 0.0001)])).collect())
}

/// Draw the mask of effect `fid` over `pic` and handle its drags. False when there is nothing to place (the effect
/// is gone, its mask is off, or it is made from the picture).
pub fn show(ui: &mut egui::Ui, pic: Rect, s: &Snap, fid: &str, drag: &mut Option<Drag>, actions: &mut Vec<Action>) -> bool {
    let Some(fx) = commands::doc::comp_effects(&s.comp).into_iter().find(|f| f["id"] == fid) else { return false };
    let stored: model::Obj = fx["params"].as_object().cloned().unwrap_or_default();
    let p = engine::mask::settings(fx["type"].as_str().unwrap_or(""), &stored);
    let from = p.str("maskFrom").to_string();
    if !p.bool("maskOn") || !engine::mask::SHAPES.contains(&from.as_str()) {
        return false;
    }
    let (w, h) = commands::doc::comp_size(&s.project, &s.comp, s.comp["longSide"].as_f64().unwrap_or(1024.0), 0);
    let (w, h) = (w as f64, h as f64);
    let k = pic.width() as f64 / w;
    let screen = |q: (f64, f64)| pos2(pic.left() + (q.0 * k) as f32, pic.top() + (q.1 * k) as f32);
    let frame = |q: Pos2| (((q.x - pic.left()) as f64) / k, ((q.y - pic.top()) as f64) / k);
    let painter = ui.painter_at(pic.expand(40.0));
    let line = Stroke::new(1.5, T.warn);
    let key = format!("mask:{fid}");
    let set = |actions: &mut Vec<Action>, name: &str, v: Value| actions.push(Action::Merged("param.set".into(), json!({ "effect": fid, "key": name, "value": v }), key.clone()));
    let shift = ui.input(|i| i.modifiers.shift);
    let start = |kind: Kind, at: Pos2, centre: Pos2| Drag {
        kind,
        x: p.num("maskX"),
        y: p.num("maskY"),
        w: p.num("maskW"),
        h: p.num("maskH"),
        rot: p.num("maskRot"),
        d0: (at - centre).length().max(1.0),
        a0: (at.y - centre.y).atan2(at.x - centre.x),
    };
    let moved = |d: &Drag, resp: &egui::Response, ui: &egui::Ui, actions: &mut Vec<Action>| {
        let Some(now) = resp.interact_pointer_pos() else { return };
        let o = now - ui.input(|i| i.pointer.press_origin()).unwrap_or(now);
        let (mut x, mut y) = (d.x + o.x as f64 / pic.width() as f64, d.y + o.y as f64 / pic.height() as f64);
        if shift {
            if (x - d.x).abs() > (y - d.y).abs() {
                y = d.y;
            } else {
                x = d.x;
            }
        }
        set(actions, "maskX", json!(round(x, 0.001).clamp(0.0, 1.0)));
        set(actions, "maskY", json!(round(y, 0.001).clamp(0.0, 1.0)));
    };

    if from == "path" {
        let path = engine::mask::points(stored.get("maskPath"));
        let place = engine::mask::Placement::of(&p, &path, w, h);
        let at: Vec<Pos2> = path.iter().map(|&q| screen(place.to(q))).collect();
        // The outline as it renders (curved or straight), then the points.
        let outline: Vec<Pos2> = engine::mask::placed_path(&p, &path, w, h).into_iter().map(screen).collect();
        if outline.len() >= 3 {
            painter.add(egui::Shape::closed_line(outline, line));
        } else if at.len() == 2 {
            painter.line_segment([at[0], at[1]], line);
        }
        let body = ui.interact(pic, ui.scope_id().with(("mask-body", fid)), Sense::click_and_drag()).on_hover_text("Click to add a point; drag a point to move it, right-click one to remove it; drag elsewhere to move the path");
        if body.drag_started()
            && let Some(q) = body.interact_pointer_pos()
        {
            *drag = Some(start(Kind::Move, q, q));
        }
        if let (true, Some(d)) = (body.dragged_by(egui::PointerButton::Primary), *drag)
            && d.kind == Kind::Move
        {
            moved(&d, &body, ui, actions);
        }
        if body.drag_stopped() && drag.is_some_and(|d| d.kind == Kind::Move) {
            *drag = None;
            actions.push(Action::EndMerge);
        }
        if body.clicked()
            && let Some(q) = body.interact_pointer_pos()
            && let Some(new) = place.back(frame(q))
        {
            // On the nearest edge of the shape so far (the first points simply follow each other).
            let mut pts = path.clone();
            let mut best = (f32::MAX, pts.len());
            if at.len() >= 3 {
                for i in 0..at.len() {
                    let (a, b) = (at[i], at[(i + 1) % at.len()]);
                    let ab = b - a;
                    let t = if ab.length_sq() > 0.0 { ((q - a).dot(ab) / ab.length_sq()).clamp(0.0, 1.0) } else { 0.0 };
                    let dist = (q - (a + ab * t)).length();
                    if dist < best.0 {
                        best = (dist, i + 1);
                    }
                }
            }
            pts.insert(best.1, (new.0.clamp(-0.5, 1.5), new.1.clamp(-0.5, 1.5)));
            actions.push(Action::Run("param.set".into(), json!({ "effect": fid, "key": "maskPath", "value": points_json(&pts) })));
        }
        for (i, c) in at.iter().enumerate() {
            let r = Rect::from_center_size(*c, vec2(11.0, 11.0));
            painter.rect_filled(r, 5.5, Color32::WHITE);
            painter.rect_stroke(r, 5.5, Stroke::new(1.5, T.warn), egui::StrokeKind::Inside);
            let resp = ui.interact(r.expand(2.0), ui.scope_id().with(("mask-pt", fid, i)), Sense::click_and_drag());
            if resp.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Move);
            }
            if resp.drag_started() {
                *drag = Some(start(Kind::Point(i), *c, *c));
            }
            if let (true, Some(d), Some(q)) = (resp.dragged_by(egui::PointerButton::Primary), *drag, resp.interact_pointer_pos())
                && d.kind == Kind::Point(i)
                && let Some(new) = place.back(frame(q))
            {
                let mut pts = path.clone();
                pts[i] = (new.0.clamp(-0.5, 1.5), new.1.clamp(-0.5, 1.5));
                set(actions, "maskPath", points_json(&pts));
            }
            if resp.drag_stopped() && drag.is_some_and(|d| d.kind == Kind::Point(i)) {
                *drag = None;
                actions.push(Action::EndMerge);
            }
            if resp.secondary_clicked() {
                let mut pts = path.clone();
                pts.remove(i);
                actions.push(Action::Run("param.set".into(), json!({ "effect": fid, "key": "maskPath", "value": points_json(&pts) })));
            }
        }
        if path.len() < 3 {
            painter.text(pic.center_top() + vec2(0.0, 10.0), egui::Align2::CENTER_TOP, "Mask path: click the picture to add points (three or more make a shape)", egui::FontId::proportional(12.0), T.warn);
        }
        return true;
    }

    let centre = pos2(pic.left() + (p.num("maskX") as f32) * pic.width(), pic.top() + (p.num("maskY") as f32) * pic.height());
    let (hw, hh) = ((p.num("maskW") as f32) * pic.width() / 2.0, (p.num("maskH") as f32) * pic.height() / 2.0);
    let (sin, cos) = (p.num("maskRot") as f32).to_radians().sin_cos();
    let at = |x: f32, y: f32| centre + vec2(x * cos - y * sin, x * sin + y * cos);
    let corners = [at(-hw, -hh), at(hw, -hh), at(hw, hh), at(-hw, hh)];
    if from == "ellipse" {
        let ring: Vec<Pos2> = (0..64).map(|i| (i as f32 / 64.0 * std::f32::consts::TAU).sin_cos()).map(|(s, c)| at(c * hw, s * hh)).collect();
        painter.add(egui::Shape::closed_line(ring, line));
        painter.add(egui::Shape::closed_line(corners.to_vec(), Stroke::new(1.0, T.warn.gamma_multiply(0.4))));
    } else {
        painter.add(egui::Shape::closed_line(corners.to_vec(), line));
    }
    let knob = at(0.0, -hh - 22.0);
    painter.line_segment([at(0.0, -hh), knob], line);
    let mut handles: Vec<(Rect, Kind, usize)> = corners.iter().enumerate().map(|(i, c)| (Rect::from_center_size(*c, vec2(10.0, 10.0)), Kind::Size, i)).collect();
    handles.push((Rect::from_center_size(knob, vec2(12.0, 12.0)), Kind::Rot, 9));
    let body = ui.interact(Rect::from_points(&corners), ui.scope_id().with(("mask-box", fid)), Sense::click_and_drag()).on_hover_text("Drag to move the mask (Shift locks an axis); corners size it (Shift keeps its proportions); the top handle turns it (Shift snaps to 15°)");
    let mut responses = vec![(body, Kind::Move)];
    for (r, kind, i) in &handles {
        painter.rect_filled(*r, 2.0, if *kind == Kind::Rot { T.warn } else { Color32::WHITE });
        painter.rect_stroke(*r, 2.0, Stroke::new(1.0, T.warn), egui::StrokeKind::Inside);
        let resp = ui.interact(*r, ui.scope_id().with(("mask-h", fid, *i)), Sense::drag());
        if resp.hovered() {
            ui.ctx().set_cursor_icon(if *kind == Kind::Rot { egui::CursorIcon::Alias } else { egui::CursorIcon::ResizeNwSe });
        }
        responses.push((resp, *kind));
    }
    for (resp, kind) in responses {
        if resp.drag_started()
            && let Some(q) = resp.interact_pointer_pos()
        {
            *drag = Some(start(kind, q, centre));
        }
        if let (true, Some(d), Some(q)) = (resp.dragged(), *drag, resp.interact_pointer_pos())
            && d.kind == kind
        {
            match kind {
                Kind::Move => moved(&d, &resp, ui, actions),
                Kind::Size => {
                    let v = q - centre;
                    let (lx, ly) = ((v.x * cos + v.y * sin).abs(), (-v.x * sin + v.y * cos).abs());
                    let (mut nw, mut nh) = (2.0 * lx as f64 / pic.width() as f64, 2.0 * ly as f64 / pic.height() as f64);
                    if shift {
                        let f = (v.length() / d.d0) as f64;
                        (nw, nh) = (d.w * f, d.h * f);
                    }
                    set(actions, "maskW", json!(round(nw, 0.001).clamp(0.0, 2.0)));
                    set(actions, "maskH", json!(round(nh, 0.001).clamp(0.0, 2.0)));
                }
                Kind::Rot => {
                    let mut deg = d.rot + (((q.y - centre.y).atan2(q.x - centre.x) - d.a0) as f64).to_degrees();
                    deg = (deg + 180.0).rem_euclid(360.0) - 180.0;
                    set(actions, "maskRot", json!(round(deg, if shift { 15.0 } else { 1.0 }).clamp(-180.0, 180.0)));
                }
                Kind::Point(_) => {}
            }
        }
        if resp.drag_stopped() && drag.is_some_and(|d| d.kind == kind) {
            *drag = None;
            actions.push(Action::EndMerge);
        }
    }
    true
}

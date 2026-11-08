//! The node editor (Nodes.tsx), in the monitor area: the selected clip's graph, or the comp's final graph on the
//! rack's Comp tab. Interaction follows Blender's node editor (its behaviour, not its code):
//! - left-drag a node to move it (the selection moves together); drop a lone node on a wire to insert it;
//! - left-drag from an output socket (right) to an input socket (left) to wire them; left-drag from a wired input
//!   to pick its wire up (drop it on nothing to remove it);
//! - left-drag on empty space box-selects, Shift adds; Ctrl + right-drag cuts the wires it crosses;
//! - Shift+A adds a node at the pointer, X or Delete removes the selection, Home frames everything, N toggles the
//!   side panel with the selected node's settings;
//! - middle-drag pans, the wheel zooms around the pointer (Ctrl / Shift + wheel pan).

use crate::rack;
use crate::theme::T;
use crate::{Action, Snap};
use eframe::egui::{self, Color32, CornerRadius, FontId, Pos2, Rect, Sense, Stroke, Vec2, pos2, vec2};
use serde_json::{Value, json};

const W: f32 = 160.0;
const HEAD: f32 = 24.0;
const PORT: f32 = 22.0;
const SOCKET: f32 = 6.0;

fn kind_label(k: &str) -> &'static str {
    match k {
        "source" => "Source",
        "mix" => "Base mix",
        "stack" => "Stack",
        "blend" => "Blend",
        "key" => "Key",
        "delay" => "Delay",
        _ => "Output",
    }
}

fn kind_tip(k: &str) -> &'static str {
    match k {
        "source" => "Source: media from the bin, the tracks below (or the composite, in a final graph)",
        "mix" => "Base mix: combines its inputs with one of the base-mix modes",
        "stack" => "Stack: an effect chain. Port 0 is the image; ports 1… are the sources its effects can pick",
        "blend" => "Blend: lays input 1 over input 0 with a blend mode and opacity",
        "key" => "Key: uses input 1 (its alpha or brightness) as a matte that cuts input 0",
        "delay" => "Delay: input 0 as it was some frames ago (blend it back for echoes and trails)",
        _ => "Output: the result",
    }
}

/// Header colours by category, as node editors colour them: inputs, filters, colour ops, time, output.
fn kind_colour(k: &str) -> Color32 {
    match k {
        "source" => Color32::from_rgb(120, 52, 52),
        "stack" => Color32::from_rgb(44, 96, 110),
        "mix" | "blend" | "key" => Color32::from_rgb(110, 98, 44),
        "delay" => Color32::from_rgb(82, 60, 120),
        _ => Color32::from_rgb(70, 40, 40),
    }
}

fn fixed_ports(k: &str) -> Option<usize> {
    match k {
        "source" => Some(0),
        "blend" | "key" => Some(2),
        "delay" | "output" => Some(1),
        _ => None,
    }
}

/// Input ports to draw: the fixed count, or (mix, stack) one past the highest wired port.
fn port_count(g: &Value, n: &Value) -> usize {
    let kind = n["kind"].as_str().unwrap_or("");
    if n["linked"] == true && kind == "mix" {
        return 0;
    }
    if let Some(f) = fixed_ports(kind) {
        return f;
    }
    let used = commands::doc::inputs_of(g, n["id"].as_str().unwrap_or("")).len();
    (used + 1).max(if kind == "stack" { 2 } else { 1 })
}

fn height(count: usize) -> f32 {
    HEAD + 30.0 + count.max(1) as f32 * PORT
}

#[derive(Clone)]
enum Drag {
    /// Moving the selection: where each node started, and where the pointer went down (graph coordinates).
    Move { from: Pos2, start: Vec<(String, Pos2)> },
    /// A wire from a node's output, to the pointer.
    Link { from: String, key: String },
    Box { a: Pos2 },
    Cut { pts: Vec<Pos2> },
}

pub struct View {
    pan: Vec2,
    zoom: f32,
    /// The graph the view was last framed for.
    framed: Option<String>,
    pub sel: Vec<String>,
    drag: Option<Drag>,
    /// The add menu (Shift+A): where it opened, in graph coordinates, and on screen.
    add: Option<(Pos2, Pos2)>,
    panel: bool,
    /// The pointer is over the editor (the timeline's keys stay off).
    pub hovered: bool,
}

impl Default for View {
    fn default() -> Self {
        View { pan: vec2(20.0, 20.0), zoom: 1.0, framed: None, sel: vec![], drag: None, add: None, panel: true, hovered: false }
    }
}

/// Sample a wire (a cubic from an output to an input) for drawing and hit tests.
fn wire_points(a: Pos2, b: Pos2) -> [Pos2; 4] {
    let dx = ((b.x - a.x).abs() / 2.0).max(40.0);
    [a, pos2(a.x + dx, a.y), pos2(b.x - dx, b.y), b]
}

fn sample(p: [Pos2; 4], n: usize) -> Vec<Pos2> {
    (0..=n)
        .map(|i| {
            let t = i as f32 / n as f32;
            let u = 1.0 - t;
            let c = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
            pos2(c[0] * p[0].x + c[1] * p[1].x + c[2] * p[2].x + c[3] * p[3].x, c[0] * p[0].y + c[1] * p[1].y + c[2] * p[2].y + c[3] * p[3].y)
        })
        .collect()
}

fn segments_cross(a: Pos2, b: Pos2, c: Pos2, d: Pos2) -> bool {
    let cross = |o: Pos2, p: Pos2, q: Pos2| (p.x - o.x) * (q.y - o.y) - (p.y - o.y) * (q.x - o.x);
    let (d1, d2, d3, d4) = (cross(c, d, a), cross(c, d, b), cross(a, b, c), cross(a, b, d));
    (d1 > 0.0) != (d2 > 0.0) && (d3 > 0.0) != (d4 > 0.0)
}

fn dist_to_polyline(p: Pos2, pts: &[Pos2]) -> f32 {
    pts.windows(2)
        .map(|w| {
            let (a, b) = (w[0], w[1]);
            let ab = b - a;
            let t = ((p - a).dot(ab) / ab.length_sq().max(1e-6)).clamp(0.0, 1.0);
            (a + ab * t - p).length()
        })
        .fold(f32::MAX, f32::min)
}

impl View {
    fn to_screen(&self, origin: Pos2, p: Pos2) -> Pos2 {
        origin + self.pan + p.to_vec2() * self.zoom
    }
    fn to_graph(&self, origin: Pos2, p: Pos2) -> Pos2 {
        ((p - origin - self.pan) / self.zoom).to_pos2()
    }

    /// The node editor for `owner` (a clip id, or final:<compId>) and its graph (None: offer to make one).
    pub fn show(&mut self, ui: &mut egui::Ui, s: &Snap, owner: Option<(String, Option<Value>)>, rk: &mut rack::View, actions: &mut Vec<Action>) {
        let Some((owner, graph)) = owner else {
            ui.centered_and_justified(|ui| ui.label(egui::RichText::new("Select a clip to see its nodes.").color(T.dim)));
            return;
        };
        let final_graph = owner.starts_with("final:");
        let Some(g) = graph else {
            ui.vertical_centered(|ui| {
                ui.add_space(ui.available_height() / 3.0);
                ui.label(egui::RichText::new(if final_graph { "The final chain has no node graph." } else { "Nodes are optional: add a graph around this clip to branch, blend, key or delay it. Its sources, base mix and chain stay in the rack." }).color(T.dim));
                if ui.button("Open as nodes").on_hover_text("Add a node graph around it (it looks exactly the same until you wire extra nodes)").clicked() {
                    let (name, args) = if final_graph { ("final.toGraph", json!({ "comp": owner.trim_start_matches("final:") })) } else { ("clip.toGraph", json!({ "clip": owner })) };
                    actions.push(Action::Run(name.into(), args));
                }
            });
            return;
        };
        let nodes: Vec<Value> = g["nodes"].as_array().cloned().unwrap_or_default();
        let edges: Vec<Value> = g["edges"].as_array().cloned().unwrap_or_default();
        self.sel.retain(|id| nodes.iter().any(|n| n["id"] == id.as_str()));

        // Toolbar.
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(if final_graph { "Final graph" } else { "Clip graph" }).strong());
            ui.label(egui::RichText::new("Shift+A add · drag sockets to wire · Ctrl+right-drag cuts · X deletes · Home frames · N panel").small().color(T.dim));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("Remove graph").on_hover_text("Back to a plain clip (once there are no extra nodes left)").clicked() {
                    let (name, args) = if final_graph { ("final.toStack", json!({ "comp": owner.trim_start_matches("final:") })) } else { ("clip.toStack", json!({ "clip": owner })) };
                    actions.push(Action::Run(name.into(), args));
                }
                if ui.selectable_label(self.panel, "N panel").clicked() {
                    self.panel = !self.panel;
                }
                if ui.button("Add…").on_hover_text("Add a node (Shift+A over the editor)").clicked() {
                    let r = ui.max_rect();
                    self.add = Some((pos2(40.0, 40.0), pos2(r.left() + 40.0, r.bottom() + 8.0)));
                }
            });
        });

        let full = ui.available_rect_before_wrap();
        let canvas = if self.panel { Rect::from_min_max(full.min, pos2(full.right() - 260.0, full.bottom())) } else { full };
        let resp = ui.allocate_rect(canvas, Sense::click_and_drag());
        let origin = canvas.min;
        self.hovered = resp.hovered();
        let painter = ui.painter_at(canvas);

        // Frame everything the first time a graph shows.
        let home = resp.hovered() && ui.input(|i| i.key_pressed(egui::Key::Home));
        if self.framed.as_deref() != Some(owner.as_str()) || home {
            self.framed = Some(owner.clone());
            self.frame_all(&nodes, &g, canvas);
        }

        // Navigation: middle-drag pans, the wheel zooms around the pointer, Ctrl / Shift + wheel pan.
        if resp.dragged_by(egui::PointerButton::Middle) {
            self.pan += resp.drag_delta();
        }
        if resp.hovered() {
            let (wheel, mods, hover) = ui.input(|i| (i.smooth_scroll_delta, i.modifiers, i.pointer.hover_pos()));
            if wheel.y != 0.0 {
                if mods.ctrl || mods.command {
                    self.pan.x += wheel.y;
                } else if mods.shift {
                    self.pan.y += wheel.y;
                } else if let Some(p) = hover {
                    let z = (self.zoom * 1.0015f32.powf(wheel.y)).clamp(0.2, 3.0);
                    let at = self.to_graph(origin, p);
                    self.zoom = z;
                    self.pan = p - origin - at.to_vec2() * z;
                }
            }
        }

        // Where everything is on screen (the selection follows a move drag).
        let pointer = ui.input(|i| i.pointer.hover_pos());
        let offset = match (&self.drag, pointer) {
            (Some(Drag::Move { from, .. }), Some(p)) => self.to_graph(origin, p) - *from,
            _ => Vec2::ZERO,
        };
        let place = |n: &Value| -> Rect {
            let id = n["id"].as_str().unwrap_or("");
            let mut p = pos2(n["x"].as_f64().unwrap_or(0.0) as f32, n["y"].as_f64().unwrap_or(0.0) as f32);
            if matches!(self.drag, Some(Drag::Move { .. })) && self.sel.iter().any(|x| x == id) {
                p = pos2((p.x + offset.x).max(0.0), (p.y + offset.y).max(0.0));
            }
            let a = self.to_screen(origin, p);
            Rect::from_min_size(a, vec2(W, height(port_count(&g, n))) * self.zoom)
        };
        let rects: Vec<(String, Rect, &Value)> = nodes.iter().map(|n| (n["id"].as_str().unwrap_or("").to_string(), place(n), n)).collect();
        let rect_of = |id: &str| rects.iter().find(|(i, _, _)| i == id).map(|(_, r, _)| *r);
        let z = self.zoom;
        let in_at = |r: Rect, i: usize| pos2(r.left(), r.top() + (HEAD + 12.0 + i as f32 * PORT) * z);
        let out_at = |r: Rect| pos2(r.right(), r.top() + (HEAD + 12.0) * z);
        let wire_of = |e: &Value| -> Option<[Pos2; 4]> {
            let (a, b) = (rect_of(e["from"].as_str()?)?, rect_of(e["to"].as_str()?)?);
            Some(wire_points(out_at(a), in_at(b, e["port"].as_u64().unwrap_or(0) as usize)))
        };
        // Hit tests (topmost node last drawn, so search from the end).
        let out_socket = |p: Pos2| rects.iter().rev().find(|(_, r, n)| n["kind"] != "output" && (out_at(*r) - p).length() <= SOCKET * z + 4.0).map(|(i, _, _)| i.clone());
        let in_socket = |p: Pos2| {
            rects.iter().rev().find_map(|(i, r, n)| (0..port_count(&g, n)).find(|&k| (in_at(*r, k) - p).length() <= SOCKET * z + 4.0).map(|k| (i.clone(), k)))
        };
        let node_at = |p: Pos2| rects.iter().rev().find(|(_, r, _)| r.contains(p)).map(|(i, _, _)| i.clone());

        // Background: dots every 20 units.
        painter.rect_filled(canvas, 0.0, T.bg);
        let step = 20.0 * z;
        if step > 6.0 {
            let (sx, sy) = ((origin.x + self.pan.x).rem_euclid(step), (origin.y + self.pan.y).rem_euclid(step));
            let mut y = canvas.top() + sy;
            while y < canvas.bottom() {
                let mut x = canvas.left() + sx;
                while x < canvas.right() {
                    painter.circle_filled(pos2(x, y), 1.0, T.line);
                    x += step;
                }
                y += step;
            }
        }

        // Starting a drag (from where the button went down).
        let mods = ui.input(|i| i.modifiers);
        if resp.drag_started_by(egui::PointerButton::Primary) {
            if let Some(p) = ui.input(|i| i.pointer.press_origin()) {
                let key = format!("nodes:{}", s.rev);
                if let Some(from) = out_socket(p) {
                    self.drag = Some(Drag::Link { from, key });
                } else if let Some((to, port)) = in_socket(p) {
                    // A wired input: pick its wire up.
                    if let Some(e) = edges.iter().find(|e| e["to"] == to.as_str() && e["port"].as_u64() == Some(port as u64)) {
                        actions.push(Action::Merged("node.disconnect".into(), json!({ "to": to, "port": port }), key.clone()));
                        self.drag = Some(Drag::Link { from: e["from"].as_str().unwrap_or("").to_string(), key });
                    }
                } else if let Some(id) = node_at(p) {
                    if !self.sel.contains(&id) {
                        if !mods.shift {
                            self.sel.clear();
                        }
                        self.sel.push(id);
                    }
                    let start = nodes.iter().filter(|n| self.sel.iter().any(|x| n["id"] == x.as_str())).map(|n| (n["id"].as_str().unwrap_or("").to_string(), pos2(n["x"].as_f64().unwrap_or(0.0) as f32, n["y"].as_f64().unwrap_or(0.0) as f32))).collect();
                    self.drag = Some(Drag::Move { from: self.to_graph(origin, p), start });
                } else {
                    if !mods.shift {
                        self.sel.clear();
                    }
                    self.drag = Some(Drag::Box { a: p });
                }
            }
        }
        if resp.drag_started_by(egui::PointerButton::Secondary) && (mods.ctrl || mods.command) {
            self.drag = Some(Drag::Cut { pts: ui.input(|i| i.pointer.press_origin()).into_iter().collect() });
        }
        if let (Some(Drag::Cut { pts }), Some(p)) = (&mut self.drag, pointer) {
            if pts.last().is_none_or(|l| (*l - p).length() > 4.0) {
                pts.push(p);
            }
        }
        // Clicks: select (Shift toggles), or clear on empty space.
        if resp.clicked() {
            if let Some(p) = resp.interact_pointer_pos() {
                match node_at(p) {
                    Some(id) if mods.shift => {
                        if let Some(i) = self.sel.iter().position(|x| *x == id) {
                            self.sel.remove(i);
                        } else {
                            self.sel.push(id);
                        }
                    }
                    Some(id) => self.sel = vec![id],
                    None => self.sel.clear(),
                }
                self.add = None;
            }
        }

        // Wires.
        let wire_stroke = Stroke::new(2.0 * z.max(0.6), Color32::from_gray(150));
        let mut insert_target: Option<Value> = None;
        let lone_move = match &self.drag {
            Some(Drag::Move { start, .. }) if start.len() == 1 => {
                let id = &start[0].0;
                let wired = edges.iter().any(|e| e["from"] == id.as_str() || e["to"] == id.as_str());
                let kind = nodes.iter().find(|n| n["id"] == id.as_str()).and_then(|n| n["kind"].as_str()).unwrap_or("");
                (!wired && !matches!(kind, "source" | "output")).then(|| id.clone())
            }
            _ => None,
        };
        for e in &edges {
            let Some(w) = wire_of(e) else { continue };
            let pts = sample(w, 24);
            // A lone node dragged over a wire would go in it (Blender's auto-insert): highlight that wire.
            let hot = lone_move.as_ref().and_then(|id| rect_of(id)).is_some_and(|r| dist_to_polyline(r.center(), &pts) < 18.0 * z.max(0.5));
            if hot && insert_target.is_none() {
                insert_target = Some(e.clone());
            }
            painter.add(egui::Shape::line(pts, if hot { Stroke::new(3.0, T.accent) } else { wire_stroke }));
        }
        if let (Some(Drag::Link { from, .. }), Some(p)) = (&self.drag, pointer) {
            if let Some(a) = rect_of(from) {
                painter.add(egui::Shape::line(sample(wire_points(out_at(a), p), 24), Stroke::new(2.0, T.accent)));
            }
        }

        // Nodes.
        let font = FontId::proportional(12.0 * z.clamp(0.6, 1.4));
        let small = FontId::proportional(11.0 * z.clamp(0.6, 1.4));
        for (id, r, n) in &rects {
            let kind = n["kind"].as_str().unwrap_or("");
            let selected = self.sel.contains(id);
            let round = CornerRadius::same((6.0 * z) as u8);
            painter.rect_filled(r.translate(vec2(2.0, 3.0)), round, Color32::from_black_alpha(80));
            painter.rect_filled(*r, round, T.raised);
            let head = Rect::from_min_size(r.min, vec2(r.width(), HEAD * z));
            painter.rect_filled(head, CornerRadius { nw: round.nw, ne: round.ne, sw: 0, se: 0 }, kind_colour(kind));
            let title = if n["linked"] == true {
                if kind == "mix" { "Clip" } else if final_graph { "Final chain" } else { "Clip chain" }
            } else {
                kind_label(kind)
            };
            painter.text(head.left_center() + vec2(8.0 * z, 0.0), egui::Align2::LEFT_CENTER, title, font.clone(), Color32::WHITE);
            painter.rect_stroke(*r, round, if selected { Stroke::new(2.0, Color32::from_rgb(255, 170, 60)) } else { Stroke::new(1.0, T.line) }, egui::StrokeKind::Outside);
            painter.text(pos2(r.left() + 8.0 * z, r.bottom() - 8.0 * z), egui::Align2::LEFT_BOTTOM, summary(s, n, final_graph), small.clone(), T.dim);
            let ins = commands::doc::inputs_of(&g, id);
            for k in 0..port_count(&g, n) {
                let c = in_at(*r, k);
                let wired = ins.get(k).is_some_and(Option::is_some);
                painter.circle(c, SOCKET * z, if wired { Color32::from_rgb(200, 200, 90) } else { T.panel }, Stroke::new(1.5, Color32::from_rgb(200, 200, 90)));
                let label = match (kind, k) {
                    ("stack", 0) | ("mix", _) | ("delay", 0) | ("output", 0) => "image".to_string(),
                    ("stack", k) => format!("source {k}"),
                    ("blend", 0) => "under".into(),
                    ("blend", _) => "over".into(),
                    ("key", 0) => "image".into(),
                    ("key", _) => "matte".into(),
                    _ => String::new(),
                };
                painter.text(c + vec2(10.0 * z, 0.0), egui::Align2::LEFT_CENTER, label, small.clone(), T.text);
            }
            if kind != "output" {
                painter.circle(out_at(*r), SOCKET * z, Color32::from_rgb(200, 200, 90), Stroke::new(1.5, Color32::from_rgb(230, 230, 140)));
            }
        }
        if let Some(h) = pointer.filter(|p| canvas.contains(*p)).and_then(node_at) {
            if self.drag.is_none() {
                let kind = nodes.iter().find(|n| n["id"] == h.as_str()).and_then(|n| n["kind"].as_str()).unwrap_or("");
                resp.clone().on_hover_text_at_pointer(kind_tip(kind));
            }
        }

        // Box and cut overlays.
        match (&self.drag, pointer) {
            (Some(Drag::Box { a }), Some(p)) => {
                let r = Rect::from_two_pos(*a, p);
                painter.rect(r, 0.0, T.accent.gamma_multiply(0.12), Stroke::new(1.0, T.accent), egui::StrokeKind::Inside);
            }
            (Some(Drag::Cut { pts }), _) if pts.len() > 1 => {
                painter.add(egui::Shape::dashed_line(pts, Stroke::new(1.5, Color32::from_rgb(255, 90, 90)), 6.0, 4.0));
            }
            _ => {}
        }

        // Finishing a drag.
        let released = ui.input(|i| i.pointer.any_released());
        if released {
            if let Some(d) = self.drag.take() {
                let p = pointer.unwrap_or_default();
                match d {
                    Drag::Move { from, start } => {
                        let delta = self.to_graph(origin, p) - from;
                        if delta.length() > 0.5 {
                            let key = format!("nodes-move:{}", s.rev);
                            for (id, at) in &start {
                                actions.push(Action::Merged("node.move".into(), json!({ "node": id, "x": (at.x + delta.x).max(0.0).round(), "y": (at.y + delta.y).max(0.0).round() }), key.clone()));
                            }
                            if let (Some(e), Some(id)) = (&insert_target, &lone_move) {
                                actions.push(Action::Merged("node.connect".into(), json!({ "from": e["from"], "to": id, "port": 0 }), key.clone()));
                                actions.push(Action::Merged("node.connect".into(), json!({ "from": id, "to": e["to"], "port": e["port"] }), key.clone()));
                            }
                            actions.push(Action::EndMerge);
                        }
                    }
                    Drag::Link { from, key } => {
                        // On an input socket, or on a node's body: its first free input.
                        let target = in_socket(p).or_else(|| {
                            let id = node_at(p)?;
                            let n = nodes.iter().find(|n| n["id"] == id.as_str())?;
                            let ins = commands::doc::inputs_of(&g, &id);
                            (0..port_count(&g, n)).find(|&k| ins.get(k).is_none_or(Option::is_none)).map(|k| (id, k))
                        });
                        if let Some((to, port)) = target.filter(|(to, _)| *to != from) {
                            actions.push(Action::Merged("node.connect".into(), json!({ "from": from, "to": to, "port": port }), key));
                        }
                        actions.push(Action::EndMerge);
                    }
                    Drag::Box { a } => {
                        let r = Rect::from_two_pos(a, p);
                        for (id, nr, _) in &rects {
                            if r.intersects(*nr) && !self.sel.contains(id) {
                                self.sel.push(id.clone());
                            }
                        }
                    }
                    Drag::Cut { pts } => {
                        let key = format!("nodes-cut:{}", s.rev);
                        for e in &edges {
                            let Some(w) = wire_of(e) else { continue };
                            let wp = sample(w, 24);
                            if pts.windows(2).any(|c| wp.windows(2).any(|x| segments_cross(c[0], c[1], x[0], x[1]))) {
                                actions.push(Action::Merged("node.disconnect".into(), json!({ "to": e["to"], "port": e["port"] }), key.clone()));
                            }
                        }
                        actions.push(Action::EndMerge);
                    }
                }
            }
        }

        // Keys over the editor.
        if resp.hovered() && !ui.ctx().egui_wants_keyboard_input() {
            let (add, del, n) = ui.input(|i| (i.key_pressed(egui::Key::A) && i.modifiers.shift, i.key_pressed(egui::Key::X) || i.key_pressed(egui::Key::Delete), i.key_pressed(egui::Key::N) && i.modifiers.is_none()));
            if add {
                if let Some(p) = pointer {
                    self.add = Some((self.to_graph(origin, p), p));
                }
            }
            if n {
                self.panel = !self.panel;
            }
            if del {
                let key = format!("nodes-del:{}", s.rev);
                for id in self.sel.drain(..) {
                    let n = nodes.iter().find(|n| n["id"] == id.as_str());
                    if n.is_some_and(|n| n["kind"] != "output" && n["linked"] != true) {
                        actions.push(Action::Merged("node.remove".into(), json!({ "node": id }), key.clone()));
                    }
                }
                actions.push(Action::EndMerge);
            }
        }

        self.add_menu(ui.ctx(), s, &owner, final_graph, actions);

        // The side panel: the selected node's settings.
        if self.panel {
            let side = Rect::from_min_max(pos2(canvas.right(), full.top()), full.max);
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(side.shrink2(vec2(8.0, 4.0))));
            egui::ScrollArea::vertical().id_salt("nodepanel").show(&mut child, |ui| {
                let one = (self.sel.len() == 1).then(|| self.sel[0].clone()).and_then(|id| nodes.iter().find(|n| n["id"] == id.as_str()).cloned());
                match one {
                    Some(n) => self.node_panel(ui, s, &g, &n, final_graph, rk, actions),
                    None => {
                        ui.label(egui::RichText::new(if self.sel.is_empty() { "Select a node to edit it." } else { "Several nodes selected." }).color(T.dim));
                    }
                }
            });
        }
    }

    fn frame_all(&mut self, nodes: &[Value], g: &Value, r: Rect) {
        if nodes.is_empty() {
            return;
        }
        let x0 = nodes.iter().map(|n| n["x"].as_f64().unwrap_or(0.0) as f32).fold(f32::MAX, f32::min);
        let y0 = nodes.iter().map(|n| n["y"].as_f64().unwrap_or(0.0) as f32).fold(f32::MAX, f32::min);
        let x1 = nodes.iter().map(|n| n["x"].as_f64().unwrap_or(0.0) as f32 + W).fold(f32::MIN, f32::max);
        let y1 = nodes.iter().map(|n| n["y"].as_f64().unwrap_or(0.0) as f32 + height(port_count(g, n))).fold(f32::MIN, f32::max);
        let z = ((r.width() - 60.0) / (x1 - x0).max(1.0)).min((r.height() - 60.0) / (y1 - y0).max(1.0)).clamp(0.2, 1.5);
        self.zoom = z;
        self.pan = vec2((r.width() - (x1 - x0) * z) / 2.0 - x0 * z, (r.height() - (y1 - y0) * z) / 2.0 - y0 * z);
    }

    /// Shift+A: categories of nodes, added where the menu opened.
    fn add_menu(&mut self, ctx: &egui::Context, s: &Snap, owner: &str, final_graph: bool, actions: &mut Vec<Action>) {
        let Some((at, screen)) = self.add else { return };
        let mut close = false;
        let add = |kind: &str, set: Option<Value>| {
            let mut a = json!({ "graph": owner, "kind": kind, "x": at.x.round(), "y": at.y.round() });
            if let Some(v) = set {
                a["set"] = v;
            }
            Action::Run("node.add".into(), a)
        };
        let area = egui::Area::new(egui::Id::unique("node-add")).fixed_pos(screen).order(egui::Order::Foreground).show(ctx, |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.set_min_width(170.0);
                ui.label(egui::RichText::new("Add").strong());
                ui.menu_button("Input", |ui| {
                    let first = if final_graph { ("The composite", json!({ "composite": true })) } else { ("Tracks below", json!({ "below": true })) };
                    if ui.button(first.0).clicked() {
                        actions.push(add("source", Some(json!({ "source": first.1 }))));
                        close = true;
                    }
                    for m in s.project["media"].as_array().into_iter().flatten().filter(|m| !(m["audio"].is_object() && m["video"].is_null())) {
                        if ui.button(m["name"].as_str().unwrap_or("media")).clicked() {
                            actions.push(add("source", Some(json!({ "source": { "media": m["id"] } }))));
                            close = true;
                        }
                    }
                });
                for (cat, kinds) in [("Filter", vec!["stack"]), ("Colour", vec!["mix", "blend", "key"]), ("Time", vec!["delay"])] {
                    ui.menu_button(cat, |ui| {
                        for k in kinds {
                            if ui.button(kind_label(k)).on_hover_text(kind_tip(k)).clicked() {
                                actions.push(add(k, None));
                                close = true;
                            }
                        }
                    });
                }
            });
        });
        let outside = ctx.input(|i| i.pointer.any_pressed()) && !area.response.contains_pointer() && !ctx.any_popup_open();
        if close || outside || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.add = None;
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn node_panel(&mut self, ui: &mut egui::Ui, s: &Snap, g: &Value, n: &Value, final_graph: bool, rk: &mut rack::View, actions: &mut Vec<Action>) {
        let nid = n["id"].as_str().unwrap_or("").to_string();
        let kind = n["kind"].as_str().unwrap_or("");
        crate::theme::heading(ui, if n["linked"] == true { "The clip itself" } else { kind_label(kind) });
        ui.label(egui::RichText::new(kind_tip(kind)).small().color(T.dim));
        ui.separator();
        let set = |o: Value| Action::Run("node.set".into(), json!({ "node": nid, "set": o }));
        match kind {
            "source" => {
                let cur = &n["source"];
                let mut options: Vec<(String, Value)> = vec![if final_graph { ("The composite".into(), json!({ "composite": true })) } else { ("Tracks below".into(), json!({ "below": true })) }];
                options.extend(s.project["media"].as_array().into_iter().flatten().filter(|m| !(m["audio"].is_object() && m["video"].is_null())).map(|m| (m["name"].as_str().unwrap_or("").to_string(), json!({ "media": m["id"] }))));
                options.extend(s.project["comps"].as_array().into_iter().flatten().filter(|c| c["id"] != s.comp["id"]).map(|c| (format!("Comp: {}", c["name"].as_str().unwrap_or("")), json!({ "comp": c["id"] }))));
                let label = options.iter().find(|(_, v)| v == cur).map_or("?".to_string(), |(l, _)| l.clone());
                egui::ComboBox::from_id_salt(("nsrc", &nid)).selected_text(label).width(200.0).show_ui(ui, |ui| {
                    for (l, v) in &options {
                        if ui.selectable_label(v == cur, l).clicked() && v != cur {
                            actions.push(set(json!({ "source": v })));
                        }
                    }
                });
            }
            "blend" => {
                let b = n["blend"].as_str().unwrap_or("normal").to_string();
                egui::ComboBox::from_id_salt(("nblend", &nid)).selected_text(&b).show_ui(ui, |ui| {
                    for m in ["normal", "screen", "multiply", "difference", "exclusion", "overlay", "hard-light", "lighter", "hue", "color-dodge"] {
                        if ui.selectable_label(b == m, m).clicked() && b != m {
                            actions.push(set(json!({ "blend": m })));
                        }
                    }
                });
                let old = n["opacity"].as_f64().unwrap_or(1.0);
                let mut v = old;
                let r = ui.add(egui::Slider::new(&mut v, 0.0..=1.0).step_by(0.01).text("Opacity"));
                let v = (v * 100.0).round() / 100.0;
                if rack::by_user(&r) && v != old {
                    actions.push(Action::Merged("node.set".into(), json!({ "node": nid, "set": { "opacity": engine::params::num_value(v) } }), format!("nop:{nid}")));
                }
                if r.drag_stopped() || r.lost_focus() {
                    actions.push(Action::EndMerge);
                }
            }
            "key" => {
                let k = n["key"].as_str().unwrap_or("alpha").to_string();
                egui::ComboBox::from_id_salt(("nkey", &nid)).selected_text(&k).show_ui(ui, |ui| {
                    for m in ["alpha", "luma", "inverse alpha", "inverse luma"] {
                        if ui.selectable_label(k == m, m).clicked() && k != m {
                            actions.push(set(json!({ "key": m })));
                        }
                    }
                });
            }
            "delay" => {
                let old = n["frames"].as_i64().unwrap_or(4);
                let mut f = old;
                let r = ui.add(egui::DragValue::new(&mut f).range(0..=240).suffix(" frames back"));
                if rack::by_user(&r) && f != old {
                    actions.push(Action::Merged("node.set".into(), json!({ "node": nid, "set": { "frames": f } }), format!("ndelay:{nid}")));
                }
                if r.drag_stopped() || r.lost_focus() {
                    actions.push(Action::EndMerge);
                }
            }
            _ => {}
        }
        let sources = commands::doc::inputs_of(g, &nid).len().max(1);
        rk.node_settings(ui, s, n, sources, actions);
    }
}

/// A node's one-line summary.
fn summary(s: &Snap, n: &Value, final_graph: bool) -> String {
    let fx = |c: &Value| {
        let names: Vec<&str> = c.as_array().into_iter().flatten().map(|f| engine::effects::effect(f["type"].as_str().unwrap_or("")).map_or("?", |d| d.label)).collect();
        if names.is_empty() { "empty".to_string() } else { names.join(" › ") }
    };
    let mut out = match n["kind"].as_str().unwrap_or("") {
        "source" => {
            let src = &n["source"];
            if src.get("composite").is_some() {
                "the composite".into()
            } else if src.get("below").is_some() {
                "tracks below".into()
            } else if let Some(m) = src["media"].as_str() {
                s.media(m).and_then(|m| m["name"].as_str()).unwrap_or(m).to_string()
            } else {
                "comp".into()
            }
        }
        "mix" if n["linked"] == true => "the clip's sources".into(),
        "mix" => n["base"]["mode"].as_str().unwrap_or("single").to_string(),
        "stack" if n["linked"] == true => {
            if final_graph { fx(&s.comp["finalChain"]) } else { s.selected_clip().map_or("the clip's chain".into(), |(_, k)| fx(&k["chain"])) }
        }
        "stack" => fx(&n["chain"]),
        "blend" => format!("{} · {}%", n["blend"].as_str().unwrap_or("normal"), (n["opacity"].as_f64().unwrap_or(1.0) * 100.0).round()),
        "key" => format!("{} matte", n["key"].as_str().unwrap_or("alpha")),
        "delay" => format!("{} frames back", n["frames"].as_i64().unwrap_or(0)),
        _ => "the result".into(),
    };
    if out.chars().count() > 24 {
        out = out.chars().take(23).collect::<String>() + "…";
    }
    out
}

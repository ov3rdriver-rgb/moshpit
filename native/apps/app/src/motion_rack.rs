//! The rack's motion section: with a clip of a motion comp selected, its layers (add text, shapes, solids and
//! nulls; pick, rename, show/hide, reorder, duplicate, delete) and the picked layer's properties, generated from
//! EffectCraft's property tree as the rest of the rack is generated from our schemas: transform, text, shape
//! contents and effects (EffectCraft's library), each with a key toggle at the playhead and an expression.
//!
//! Every edit goes through `motion::edit` on the comp's document and back with `media.motion` (one undo step; a
//! drag is one step), so the monitor draws it at once.

use crate::theme::{self, T};
use crate::{Action, Snap};
use eframe::egui::{self, Color32, RichText};
use motion::keyframe::{Justify, Value};
use motion::edit::{self, Op, Row};
use serde_json::{Value as Json, json};
use std::sync::Arc;

#[derive(Default)]
pub struct State {
    /// The document last parsed, by the media item's hash.
    cache: Option<(String, Arc<motion::Project>)>,
    /// The picked layer.
    layer: Option<u64>,
    /// The effect search text, a layer being renamed, and expressions being typed (by property).
    find: String,
    rename: Option<(u64, String)>,
    exprs: std::collections::HashMap<u64, String>,
    /// The drag under way (its merge key).
    drag: Option<String>,
}

/// The motion comp a clip draws, if its first source is one.
pub fn media_of<'a>(s: &'a Snap, clip: &Json) -> Option<&'a Json> {
    let id = clip["sources"].as_array()?.first()?["media"].as_str()?;
    s.project["media"].as_array()?.iter().find(|m| m["id"] == id && m["origin"] == "motion")
}

/// The clip's time at the playhead in its motion comp (seconds).
fn local_time(s: &Snap, clip: &Json) -> f64 {
    let fps = s.comp["fps"].as_f64().unwrap_or(30.0).max(1.0);
    let src_in = clip["sources"][0]["in"].as_f64().unwrap_or(0.0);
    ((s.frame - clip["start"].as_f64().unwrap_or(0.0)) / fps + src_in).max(0.0)
}

/// The comp frame showing a motion comp time.
fn comp_frame(s: &Snap, clip: &Json, t: f64) -> f64 {
    let fps = s.comp["fps"].as_f64().unwrap_or(30.0).max(1.0);
    let src_in = clip["sources"][0]["in"].as_f64().unwrap_or(0.0);
    (clip["start"].as_f64().unwrap_or(0.0) + (t - src_in) * fps).round()
}

impl State {
    fn project(&mut self, m: &Json) -> Option<Arc<motion::Project>> {
        let hash = m["hash"].as_str().unwrap_or("").to_string();
        if self.cache.as_ref().is_none_or(|(h, _)| *h != hash) {
            let p = motion::project_of(&m["motion"]).ok()?;
            self.cache = Some((hash, Arc::new(p)));
        }
        self.cache.as_ref().map(|(_, p)| p.clone())
    }

    /// Apply `op` and write the document back: `merge` keeps a drag in one undo step.
    fn run(&mut self, m: &Json, op: Op, merge: Option<String>, actions: &mut Vec<Action>) -> Option<u64> {
        let mut p = (*self.project(m)?).clone();
        let made = match edit::apply(&mut p, &op) {
            Ok(r) => r,
            Err(e) => {
                actions.push(Action::Status(format!("Motion: {e}")));
                return None;
            }
        };
        let doc = motion::doc_of(&p, m["motion"]["dir"].as_str());
        let id = m["id"].as_str().unwrap_or("");
        match session::files::motion_update(id, &doc) {
            Ok(args) => actions.push(match merge {
                Some(k) => Action::Merged("media.motion".into(), args, k),
                None => Action::Run("media.motion".into(), args),
            }),
            Err(e) => actions.push(Action::Status(format!("Motion: {e}"))),
        }
        made
    }

    pub fn show(&mut self, ui: &mut egui::Ui, s: &Snap, clip: &Json, m: &Json, actions: &mut Vec<Action>) {
        let Some(p) = self.project(m) else {
            ui.label(RichText::new("This motion comp doesn't read.").color(T.dim));
            return;
        };
        let t = local_time(s, clip);
        let layers = edit::layers(&p);
        if self.layer.is_none_or(|l| !layers.iter().any(|r| r.id == l)) {
            self.layer = layers.first().map(|l| l.id);
        }
        ui.separator();
        ui.horizontal(|ui| {
            theme::heading(ui, "Motion layers");
            ui.label(RichText::new(format!("{t:.2} s")).small().color(T.dim)).on_hover_text("The motion comp's time at the playhead");
        });
        // Add a layer (on top).
        ui.horizontal_wrapped(|ui| {
            let mut add = |ui: &mut egui::Ui, label: &str, kind: &str, shape: Option<&str>, tip: &str| {
                if ui.small_button(label).on_hover_text(tip).clicked() {
                    let op = Op::Add { kind: kind.into(), name: None, shape: shape.map(str::to_string) };
                    if let Some(id) = self.run(m, op, None, actions) {
                        self.layer = Some(id);
                    }
                }
            };
            add(ui, "+ Text", "text", None, "A text layer, centred");
            add(ui, "+ Rectangle", "shape", Some("rectangle"), "A shape layer with a rectangle (fill and stroke)");
            add(ui, "+ Ellipse", "shape", Some("ellipse"), "A shape layer with an ellipse");
            add(ui, "+ Star", "shape", Some("star"), "A shape layer with a star");
            add(ui, "+ Polygon", "shape", Some("polygon"), "A shape layer with a polygon");
            add(ui, "+ Solid", "solid", None, "A solid the comp's size");
            add(ui, "+ Null", "null", None, "A null, to parent layers to");
        });
        if layers.is_empty() {
            ui.label(RichText::new("No layers yet: add text or a shape.").color(T.dim));
        }
        let n = layers.len();
        for (i, l) in layers.iter().enumerate() {
            let picked = self.layer == Some(l.id);
            ui.horizontal(|ui| {
                let mut vis = l.visible;
                if ui.checkbox(&mut vis, "").on_hover_text("Show or hide the layer").changed() {
                    self.run(m, Op::Visible { layer: l.id, on: vis }, None, actions);
                }
                if let Some((id, name)) = &mut self.rename
                    && *id == l.id
                {
                    let r = ui.add(egui::TextEdit::singleline(name).desired_width(120.0));
                    if r.lost_focus() {
                        let name = name.trim().to_string();
                        let id = *id;
                        self.rename = None;
                        if !name.is_empty() {
                            self.run(m, Op::Rename { layer: id, name }, None, actions);
                        }
                    } else {
                        r.request_focus();
                    }
                } else {
                    let text = RichText::new(format!("{}{}", l.name, if l.animated { "  (keys)" } else { "" }));
                    let r = ui.selectable_label(picked, if picked { text.color(T.accent).strong() } else { text }).on_hover_text(format!("{} layer · double-click to rename", l.kind));
                    if r.clicked() {
                        self.layer = Some(l.id);
                    }
                    if r.double_clicked() {
                        self.rename = Some((l.id, l.name.clone()));
                    }
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("x").on_hover_text("Delete the layer").clicked() {
                        self.run(m, Op::Remove { layer: l.id }, None, actions);
                    }
                    if ui.small_button("copy").on_hover_text("Duplicate").clicked()
                        && let Some(id) = self.run(m, Op::Duplicate { layer: l.id }, None, actions)
                    {
                        self.layer = Some(id);
                    }
                    if i + 1 < n && ui.small_button("v").on_hover_text("Move down").clicked() {
                        self.run(m, Op::Move { layer: l.id, to: i + 1 }, None, actions);
                    }
                    if i > 0 && ui.small_button("^").on_hover_text("Move up").clicked() {
                        self.run(m, Op::Move { layer: l.id, to: i - 1 }, None, actions);
                    }
                });
            });
        }
        let Some(lid) = self.layer else { return };
        let Some(info) = layers.iter().find(|l| l.id == lid).cloned() else { return };
        ui.separator();
        theme::heading(ui, &info.name);
        // Shapes into a shape layer, effects into any layer that takes them.
        ui.horizontal_wrapped(|ui| {
            if info.kind == "shape" {
                for sh in ["rectangle", "ellipse", "star", "polygon"] {
                    if ui.small_button(format!("+ {sh}")).on_hover_text("Another shape in this layer").clicked() {
                        self.run(m, Op::Shape { layer: lid, shape: sh.into() }, None, actions);
                    }
                }
            }
            egui::ComboBox::from_id_salt(("mo-fx", lid)).selected_text("+ Effect…").width(120.0).show_ui(ui, |ui| {
                ui.add(egui::TextEdit::singleline(&mut self.find).hint_text("search"));
                let q = self.find.to_lowercase();
                let mut last = "";
                for (id, name, cat) in edit::effect_list() {
                    if !q.is_empty() && !name.to_lowercase().contains(&q) && !cat.to_lowercase().contains(&q) {
                        continue;
                    }
                    if cat != last {
                        ui.label(RichText::new(cat).small().color(T.dim));
                        last = cat;
                    }
                    if ui.selectable_label(false, name).clicked() {
                        self.run(m, Op::Effect { layer: lid, effect: id.into() }, None, actions);
                    }
                }
            });
        });
        let rows = edit::rows(&p, lid, t);
        let mut dragging = false;
        for row in rows {
            match row {
                Row::Group { uid, name, depth, removable, enabled } => {
                    ui.horizontal(|ui| {
                        ui.add_space(depth as f32 * 10.0);
                        if removable {
                            let mut on = enabled;
                            if ui.checkbox(&mut on, "").on_hover_text("On or off").changed() {
                                self.run(m, Op::Enable { layer: lid, group: uid, on }, None, actions);
                            }
                        }
                        ui.label(RichText::new(&name).strong().color(if enabled { T.text } else { T.dim }));
                        if removable {
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if ui.small_button("x").on_hover_text("Delete").clicked() {
                                    self.run(m, Op::Ungroup { layer: lid, group: uid }, None, actions);
                                }
                            });
                        }
                    });
                }
                Row::Prop { uid, name, depth, value, ui: kind, dims, animated, key_here, expr, fixed } => {
                    ui.horizontal(|ui| {
                        ui.add_space(depth as f32 * 10.0);
                        // The key toggle: off → animate from here; animated → a key here, or (on a key) remove it.
                        if fixed {
                            ui.add_space(16.0);
                        } else {
                            let r = key_toggle(ui, animated, key_here).on_hover_text(if !animated {
                                "Animate: a key here (right-click: stop animating)"
                            } else if key_here {
                                "Remove this key (right-click: stop animating)"
                            } else {
                                "A key here"
                            });
                            if r.clicked() {
                                let op = if key_here { Op::Unkey { layer: lid, prop: uid, t } } else { Op::Animate { layer: lid, prop: uid, on: true, t } };
                                self.run(m, op, None, actions);
                            }
                            if r.secondary_clicked() && animated {
                                self.run(m, Op::Animate { layer: lid, prop: uid, on: false, t }, None, actions);
                            }
                        }
                        // The name: right-click to automate a component with an automation clip (curve or audio).
                        let mid = m["id"].as_str().unwrap_or("");
                        let targets = edit::target_keys(&p, lid, uid);
                        let driven = targets.iter().any(|(k, _)| automated(s, mid, k));
                        let r = ui.add(egui::Label::new(RichText::new(&name).color(if animated || driven { T.accent } else { T.text })).sense(egui::Sense::click()));
                        let r = if targets.is_empty() { r } else { r.on_hover_text(if driven { "Automated by a clip on the timeline (right-click to add another)" } else { "Right-click to automate it with a curve or the music" }) };
                        r.context_menu(|ui| {
                            for (k, label) in &targets {
                                let short = label.rsplit(" > ").next().unwrap_or(label);
                                let target = json!({ "media": mid, "param": k });
                                if ui.button(format!("Automate {short}: curve")).clicked() {
                                    actions.push(Action::Automate(target.clone(), "curve".into()));
                                    ui.close();
                                }
                                if ui.button(format!("Automate {short}: follow audio")).clicked() {
                                    actions.push(Action::Automate(target, "audio".into()));
                                    ui.close();
                                }
                            }
                            if targets.is_empty() {
                                ui.label("This one can't be automated (yet)");
                            }
                        });
                        let key = format!("mo:{}:{uid}", m["id"].as_str().unwrap_or(""));
                        if let Some((v, live)) = value_widget(ui, &value, &kind, dims, uid) {
                            dragging |= live;
                            let merge = live.then(|| key.clone());
                            if live {
                                self.drag = Some(key.clone());
                            }
                            self.run(m, Op::Set { layer: lid, prop: uid, value: v, t }, merge, actions);
                        }
                        if animated {
                            let ks = edit::keys(&p, lid, uid);
                            if ui.small_button("<").on_hover_text("Previous key").clicked()
                                && let Some(k) = ks.iter().rev().find(|k| **k < t - 1e-6)
                            {
                                actions.push(Action::Seek(comp_frame(s, clip, *k)));
                            }
                            if ui.small_button(">").on_hover_text("Next key").clicked()
                                && let Some(k) = ks.iter().find(|k| **k > t + 1e-6)
                            {
                                actions.push(Action::Seek(comp_frame(s, clip, *k)));
                            }
                        }
                        let has = expr.is_some() || self.exprs.contains_key(&uid);
                        if ui.selectable_label(has, RichText::new("=").monospace()).on_hover_text("An expression (AE's JavaScript: time, wiggle(2, 30), value + [10, 0]…)").clicked() {
                            if self.exprs.remove(&uid).is_none() {
                                self.exprs.insert(uid, expr.clone().unwrap_or_default());
                            }
                        }
                    });
                    if let Some(text) = self.exprs.get_mut(&uid) {
                        let r = ui.add(egui::TextEdit::multiline(text).code_editor().desired_rows(1).desired_width(f32::INFINITY).hint_text("e.g. wiggle(2, 40)"));
                        if r.lost_focus() {
                            let text = text.clone();
                            if Some(&text) != expr.as_ref() {
                                self.run(m, Op::Expr { layer: lid, prop: uid, text: Some(text.clone()) }, None, actions);
                            }
                            if text.trim().is_empty() {
                                self.exprs.remove(&uid);
                            }
                        }
                    }
                }
            }
        }
        // A drag that ended: its undo step closes.
        if !dragging && self.drag.take().is_some() {
            actions.push(Action::EndMerge);
        }
    }
}

/// Whether an automation clip in the comp drives this motion property.
fn automated(s: &Snap, media: &str, key: &str) -> bool {
    s.comp["automation"].as_array().into_iter().flatten().flat_map(|t| t["clips"].as_array().into_iter().flatten()).any(|c| c["target"]["media"] == media && c["target"]["param"] == key)
}

/// A keyframe diamond: hollow and dim when not animated, hollow and lit when animated, filled on a key.
fn key_toggle(ui: &mut egui::Ui, animated: bool, key_here: bool) -> egui::Response {
    let (rect, r) = ui.allocate_exact_size(egui::vec2(16.0, 16.0), egui::Sense::click());
    let c = rect.center();
    let s = if r.hovered() { 5.5 } else { 4.5 };
    let pts = vec![c + egui::vec2(0.0, -s), c + egui::vec2(s, 0.0), c + egui::vec2(0.0, s), c + egui::vec2(-s, 0.0)];
    let col = if animated { T.accent } else { T.dim };
    let fill = if key_here { col } else { Color32::TRANSPARENT };
    ui.painter().add(egui::Shape::convex_polygon(pts, fill, egui::Stroke::new(1.2, col)));
    r
}

/// A drag value whose drag is live (merged into one undo step) and typing ends it.
fn num(ui: &mut egui::Ui, v: &mut f64, speed: f64, suffix: &str) -> (bool, bool) {
    let r = ui.add(egui::DragValue::new(v).speed(speed).suffix(suffix).max_decimals(2));
    (r.changed(), r.dragged())
}

/// The control for a property's value; the new value when it changed, and whether it's a drag under way.
fn value_widget(ui: &mut egui::Ui, v: &Value, kind: &motion::ec::ParamUi, dims: usize, uid: u64) -> Option<(Value, bool)> {
    use motion::ec::ParamUi as U;
    match v {
        Value::Scalar(x) => {
            let mut x = *x;
            let (changed, live) = match kind {
                U::Slider { slider_min, slider_max, decimals, .. } => {
                    let r = ui.add(egui::Slider::new(&mut x, *slider_min..=*slider_max).max_decimals(*decimals as usize).clamping(egui::SliderClamping::Never));
                    (r.changed(), r.dragged())
                }
                U::Percent => num(ui, &mut x, 0.5, "%"),
                U::Angle => num(ui, &mut x, 0.5, "°"),
                U::Pixels => num(ui, &mut x, 0.5, " px"),
                _ => num(ui, &mut x, 0.1, ""),
            };
            changed.then_some((Value::Scalar(x), live))
        }
        Value::Vec2(a) => {
            let mut a = *a;
            let (mut changed, mut live) = (false, false);
            for c in a.iter_mut() {
                let (ch, l) = num(ui, c, 0.5, "");
                changed |= ch;
                live |= l;
            }
            changed.then_some((Value::Vec2(a), live))
        }
        Value::Vec3(a) => {
            let mut a = *a;
            let (mut changed, mut live) = (false, false);
            let suffix = if matches!(kind, U::Percent) { "%" } else { "" };
            for c in a.iter_mut().take(dims.clamp(1, 3)) {
                let (ch, l) = num(ui, c, 0.5, suffix);
                changed |= ch;
                live |= l;
            }
            changed.then_some((Value::Vec3(a), live))
        }
        Value::Color(c) => {
            let mut rgba = egui::Rgba::from_rgba_unmultiplied(c[0] as f32, c[1] as f32, c[2] as f32, c[3] as f32);
            let r = egui::widgets::color_picker::color_edit_button_rgba(ui, &mut rgba, egui::widgets::color_picker::Alpha::OnlyBlend);
            let [r0, g0, b0, a0] = rgba.to_rgba_unmultiplied();
            r.changed().then_some((Value::Color([r0 as f64, g0 as f64, b0 as f64, a0 as f64]), false))
        }
        Value::Bool(b) => {
            let mut b = *b;
            ui.checkbox(&mut b, "").changed().then_some((Value::Bool(b), false))
        }
        Value::Enum(i) => {
            let U::Popup { options } = kind else { return None };
            let mut i = *i as usize;
            let before = i;
            egui::ComboBox::from_id_salt(("mo-enum", uid)).selected_text(options.get(i).cloned().unwrap_or_default()).show_ui(ui, |ui| {
                for (k, o) in options.iter().enumerate() {
                    ui.selectable_value(&mut i, k, o);
                }
            });
            (i != before).then_some((Value::Enum(i as u32), false))
        }
        Value::Text(doc) => {
            let mut d = (**doc).clone();
            let mut changed = false;
            let mut live = false;
            ui.vertical(|ui| {
                changed |= ui.add(egui::TextEdit::multiline(&mut d.text).desired_rows(1).desired_width(180.0)).changed();
                ui.horizontal(|ui| {
                    let (c, l) = num(ui, &mut d.size, 0.5, " px");
                    changed |= c;
                    live |= l;
                    let (c, l) = num(ui, &mut d.tracking, 1.0, " trk");
                    changed |= c;
                    live |= l;
                    let mut fill = egui::Rgba::from_rgba_unmultiplied(d.fill[0], d.fill[1], d.fill[2], d.fill[3]);
                    if egui::widgets::color_picker::color_edit_button_rgba(ui, &mut fill, egui::widgets::color_picker::Alpha::OnlyBlend).changed() {
                        d.fill = fill.to_rgba_unmultiplied();
                        changed = true;
                    }
                });
                ui.horizontal(|ui| {
                    // The font and its style, from the fonts text can use (bundled and installed).
                    let family = if d.font.is_empty() { "Inter".to_string() } else { d.font.clone() };
                    egui::ComboBox::from_id_salt(("mo-font", uid)).selected_text(&family).width(140.0).height(360.0).show_ui(ui, |ui| {
                        for (f, _) in motion::fonts() {
                            if ui.selectable_label(*f == family, f).clicked() && *f != family {
                                d.font = f.clone();
                                d.style = String::new();
                                changed = true;
                            }
                        }
                    });
                    let styles = motion::fonts().iter().find(|(f, _)| *f == family).map(|(_, s)| s.clone()).unwrap_or_default();
                    if styles.len() > 1 {
                        let style = if d.style.is_empty() { styles.iter().find(|s| *s == "Regular").cloned().unwrap_or_else(|| styles[0].clone()) } else { d.style.clone() };
                        egui::ComboBox::from_id_salt(("mo-style", uid)).selected_text(&style).width(90.0).show_ui(ui, |ui| {
                            for s in &styles {
                                if ui.selectable_label(*s == style, s).clicked() && *s != style {
                                    d.style = s.clone();
                                    changed = true;
                                }
                            }
                        });
                    }
                    for (j, label) in [(Justify::Left, "L"), (Justify::Center, "C"), (Justify::Right, "R")] {
                        if ui.selectable_label(d.justify == j, label).clicked() && d.justify != j {
                            d.justify = j;
                            changed = true;
                        }
                    }
                    let mut stroke = egui::Rgba::from_rgba_unmultiplied(d.stroke[0], d.stroke[1], d.stroke[2], d.stroke[3]);
                    if egui::widgets::color_picker::color_edit_button_rgba(ui, &mut stroke, egui::widgets::color_picker::Alpha::OnlyBlend).on_hover_text("Stroke colour").changed() {
                        d.stroke = stroke.to_rgba_unmultiplied();
                        d.apply_stroke = true;
                        changed = true;
                    }
                    let (c, l) = num(ui, &mut d.stroke_width, 0.2, " stroke");
                    if c {
                        d.apply_stroke = d.stroke_width > 0.0;
                    }
                    changed |= c;
                    live |= l;
                });
            });
            changed.then_some((Value::Text(Box::new(d)), live))
        }
        _ => {
            ui.label(RichText::new("(not editable here yet)").small().color(T.dim));
            None
        }
    }
}

/// A new motion comp's layer after `app.motion {edit}`: what the control API's tests need.
pub fn layers_json(m: &Json) -> Json {
    match motion::project_of(&m["motion"]) {
        Ok(p) => json!(edit::layers(&p).iter().map(|l| json!({ "id": l.id, "name": l.name, "kind": l.kind, "visible": l.visible, "animated": l.animated })).collect::<Vec<_>>()),
        Err(_) => json!([]),
    }
}

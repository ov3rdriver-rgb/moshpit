//! The mixer (Mixer.tsx): every picture track of the comp as a channel strip, left to right in stack order (top track
//! first): name, insert count, blend, sends to the return tracks, opacity fader, mute, solo and freeze. Clicking the name or the
//! insert selects the track, and the rack edits its insert. It edits the same
//! track settings the timeline headers do; the faders and sends automate from their right-click menu.

use crate::rack::{automate_menu, by_user};
use crate::theme::T;
use crate::{Action, Snap};
use eframe::egui::{self, RichText};
use serde_json::{Value, json};

/// Track blends (timeline.ts TRACK_BLENDS).
pub const BLENDS: [&str; 10] = ["normal", "screen", "multiply", "difference", "exclusion", "overlay", "hard-light", "lighter", "hue", "color-dodge"];
const STRIP: f32 = 96.0;

/// A 0–1 level as a merged command; `vertical` for the fader.
fn level(ui: &mut egui::Ui, old: f64, vertical: bool, name: &str, args: impl Fn(Value) -> Value, key: String, actions: &mut Vec<Action>) -> egui::Response {
    let mut v = old;
    let mut slider = egui::Slider::new(&mut v, 0.0..=1.0).step_by(0.01).show_value(false);
    if vertical {
        slider = slider.vertical();
    }
    let r = ui.add_sized(if vertical { [STRIP - 16.0, 80.0] } else { [STRIP - 16.0, 16.0] }, slider);
    let v = (v * 100.0).round() / 100.0;
    if by_user(&r) && v != old {
        actions.push(Action::Merged(name.into(), args(engine::params::num_value(v)), key));
    }
    if r.drag_stopped() || r.lost_focus() {
        actions.push(Action::EndMerge);
    }
    r
}

fn strip(ui: &mut egui::Ui, s: &Snap, t: &Value, returns: &[Value], actions: &mut Vec<Action>) {
    let tid = t["id"].as_str().unwrap_or("").to_string();
    let set = |o: Value| {
        let mut a = json!({ "track": tid });
        for (k, v) in o.as_object().into_iter().flatten() {
            a[k] = v.clone();
        }
        a
    };
    let is_return = t["return"] == true;
    ui.vertical(|ui| {
        ui.set_width(STRIP);
        let name = t["name"].as_str().unwrap_or("Track");
        let title = RichText::new(name).strong();
        let picked = s.selected.as_deref() == Some(tid.as_str());
        if ui.selectable_label(picked, if t["mute"] == true { title.color(T.dim) } else { title }).on_hover_text(if is_return { "A return track: shows what the other tracks send to it. Click to edit its insert in the rack" } else { "Click to select the track and edit its insert in the rack" }).clicked() {
            actions.push(Action::Select(Some(tid.clone())));
        }
        ui.horizontal(|ui| {
            for (k, l, tip) in [("mute", "M", "Mute"), ("solo", "S", "Solo")] {
                let on = t[k] == true;
                if ui.selectable_label(on, l).on_hover_text(tip).clicked() {
                    actions.push(Action::Run("track.set".into(), set(json!({ k: !on }))));
                }
            }
            if !is_return {
                freeze_button(ui, s, t, actions);
            }
        });
        let fx = t["chain"].as_array().map_or(0, Vec::len);
        if ui.add(egui::Label::new(RichText::new(if fx > 0 { format!("insert: {fx} fx") } else { "no insert".into() }).small().color(if fx > 0 { T.accent } else { T.dim })).sense(egui::Sense::click())).on_hover_text("Track insert: effects every clip on this track passes through. Click to edit it in the rack").clicked() {
            actions.push(Action::Select(Some(tid.clone())));
        }
        let blend = t["blend"].as_str().unwrap_or("normal").to_string();
        egui::ComboBox::from_id_salt(("blend", &tid)).selected_text(&blend).width(STRIP - 16.0).show_ui(ui, |ui| {
            for b in BLENDS {
                if ui.selectable_label(blend == b, b).clicked() && blend != b {
                    actions.push(Action::Run("track.set".into(), set(json!({ "blend": b }))));
                }
            }
        })
        .response
        .on_hover_text("How this track blends onto the tracks below");
        for r in returns.iter().filter(|r| r["id"] != t["id"]) {
            let to = r["id"].as_str().unwrap_or("").to_string();
            let lv = t["sends"][&to].as_f64().unwrap_or(0.0);
            ui.label(RichText::new(format!("send {} {}%", r["name"].as_str().unwrap_or("").trim_start_matches("Return "), (lv * 100.0).round())).small());
            let (tid2, to2) = (tid.clone(), to.clone());
            let resp = level(ui, lv, false, "track.send", move |v| json!({ "track": tid2, "to": to2, "level": v }), format!("send:{tid}:{to}"), actions)
                .on_hover_text("How much of this track's picture (after its insert) the return shows. Double-click: 0. Right-click to automate it");
            if resp.double_clicked() {
                actions.push(Action::Run("track.send".into(), json!({ "track": tid, "to": to, "level": 0 })));
            }
            automate_menu(&resp, s, json!({ "track": tid, "prop": "send", "to": to }), None, actions);
        }
        let op = t["opacity"].as_f64().unwrap_or(1.0);
        ui.label(RichText::new(format!("opacity {}%", (op * 100.0).round())).small());
        let tid2 = tid.clone();
        let resp = level(ui, op, true, "track.set", move |v| json!({ "track": tid2, "opacity": v }), format!("topac:{tid}"), actions).on_hover_text("Opacity. Right-click to automate it");
        automate_menu(&resp, s, json!({ "track": tid, "prop": "opacity" }), None, actions);
    });
}

/// The freeze toggle (F) of a picture track: click freezes, thaws or refreezes when stale; right-click flattens.
pub fn freeze_button(ui: &mut egui::Ui, s: &Snap, t: &Value, actions: &mut Vec<Action>) -> egui::Response {
    let tid = t["id"].as_str().unwrap_or("").to_string();
    let frozen = t.get("frozen").is_some_and(|f| !f.is_null());
    let stale = frozen && commands::freeze::freeze_stale(&s.project, &tid).unwrap_or(false);
    let text = RichText::new("F");
    let r = ui.selectable_label(frozen, if stale { text.color(T.warn) } else { text }).on_hover_text(freeze_tip(frozen, stale));
    if r.clicked() {
        actions.push(Action::Freeze(tid.clone()));
    }
    if r.secondary_clicked() {
        actions.push(Action::AskFlatten(tid));
    }
    r
}

pub fn freeze_tip(frozen: bool, stale: bool) -> &'static str {
    if stale {
        "Frozen, but stale: something it depended on changed since (the comp, a generator, automation, or the tracks it mixes from below). Click to refreeze; right-click to flatten the old video as it is"
    } else if frozen {
        "Frozen: a rendered video of this track plays instead of its clips. Click to unfreeze. Right-click to flatten: the video becomes the track's one clip"
    } else {
        "Freeze: render this track to a video and play that instead of its clips, to save time while you work on the others. Mute, solo, blend and opacity stay live"
    }
}

/// The mixer: strips for the comp's picture tracks, then "+ Return".
pub fn show(ui: &mut egui::Ui, s: &Snap, actions: &mut Vec<Action>) {
    let tracks = s.comp["tracks"].as_array().cloned().unwrap_or_default();
    let returns: Vec<Value> = tracks.iter().filter(|t| t["return"] == true).cloned().collect();
    egui::ScrollArea::both().id_salt("mixer").auto_shrink([false, false]).show(ui, |ui| {
        ui.horizontal_top(|ui| {
            for t in &tracks {
                egui::Frame::group(ui.style()).show(ui, |ui| strip(ui, s, t, &returns, actions));
            }
            if ui.button("+ Return").on_hover_text("A return track on top of the comp: send tracks to it with the send sliders, and put effects on its insert (a shared effect for several tracks)").clicked() {
                actions.push(Action::Run("track.addReturn".into(), json!({ "comp": s.comp["id"] })));
            }
        });
    });
}

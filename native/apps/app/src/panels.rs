//! The comp's macros and triggers (the Electron app's Comp tab: Macros.tsx, Triggers.tsx), shown in the rack when
//! nothing is selected. Each edit is a command; typing and dragging merge into one undo step.

use crate::rack::{automate_menu, by_user, target_label};
use crate::theme::T;
use crate::{Action, Snap};
use eframe::egui::{self, RichText};
use serde_json::{Value, json};

const TRIGGER_SOURCES: [(&str, &str); 10] = [
    ("onset", "Onsets: every hit detected in an audio track (kicks, snares, plucks)"),
    ("kick", "Kicks: the low hits of an audio track (detected, like a DJ app's red transients)"),
    ("snare", "Snares: the mid hits of an audio track (snares, claps)"),
    ("hat", "Hats: the high hits of an audio track (hats, cymbals, shakers)"),
    ("downbeat", "Downbeats: the first beat of each bar detected in an audio track's sound (follows the song, not the comp tempo)"),
    ("beat", "Every beat of the comp tempo"),
    ("bar", "Every bar of the comp tempo"),
    ("marker", "Every timeline marker"),
    ("midi note", "A MIDI note, live (a pad or key): fires as you play it, not in renders"),
    ("osc", "An OSC message to an address, live: fires as it arrives, not in renders"),
];
const TRIGGER_ACTIONS: [(&str, &str); 6] = [
    ("reseed", "The effect re-rolls its randomness on every hit"),
    ("toggle", "Each hit switches the effect on or off"),
    ("gate", "The effect is on for a few frames after each hit, off otherwise"),
    ("recipe", "Each hit loads the next recipe into the clip"),
    ("resample", "Each hit feeds the clip's output back into itself as a source"),
    ("take", "Each hit steps the clip to its next take (its kept seeds)"),
];

/// An integer field: `f(n)` gives the command's args; dragging or typing merges under `key`.
fn int_field(ui: &mut egui::Ui, old: i64, range: std::ops::RangeInclusive<i64>, fmt: &str, name: &str, key: String, f: impl Fn(i64) -> Value, actions: &mut Vec<Action>) -> egui::Response {
    let mut n = old;
    let r = ui.add(egui::DragValue::new(&mut n).range(*range.start().min(&old)..=*range.end().max(&old)).suffix(fmt));
    if by_user(&r) && n != old {
        actions.push(Action::Merged(name.into(), f(n), key));
    }
    if r.drag_stopped() || r.lost_focus() {
        actions.push(Action::EndMerge);
    }
    r
}

/// The comp's macro knobs: name, value (a target itself: automate it), and the settings it turns, each over a range.
pub fn macros(ui: &mut egui::Ui, s: &Snap, actions: &mut Vec<Action>) {
    let macros = s.comp["macros"].as_array().cloned().unwrap_or_default();
    let full = macros.len() >= commands::MAX_MACROS;
    ui.horizontal(|ui| {
        ui.label(RichText::new("one knob, many settings").small().color(T.dim));
        if ui.add_enabled(!full, egui::Button::new("+ Macro")).on_hover_text(format!("A new macro ({}/{}). Map settings to it from their right-click menu", macros.len(), commands::MAX_MACROS)).clicked() {
            actions.push(Action::Run("macro.add".into(), json!({ "comp": s.comp["id"] })));
        }
    });
    if macros.is_empty() {
        ui.label(RichText::new("No macros. Right-click any slider > \"Map to a new macro\", or add one here and map settings to it. A macro turns them all at once, and can be automated like a slider.").small().color(T.dim));
    }
    for m in &macros {
        let mid = m["id"].as_str().unwrap_or("").to_string();
        ui.push_id(&mid, |ui| {
            ui.horizontal(|ui| {
                let mut name = m["name"].as_str().unwrap_or("").to_string();
                let r = ui.add(egui::TextEdit::singleline(&mut name).desired_width(90.0)).on_hover_text("The macro's name");
                if r.changed() {
                    actions.push(Action::Merged("macro.set".into(), json!({ "macro": mid, "name": name }), format!("mname:{mid}")));
                }
                if r.lost_focus() {
                    actions.push(Action::EndMerge);
                }
                let old = m["value"].as_f64().unwrap_or(0.0);
                let mut v = old;
                let maps = m["maps"].as_array().map_or(0, Vec::len);
                let r = ui.add(egui::Slider::new(&mut v, 0.0..=1.0).step_by(0.01).custom_formatter(|x, _| format!("{}%", (x * 100.0).round()))).on_hover_text(format!("Turns {maps} setting{}. Right-click to automate it", if maps == 1 { "" } else { "s" }));
                let v = (v * 100.0).round() / 100.0;
                if by_user(&r) && v != old {
                    actions.push(Action::Merged("macro.set".into(), json!({ "macro": mid, "value": engine::params::num_value(v) }), format!("mval:{mid}")));
                }
                if r.drag_stopped() || r.lost_focus() {
                    actions.push(Action::EndMerge);
                }
                automate_menu(&r, s, json!({ "macro": mid }), None, actions);
                if ui.small_button("x").on_hover_text("Remove this macro (its settings stay where it left them)").clicked() {
                    actions.push(Action::Run("macro.remove".into(), json!({ "macro": mid })));
                }
            });
            let maps = m["maps"].as_array().cloned().unwrap_or_default();
            if maps.is_empty() {
                ui.label(RichText::new("Nothing mapped yet: right-click a slider > \"Map to macro\".").small().color(T.dim));
            }
            for (i, map) in maps.iter().enumerate() {
                let t = map["target"].clone();
                ui.horizontal(|ui| {
                    ui.add_space(12.0);
                    ui.label(RichText::new(target_label(s, &t)).small()).on_hover_text("A setting this macro turns: from lo (at 0) to hi (at 1), as a share of the setting's range");
                    for (k, tip) in [("lo", "Where the setting sits when the macro is at 0 (% of its range)"), ("hi", "Where the setting sits when the macro is at 1 (% of its range)")] {
                        let old = (map[k].as_f64().unwrap_or(if k == "lo" { 0.0 } else { 1.0 }) * 100.0).round() as i64;
                        let t = t.clone();
                        let mid = mid.clone();
                        int_field(ui, old, 0..=100, "%", "macro.map", format!("m{k}:{mid}:{i}"), move |n| json!({ "macro": mid, "target": t, k: engine::params::num_value(n as f64 / 100.0) }), actions).on_hover_text(tip);
                        if k == "lo" {
                            ui.label("to");
                        }
                    }
                    if ui.small_button("x").on_hover_text("Unmap this setting (it stays where the macro left it)").clicked() {
                        actions.push(Action::Run("macro.unmap".into(), json!({ "macro": mid, "target": t })));
                    }
                });
            }
            ui.add_space(4.0);
        });
    }
}

/// The comp's look: React, Chaos, Dry/wet, Trails, Heat, Bright, Decay and the EQ window (modulate::look). Each
/// knob automates, maps to a macro and learns MIDI / OSC from its right-click menu; a double-click resets it.
pub fn look(ui: &mut egui::Ui, s: &Snap, actions: &mut Vec<Action>) {
    let cid = s.comp["id"].clone();
    let look = s.comp.get("look").and_then(Value::as_object);
    ui.horizontal(|ui| {
        ui.label(RichText::new("big knobs over the whole comp").small().color(T.dim));
        if ui.add_enabled(look.is_some(), egui::Button::new("Reset").small()).on_hover_text("Every knob back to where it does nothing").clicked() {
            let set: serde_json::Map<String, Value> = modulate::look::KNOBS.iter().map(|k| (k.key.to_string(), Value::Null)).collect();
            actions.push(Action::Run("look.set".into(), json!({ "comp": cid, "set": set })));
        }
    });
    ui.horizontal_wrapped(|ui| {
        if ui.button("Roll effects  X").on_hover_text("Fresh settings for the selected clip's effects (or the final chain), around their defaults. One undo step").clicked() {
            actions.push(Action::Roll(true, false));
        }
        if ui.button("Roll look  Shift+X").on_hover_text("A fresh look: React, Chaos and Bright move, Trails and Heat come on half the time").clicked() {
            actions.push(Action::Roll(false, true));
        }
        if ui.add_enabled(s.has_ab, egui::Button::new("A/B  Q")).on_hover_text("Swap back to the look before the last roll (press again to come back)").clicked() {
            actions.push(Action::AbSwap);
        }
    });
    ui.horizontal(|ui| {
        let mut ms = s.morph_ms;
        if ui.add(egui::Slider::new(&mut ms, 0.0..=4000.0).step_by(50.0).text("morph ms")).on_hover_text("How long a roll, A/B or loaded preset glides into place (0 cuts on the instant). Presets glide when their effects match the clip's").changed() {
            actions.push(Action::MorphMs(ms));
        }
    });
    egui::Grid::new("look-grid").num_columns(2).spacing([8.0, 4.0]).show(ui, |ui| {
        for k in &modulate::look::KNOBS {
            let old = modulate::look::knob(look, k.key);
            let moved = (old - k.default).abs() > 1e-6;
            ui.label(if moved { RichText::new(k.label).color(T.accent) } else { RichText::new(k.label) }).on_hover_text(k.tip);
            let mut v = old;
            let band = |x: f64| ["sub", "bass", "low mid", "mid", "upper mid", "presence", "brilliance", "air"][((x * 8.0).floor() as usize).min(7)].to_string();
            let eq = k.key.starts_with("eq");
            let r = ui
                .add(egui::Slider::new(&mut v, 0.0..=1.0).step_by(0.01).custom_formatter(move |x, _| if eq { band(x) } else { format!("{}%", (x * 100.0).round()) }))
                .on_hover_text(format!("{} (double-click: reset; right-click: automate, macro, MIDI)", k.tip));
            let v = (v * 100.0).round() / 100.0;
            if r.double_clicked() {
                actions.push(Action::Run("look.set".into(), json!({ "comp": cid, "set": { k.key: Value::Null } })));
            } else if by_user(&r) && v != old {
                actions.push(Action::Merged("look.set".into(), json!({ "comp": cid, "set": { k.key: engine::params::num_value(v) } }), format!("look:{}", k.key)));
            }
            if r.drag_stopped() || r.lost_focus() {
                actions.push(Action::EndMerge);
            }
            automate_menu(&r, s, json!({ "look": k.key, "comp": cid }), None, actions);
            ui.end_row();
        }
    });
}

/// MIDI and OSC: inputs, the last message, learning, and every mapping with its sweep (Controls.tsx).
pub fn controls(ui: &mut egui::Ui, s: &Snap, actions: &mut Vec<Action>) {
    ui.label(RichText::new(&s.live_status).small().color(T.dim)).on_hover_text("MIDI inputs found, and the OSC port (send to it on this machine, or from another one on the network)");
    match &s.learning {
        Some(t) => {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(format!("Move a knob, press a key or send an OSC message to map it to {}…", target_label(s, t))).color(T.accent));
                if ui.small_button("Cancel").clicked() {
                    actions.push(Action::Learn(None));
                }
            });
        }
        None => {
            let last = s.last_control.as_ref().map_or(String::new(), |l| format!(" Last message: {l}."));
            ui.label(RichText::new(format!("Right-click any slider > Learn MIDI / OSC.{last}")).small().color(T.dim));
        }
    }
    for m in s.project["controls"].as_array().cloned().unwrap_or_default() {
        let id = m["id"].as_str().unwrap_or("").to_string();
        ui.push_id(&id, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(commands::source_label(&m["source"])).strong()).on_hover_text("What controls it");
                ui.label("to");
                ui.label(target_label(s, &m["target"])).on_hover_text("What it controls");
                if ui.small_button("x").on_hover_text("Remove this mapping").clicked() {
                    actions.push(Action::Run("control.remove".into(), json!({ "id": id })));
                }
            });
            for (k, tip) in [("min", "Where the setting sits at the bottom of the knob (0–1 of its range)"), ("max", "Where it sits at the top (below min turns the knob around)")] {
                let old = m[k].as_f64().unwrap_or(if k == "min" { 0.0 } else { 1.0 });
                let mut v = old;
                let r = ui.add(egui::Slider::new(&mut v, 0.0..=1.0).step_by(0.01).text(k)).on_hover_text(tip);
                let v = (v * 100.0).round() / 100.0;
                if by_user(&r) && v != old {
                    actions.push(Action::Merged("control.set".into(), json!({ "id": id, "set": { k: engine::params::num_value(v) } }), format!("ctl-range:{id}")));
                }
                if r.drag_stopped() || r.lost_focus() {
                    actions.push(Action::EndMerge);
                }
            }
        });
    }
}

/// Everything a trigger can act on: (id, label) for effects and for clips.
fn trigger_targets(s: &Snap) -> (Vec<(String, String)>, Vec<(String, String)>) {
    let label = |f: &Value| engine::effects::effect(f["type"].as_str().unwrap_or("")).map_or_else(|| f["type"].as_str().unwrap_or("?").to_string(), |d| d.label.to_string());
    let (mut effects, mut clips) = (vec![], vec![]);
    let mut seen = std::collections::HashSet::new();
    for t in s.comp["tracks"].as_array().into_iter().flatten() {
        let tname = t["name"].as_str().unwrap_or("Track");
        for (i, k) in t["clips"].as_array().into_iter().flatten().enumerate() {
            let kname = format!("{tname} · clip {}", i + 1);
            for f in commands::doc::clip_chains(k).into_iter().flatten() {
                let id = f["id"].as_str().unwrap_or("").to_string();
                seen.insert(id.clone());
                effects.push((id, format!("{kname} · {}", label(f))));
            }
            clips.push((k["id"].as_str().unwrap_or("").to_string(), kname));
        }
        for f in t["chain"].as_array().into_iter().flatten() {
            let id = f["id"].as_str().unwrap_or("").to_string();
            seen.insert(id.clone());
            effects.push((id, format!("{tname} insert · {}", label(f))));
        }
    }
    for f in commands::doc::comp_effects(&s.comp) {
        let id = f["id"].as_str().unwrap_or("").to_string();
        if seen.insert(id.clone()) {
            effects.push((id, format!("Final · {}", label(f))));
        }
    }
    (effects, clips)
}

/// The comp's triggers: on onsets, beats, bars, markers (or live MIDI and OSC), reseed / toggle / gate an effect, step
/// a clip through recipes or takes, or resample it.
pub fn triggers(ui: &mut egui::Ui, s: &Snap, actions: &mut Vec<Action>) {
    let triggers = s.comp["triggers"].as_array().cloned().unwrap_or_default();
    let (effects, clips) = trigger_targets(s);
    ui.label(RichText::new("hits that act on the comp").small().color(T.dim));
    if triggers.is_empty() {
        ui.label(RichText::new("No triggers. Add one to reseed, gate or switch things on the beat or on onsets.").small().color(T.dim));
    }
    for t in &triggers {
        let tid = t["id"].as_str().unwrap_or("").to_string();
        let set = |o: Value| Action::Run("trigger.set".into(), json!({ "trigger": tid, "set": o }));
        let key = |k: &str| format!("trigger:{tid}:{k}");
        let source = t["source"].as_str().unwrap_or("beat").to_string();
        let action = t["action"].as_str().unwrap_or("reseed").to_string();
        ui.push_id(&tid, |ui| {
            egui::Frame::group(ui.style()).show(ui, |ui| {
                ui.horizontal(|ui| {
                    let mut on = t["on"] != false;
                    if ui.checkbox(&mut on, "").on_hover_text("Trigger on or off").clicked() {
                        actions.push(set(json!({ "on": on })));
                    }
                    egui::ComboBox::from_id_salt("source").selected_text(format!("on {source}")).show_ui(ui, |ui| {
                        for (k, tip) in TRIGGER_SOURCES {
                            if ui.selectable_label(source == k, format!("on {k}")).on_hover_text(tip).clicked() && source != k {
                                actions.push(set(json!({ "source": k })));
                            }
                        }
                    });
                    match source.as_str() {
                        "onset" | "kick" | "snare" | "hat" | "downbeat" => {
                            let cur = t["track"].as_str().unwrap_or("").to_string();
                            let audio = s.comp["audio"].as_array().cloned().unwrap_or_default();
                            let name = match cur.as_str() {
                                "" => "first audio track".to_string(),
                                "live" => "live input".to_string(),
                                c => audio.iter().find(|a| a["id"] == c).and_then(|a| a["name"].as_str()).unwrap_or("?").to_string(),
                            };
                            egui::ComboBox::from_id_salt("track").selected_text(name).show_ui(ui, |ui| {
                                if ui.selectable_label(cur.is_empty(), "first audio track").clicked() && !cur.is_empty() {
                                    actions.push(set(json!({ "track": null })));
                                }
                                for a in &audio {
                                    if ui.selectable_label(a["id"] == cur.as_str(), a["name"].as_str().unwrap_or("")).clicked() {
                                        actions.push(set(json!({ "track": a["id"] })));
                                    }
                                }
                                if ui.selectable_label(cur == "live", "live input").on_hover_text("The live audio input (fires live, not in renders)").clicked() {
                                    actions.push(set(json!({ "track": "live" })));
                                }
                            });
                        }
                        "midi note" => {
                            for (k, lo, hi, any) in [("note", 0, 127, "any note"), ("channel", 1, 16, "any ch")] {
                                match t[k].as_i64() {
                                    Some(n) => {
                                        let tid = tid.clone();
                                        int_field(ui, n, lo..=hi, "", "trigger.set", key(k), move |n| json!({ "trigger": tid, "set": { k: n } }), actions).on_hover_text(format!("The MIDI {k}"));
                                        if ui.small_button("any").clicked() {
                                            actions.push(set(json!({ k: null })));
                                        }
                                    }
                                    None => {
                                        if ui.small_button(any).on_hover_text(format!("Any {k}: click to pick one")).clicked() {
                                            actions.push(set(json!({ k: if k == "note" { 36 } else { 1 } })));
                                        }
                                    }
                                }
                            }
                        }
                        "osc" => {
                            let mut addr = t["address"].as_str().unwrap_or("").to_string();
                            let r = ui.add(egui::TextEdit::singleline(&mut addr).desired_width(110.0)).on_hover_text("The OSC address that fires it (starts with /)");
                            if r.lost_focus() && addr != t["address"].as_str().unwrap_or("") {
                                actions.push(set(json!({ "address": addr })));
                            }
                        }
                        _ => {}
                    }
                    if ui.small_button("x").on_hover_text("Remove this trigger").clicked() {
                        actions.push(Action::Run("trigger.remove".into(), json!({ "trigger": tid })));
                    }
                });
                let needs_clip = matches!(action.as_str(), "recipe" | "resample" | "take");
                ui.horizontal(|ui| {
                    egui::ComboBox::from_id_salt("action").selected_text(&action).show_ui(ui, |ui| {
                        for (k, tip) in TRIGGER_ACTIONS {
                            if ui.selectable_label(action == k, k).on_hover_text(tip).clicked() && action != k {
                                actions.push(set(json!({ "action": k })));
                            }
                        }
                    });
                    let (field, list, none) = if needs_clip { ("clip", &clips, "choose a clip…") } else { ("effect", &effects, "choose an effect…") };
                    let cur = t[field].as_str().unwrap_or("").to_string();
                    let name = list.iter().find(|(id, _)| *id == cur).map_or(none.to_string(), |(_, l)| l.clone());
                    egui::ComboBox::from_id_salt("what").selected_text(name).width(170.0).show_ui(ui, |ui| {
                        for (id, l) in list {
                            if ui.selectable_label(*id == cur, l).clicked() && *id != cur {
                                actions.push(set(json!({ field: id })));
                            }
                        }
                    });
                });
                ui.horizontal(|ui| {
                    ui.label("every");
                    let tid2 = tid.clone();
                    int_field(ui, t["every"].as_i64().unwrap_or(1), 1..=64, "", "trigger.set", key("every"), move |n| json!({ "trigger": tid2, "set": { "every": n } }), actions).on_hover_text("Fire on every Nth event (2 is every other one)");
                    ui.label("chance");
                    let old = t["chance"].as_f64().unwrap_or(1.0);
                    let mut c = old;
                    let r = ui.add(egui::DragValue::new(&mut c).range(0.0..=1.0).speed(0.01).fixed_decimals(2)).on_hover_text("The chance each event fires (seeded, so renders repeat)");
                    let c = (c * 100.0).round() / 100.0;
                    if by_user(&r) && c != old {
                        actions.push(Action::Merged("trigger.set".into(), json!({ "trigger": tid, "set": { "chance": engine::params::num_value(c) } }), key("chance")));
                    }
                    if r.drag_stopped() || r.lost_focus() {
                        actions.push(Action::EndMerge);
                    }
                    if action == "gate" {
                        ui.label("hold");
                        let tid2 = tid.clone();
                        int_field(ui, t["hold"].as_i64().unwrap_or(4), 1..=240, " fr", "trigger.set", key("hold"), move |n| json!({ "trigger": tid2, "set": { "hold": n } }), actions).on_hover_text("How many frames the effect stays on after each hit");
                    }
                });
                if action == "recipe" {
                    let chosen: Vec<String> = t["recipes"].as_array().into_iter().flatten().filter_map(|r| r.as_str().map(str::to_string)).collect();
                    ui.horizontal_wrapped(|ui| {
                        for (r, _) in engine::still::recipes() {
                            let mut on = chosen.iter().any(|c| c == r);
                            if ui.checkbox(&mut on, *r).on_hover_text("The recipes it steps through, one per hit").clicked() {
                                let next: Vec<&str> = if on { chosen.iter().map(String::as_str).chain([*r]).collect() } else { chosen.iter().map(String::as_str).filter(|c| c != r).collect() };
                                actions.push(set(json!({ "recipes": next })));
                            }
                        }
                    });
                }
            });
        });
    }
    if ui.button("+ Trigger").on_hover_text("Add a trigger: on beats, bars, onsets or markers, act on an effect or a clip").clicked() {
        let mut trig = json!({});
        if let Some((id, _)) = effects.first() {
            trig["effect"] = json!(id);
        }
        actions.push(Action::Run("trigger.add".into(), json!({ "comp": s.comp["id"], "trigger": trig })));
    }
}

//! The bin: the project's media. Import (or drop files on the window), put an item on the timeline at the playhead
//! (double-click or ➕), remove one nothing uses.

use crate::theme::{self, T};
use crate::{Action, Snap};
use eframe::egui::{self, RichText};
use serde_json::{Value, json};

fn kind(m: &Value) -> &'static str {
    if m.get("generator").is_some_and(|g| !g.is_null()) {
        "generator"
    } else if m.get("video").is_some_and(|v| !v.is_null()) {
        "video"
    } else if m.get("audio").is_some_and(|a| !a.is_null()) {
        "audio"
    } else {
        "image"
    }
}

fn detail(m: &Value) -> String {
    if let Some(r) = crate::resample::describe(m) {
        return format!("resample of {r}");
    }
    let (w, h) = (m["width"].as_f64().unwrap_or(0.0), m["height"].as_f64().unwrap_or(0.0));
    match kind(m) {
        "video" => format!("{w}×{h} · {:.1} s · {:.2} fps{}", m["video"]["duration"].as_f64().unwrap_or(0.0), m["video"]["fps"].as_f64().unwrap_or(0.0), if m["video"]["hasAudio"] == true { " · sound" } else { "" }),
        "audio" => format!("{:.1} s", m["audio"]["duration"].as_f64().unwrap_or(0.0)),
        _ => format!("{w}×{h}"),
    }
}

pub fn show(ui: &mut egui::Ui, s: &Snap, actions: &mut Vec<Action>) {
    ui.horizontal(|ui| {
        theme::heading(ui, "Bin");
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.button("Import…").clicked() {
                if let Some(files) = rfd::FileDialog::new().add_filter("Media", &["png", "jpg", "jpeg", "mp4", "mov", "mkv", "webm", "wav", "mp3", "flac", "m4a", "aac", "ogg", "ecproj"]).pick_files() {
                    actions.push(Action::Import(files));
                }
            }
        });
    });
    // Generators: pictures made from settings, at the comp's size, onto the timeline at the playhead.
    ui.horizontal(|ui| {
        for (kind, label) in [("solid", "+ Solid"), ("gradient", "+ Gradient"), ("text", "+ Text")] {
            if ui.small_button(label).on_hover_text("A new generator at the comp's size, on the timeline at the playhead; its settings are on the clip's rack").clicked() {
                actions.push(Action::Generator(kind.into()));
            }
        }
    });
    // The other comps: nest one on the timeline (+, or double-click), or open it.
    let others: Vec<Value> = s.project["comps"].as_array().into_iter().flatten().filter(|c| c["id"] != s.comp["id"]).cloned().collect();
    for c in &others {
        let id = c["id"].as_str().unwrap_or("").to_string();
        let r = ui
            .horizontal(|ui| {
                if ui.small_button("+").on_hover_text("Nest it on the timeline at the playhead").clicked() {
                    actions.push(Action::PlaceComp(id.clone()));
                }
                ui.vertical(|ui| {
                    ui.label(c["name"].as_str().unwrap_or("?"));
                    ui.label(RichText::new(format!("comp · {} frames · {} fps", c["frames"], c["fps"])).small().color(T.dim));
                });
            })
            .response
            .interact(egui::Sense::click());
        if r.double_clicked() {
            actions.push(Action::PlaceComp(id.clone()));
        }
        r.context_menu(|ui| {
            if ui.button("Open").clicked() {
                actions.push(Action::OpenComp(id.clone()));
                ui.close();
            }
            if ui.button("Nest on the timeline").clicked() {
                actions.push(Action::PlaceComp(id.clone()));
                ui.close();
            }
        });
    }
    let media = s.project["media"].as_array().cloned().unwrap_or_default();
    if media.is_empty() {
        ui.label(RichText::new("Drop images, videos or songs here.").color(T.dim));
        return;
    }
    egui::ScrollArea::vertical().id_salt("bin").max_height(ui.available_height() * 0.6).show(ui, |ui| {
        for m in &media {
            let id = m["id"].as_str().unwrap_or("").to_string();
            let r = ui
                .horizontal(|ui| {
                    if ui.small_button("+").on_hover_text("Put it on the timeline at the playhead").clicked() {
                        actions.push(Action::Place(id.clone()));
                    }
                    if let Some((_, k)) = s.selected_clip()
                        && ui.small_button("src").on_hover_text("Add it as a source of the selected clip (a media clip becomes a mosh clip)").clicked()
                    {
                        let key = format!("tosource:{}:{}", id, s.rev);
                        if k["kind"] == "media" {
                            actions.push(Action::Merged("clip.convert".into(), json!({ "clip": k["id"] }), key.clone()));
                        }
                        actions.push(Action::Merged("source.add".into(), json!({ "clip": k["id"], "source": { "media": id } }), key));
                        actions.push(Action::EndMerge);
                    }
                    ui.vertical(|ui| {
                        let picked = s.bin_sel.as_deref() == Some(id.as_str());
                        let name = RichText::new(m["name"].as_str().unwrap_or("?"));
                        ui.label(if picked { name.color(T.accent).strong() } else { name });
                        ui.label(RichText::new(format!("{} · {}", kind(m), detail(m))).small().color(T.dim));
                    });
                })
                .response
                .interact(egui::Sense::click())
                .on_hover_text("Click to pick it for F9 insert, F10 overwrite, F11 replace, F12 on top, Shift+F12 append; double-click puts it at the playhead");
            if r.clicked() {
                actions.push(Action::BinSelect(Some(id.clone())));
            }
            if r.double_clicked() {
                actions.push(Action::Place(id.clone()));
            }
            r.context_menu(|ui| {
                if ui.button("Put on the timeline").clicked() {
                    actions.push(Action::Place(id.clone()));
                    ui.close();
                }
                // → clip: a source of the selected clip (a media clip becomes a mosh clip to take it).
                if let Some((_, k)) = s.selected_clip() {
                    if ui.button("Add as a source of the selected clip").clicked() {
                        let key = format!("tosource:{}:{}", id, s.rev);
                        if k["kind"] == "media" {
                            actions.push(Action::Merged("clip.convert".into(), json!({ "clip": k["id"] }), key.clone()));
                        }
                        actions.push(Action::Merged("source.add".into(), json!({ "clip": k["id"], "source": { "media": id } }), key));
                        actions.push(Action::EndMerge);
                        ui.close();
                    }
                }
                if ui.button("Remove from the project").clicked() {
                    actions.push(Action::Run("media.remove".into(), json!({ "media": id })));
                    ui.close();
                }
            });
        }
    });
}

//! The bin: the project's media. Import (or drop files on the window), put an item on the timeline at the playhead
//! (double-click or ➕), find one by name, sort them, rename one, show its file in Explorer, point it at another
//! file, remove one nothing uses (or all of those at once).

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

/// How many clips (picture or sound, in every comp) use a media item.
fn uses_of(s: &Snap, id: &str) -> usize {
    s.project["comps"].as_array().into_iter().flatten().map(|c| {
        let pics = c["tracks"].as_array().into_iter().flatten().flat_map(|t| t["clips"].as_array().into_iter().flatten()).filter(|k| k["sources"].as_array().is_some_and(|xs| xs.iter().any(|x| x["media"] == id))).count();
        let snds = c["audio"].as_array().into_iter().flatten().flat_map(|t| t["clips"].as_array().into_iter().flatten()).filter(|k| k["media"] == id).count();
        pics + snds
    }).sum()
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

/// The order the bin lists its media in.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Sort {
    /// As they were added.
    #[default]
    Added,
    Name,
    /// Videos, pictures, sounds, generators: each kind together.
    Kind,
    /// The ones no clip uses first.
    Unused,
}

const SORTS: [(Sort, &str); 4] = [(Sort::Added, "as added"), (Sort::Name, "by name"), (Sort::Kind, "by kind"), (Sort::Unused, "unused first")];

/// What the bin shows of `media`: the ones whose name or kind holds every word of `search`, in `sort` order
/// (ties stay in the order added). `uses` counts the clips using an item.
pub fn listed<'a>(media: &'a [Value], search: &str, sort: Sort, uses: &dyn Fn(&str) -> usize) -> Vec<&'a Value> {
    let words: Vec<String> = search.split_whitespace().map(str::to_lowercase).collect();
    let mut v: Vec<&Value> = media
        .iter()
        .filter(|m| {
            let hay = format!("{} {} {}", m["name"].as_str().unwrap_or(""), kind(m), m["origin"].as_str().unwrap_or("")).to_lowercase();
            words.iter().all(|w| hay.contains(w.as_str()))
        })
        .collect();
    match sort {
        Sort::Added => {}
        Sort::Name => v.sort_by_key(|m| m["name"].as_str().unwrap_or("").to_lowercase()),
        Sort::Kind => v.sort_by_key(|m| ["video", "image", "audio", "generator"].iter().position(|k| *k == kind(m)).unwrap_or(9)),
        Sort::Unused => v.sort_by_key(|m| uses(m["id"].as_str().unwrap_or("")) > 0),
    }
    v
}

/// The bin's own state: what is searched for, the order, and the item being renamed (its id and the text so far).
#[derive(Default)]
pub struct View {
    pub search: String,
    pub sort: Sort,
    rename: Option<(String, String)>,
}

impl View {
/// The bin; returns its rows' rectangles ({id: [l, t, r, b]}) for the control API.
pub fn show(&mut self, ui: &mut egui::Ui, s: &Snap, thumbs: &mut crate::thumbs::Thumbs, actions: &mut Vec<Action>) -> Value {
    let mut rects = serde_json::Map::new();
    ui.horizontal(|ui| {
        theme::heading(ui, "Bin");
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.button("Import…").clicked() {
                if let Some(files) = rfd::FileDialog::new().add_filter("Media", &["png", "jpg", "jpeg", "webp", "bmp", "tif", "tiff", "gif", "mp4", "m4v", "mov", "mkv", "webm", "avi", "wav", "mp3", "flac", "m4a", "aac", "ogg", "opus", "aif", "aiff", "ecproj"]).pick_files() {
                    actions.push(Action::Import(files));
                }
            }
        });
    });
    // Generators: pictures made from settings, at the comp's size, onto the timeline at the playhead.
    ui.horizontal(|ui| {
        for (kind, label) in [("solid", "+ Solid"), ("gradient", "+ Gradient"), ("text", "+ Text"), ("glyph", "+ Glyph"), ("panel", "+ Panel")] {
            if ui.small_button(label).on_hover_text("A new generator at the comp's size, on the timeline at the playhead; its settings are on the clip's rack").clicked() {
                actions.push(Action::Generator(kind.into()));
            }
        }
        #[cfg(feature = "motion")]
        if ui.small_button("+ Motion").on_hover_text("A new motion comp (AE-style: text, shapes, keyframes, expressions) at the comp's size, on the timeline; its layers are on the rack").clicked() {
            actions.push(Action::NewMotion);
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
            .interact(egui::Sense::click_and_drag())
            .on_hover_text("Drag onto a track (Alt inserts) or the rack (a source of the clip); + or double-click nests it at the playhead");
        r.dnd_set_drag_payload(crate::drops::BinItem::Comp(id.clone()));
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
        return Value::Object(rects);
    }
    // Find and sort; remove everything nothing uses.
    let unused: Vec<String> = media.iter().filter_map(|m| m["id"].as_str()).filter(|id| uses_of(s, id) == 0).map(str::to_string).collect();
    ui.horizontal(|ui| {
        ui.add(egui::TextEdit::singleline(&mut self.search).hint_text("find…").desired_width(90.0)).on_hover_text("Show only the media whose name or kind (video, image, audio, generator) holds these words");
        if !self.search.is_empty() && ui.small_button("x").on_hover_text("Show everything").clicked() {
            self.search.clear();
        }
        egui::ComboBox::from_id_salt("bin-sort").selected_text(SORTS.iter().find(|x| x.0 == self.sort).map_or("", |x| x.1)).width(86.0).show_ui(ui, |ui| {
            for (sort, label) in SORTS {
                ui.selectable_value(&mut self.sort, sort, label);
            }
        });
        if ui.add_enabled(!unused.is_empty(), egui::Button::new(format!("Remove unused ({})", unused.len())).small()).on_hover_text("Take every item no clip uses out of the project (the files stay on disk; one undo brings them back)").clicked() {
            let key = format!("unused:{}", s.rev);
            for id in &unused {
                actions.push(Action::Merged("media.remove".into(), json!({ "media": id }), key.clone()));
            }
            actions.push(Action::EndMerge);
        }
    });
    let shown = listed(&media, &self.search, self.sort, &|id| uses_of(s, id));
    if shown.is_empty() {
        ui.label(RichText::new("Nothing here by that name.").color(T.dim));
    }
    egui::ScrollArea::vertical().id_salt("bin").max_height(ui.available_height() * 0.6).show(ui, |ui| {
        for m in shown {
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
                    // A thumbnail (a video's frame half a second in), or a waveform for a sound.
                    let (thumb, _) = ui.allocate_exact_size(egui::vec2(48.0, 32.0), egui::Sense::hover());
                    ui.painter().rect_filled(thumb, 2.0, T.bg);
                    if let Some(tex) = thumbs.picture(ui.ctx(), m, 0.5) {
                        let sz = tex.size_vec2();
                        let k = (thumb.width() / sz.x).min(thumb.height() / sz.y);
                        let r = egui::Rect::from_center_size(thumb.center(), sz * k);
                        ui.painter().image(tex.id(), r, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), egui::Color32::WHITE);
                    } else if kind(m) == "audio" {
                        if let Some(w) = thumbs.wave(ui.ctx(), m) {
                            crate::thumbs::draw_wave(ui.painter(), thumb, &w, 0.0, w.len() as f64 / crate::thumbs::PEAKS, T.sound.gamma_multiply(2.0));
                        }
                    }
                    ui.vertical(|ui| {
                        let picked = s.bin_sel.as_deref() == Some(id.as_str());
                        if self.rename.as_ref().is_some_and(|r| r.0 == id) {
                            // Renaming: Enter (or a click away) keeps the name, Esc leaves it.
                            let (_, text) = self.rename.as_mut().unwrap();
                            let r = ui.add(egui::TextEdit::singleline(text).desired_width(140.0));
                            r.request_focus();
                            if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                                self.rename = None;
                            } else if r.lost_focus() || ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                                let (_, text) = self.rename.take().unwrap();
                                if !text.trim().is_empty() && text.trim() != m["name"].as_str().unwrap_or("") {
                                    actions.push(Action::Run("media.set".into(), json!({ "media": id, "name": text.trim() })));
                                }
                            }
                        } else {
                            let name = RichText::new(m["name"].as_str().unwrap_or("?"));
                            ui.label(if picked { name.color(T.accent).strong() } else { name });
                        }
                        // Where it came from (when not a file), how many clips use it, and its tempo and key.
                        let uses = uses_of(s, &id);
                        let mut line = format!("{} · {}", kind(m), detail(m));
                        if let Some(o) = m["origin"].as_str().filter(|o| *o != "file") {
                            line += &format!(" · {o}");
                        }
                        line += &format!(" · used {uses}×");
                        ui.label(RichText::new(line).small().color(T.dim));
                        if let Some(t) = thumbs.tempo(ui.ctx(), m) {
                            ui.label(RichText::new(t).small().color(T.accent));
                        }
                    });
                })
                .response
                .interact(egui::Sense::click_and_drag())
                .on_hover_text("Drag onto a track (Alt inserts) or the rack (a source of the clip). Click to pick it for F9 insert, F10 overwrite, F11 replace, F12 on top, Shift+F12 append; double-click puts it at the playhead");
            rects.insert(id.clone(), json!([r.rect.left(), r.rect.top(), r.rect.right(), r.rect.bottom()]));
            r.dnd_set_drag_payload(crate::drops::BinItem::Media(id.clone()));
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
                if (m.get("audio").is_some_and(|a| a.is_object()) || m["video"]["hasAudio"] == true) && ui.button("Detect BPM & key → set project tempo").clicked() {
                    actions.push(Action::DetectTempoOf(id.clone()));
                    ui.close();
                }
                if m.get("audio").is_none_or(|a| !a.is_object()) && ui.button("Take its colours").on_hover_text("Five colours from this picture onto the colour settings of the selected clip's effects (Duotone, Glow, tracking…)").clicked() {
                    actions.push(Action::TakePalette(id.clone()));
                    ui.close();
                }
                if ui.button("Rename").clicked() {
                    self.rename = Some((id.clone(), m["name"].as_str().unwrap_or("").to_string()));
                    ui.close();
                }
                // A file on disk: where it is, and another file in its place (every clip using it follows).
                if let Some(path) = m["path"].as_str().filter(|p| !p.is_empty()) {
                    if ui.button("Show in Explorer").on_hover_text(path).clicked() {
                        crate::exports::reveal(std::path::Path::new(path));
                        ui.close();
                    }
                    if ui.button("Replace the file…").on_hover_text("Point this item at another file: every clip using it follows").clicked() {
                        let mut d = rfd::FileDialog::new();
                        if let Some(dir) = std::path::Path::new(path).parent() {
                            d = d.set_directory(dir);
                        }
                        if let Some(f) = d.pick_file() {
                            actions.push(Action::Relink(Some(id.clone()), f));
                        }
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
    Value::Object(rects)
}
}

#[cfg(test)]
mod tests {
    use super::*;

    fn media() -> Vec<Value> {
        vec![
            json!({ "id": "a", "name": "Street loop", "video": { "duration": 4 } }),
            json!({ "id": "b", "name": "amen break", "audio": { "duration": 8 } }),
            json!({ "id": "c", "name": "Cover photo" }),
            json!({ "id": "d", "name": "Blue", "origin": "generator", "generator": { "type": "solid" } }),
        ]
    }

    fn ids(v: Vec<&Value>) -> Vec<&str> {
        v.into_iter().map(|m| m["id"].as_str().unwrap()).collect()
    }

    #[test]
    fn the_bin_finds_by_name_and_kind() {
        let m = media();
        let none = |_: &str| 0;
        assert_eq!(ids(listed(&m, "", Sort::Added, &none)), ["a", "b", "c", "d"]);
        assert_eq!(ids(listed(&m, "LOOP", Sort::Added, &none)), ["a"]);
        assert_eq!(ids(listed(&m, "audio", Sort::Added, &none)), ["b"]);
        assert_eq!(ids(listed(&m, "generator", Sort::Added, &none)), ["d"]);
        // Every word must be there.
        assert_eq!(ids(listed(&m, "cover image", Sort::Added, &none)), ["c"]);
        assert!(listed(&m, "cover video", Sort::Added, &none).is_empty());
    }

    #[test]
    fn the_bin_sorts() {
        let m = media();
        let used = |id: &str| if id == "a" || id == "c" { 2 } else { 0 };
        assert_eq!(ids(listed(&m, "", Sort::Name, &used)), ["b", "d", "c", "a"]);
        assert_eq!(ids(listed(&m, "", Sort::Kind, &used)), ["a", "c", "b", "d"]);
        // Unused first, each group in the order added.
        assert_eq!(ids(listed(&m, "", Sort::Unused, &used)), ["b", "d", "a", "c"]);
    }
}

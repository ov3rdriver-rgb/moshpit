//! Missing media (controller.ts relink, and the Electron app's report on open): files a project names that aren't
//! there. When a project opens with any, a window lists them; Find… points one at a new file (`media.relink`
//! keeps its id, so every clip follows) and Search a folder… relinks every missing item whose file name is found
//! in a folder (and the folders inside it).

use crate::theme::T;
use crate::{Action, Snap};
use eframe::egui::{self, RichText};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

/// The media items whose file is gone (live inputs and generators have none).
pub fn missing(s: &Snap) -> Vec<Value> {
    s.project["media"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|m| m["origin"] != "live" && m.get("generator").is_none_or(Value::is_null))
        .filter(|m| m["path"].as_str().is_some_and(|p| !Path::new(p).exists()))
        .cloned()
        .collect()
}

/// A relink of `m` to `file`, probed as an import would be.
pub fn relink(lib: &media::Library, m: &Value, file: &Path) -> Result<Action, String> {
    let mut item = session::files::probe(lib, &file.to_string_lossy())?;
    item["id"] = m["id"].clone();
    if let Some(o) = m["origin"].as_str() {
        item["origin"] = json!(o);
    }
    Ok(Action::Run("media.relink".into(), json!({ "media": m["id"], "item": item })))
}

fn find_named(dir: &Path, name: &str, depth: usize) -> Option<PathBuf> {
    let entries: Vec<PathBuf> = std::fs::read_dir(dir).ok()?.filter_map(|e| e.ok().map(|e| e.path())).collect();
    if let Some(p) = entries.iter().find(|p| p.is_file() && p.file_name().is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case(name))) {
        return Some(p.clone());
    }
    if depth == 0 {
        return None;
    }
    entries.iter().filter(|p| p.is_dir()).find_map(|d| find_named(d, name, depth - 1))
}

/// Relinks for every missing item whose file name turns up under `dir` (four folders deep).
pub fn search(lib: &media::Library, items: &[Value], dir: &Path) -> (Vec<Action>, usize) {
    let mut out = vec![];
    for m in items {
        let Some(name) = m["path"].as_str().and_then(|p| Path::new(p).file_name()).map(|n| n.to_string_lossy().into_owned()) else { continue };
        if let Some(f) = find_named(dir, &name, 4)
            && let Ok(a) = relink(lib, m, &f)
        {
            out.push(a);
        }
    }
    let n = out.len();
    (out, n)
}

/// The window. `open` closes it when the list is empty or on Close.
pub fn show(ctx: &egui::Context, s: &Snap, lib: &media::Library, open: &mut bool, actions: &mut Vec<Action>) {
    if !*open {
        return;
    }
    let items = missing(s);
    if items.is_empty() {
        *open = false;
        return;
    }
    let mut keep = true;
    egui::Window::new("Missing media").open(&mut keep).collapsible(false).default_width(480.0).show(ctx, |ui| {
        ui.label(RichText::new("These files aren't where the project says. Clips using them render without them until they're found.").small().color(T.dim));
        egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
            for m in &items {
                ui.horizontal(|ui| {
                    if ui.button("Find…").clicked() {
                        let name = m["path"].as_str().and_then(|p| Path::new(p).file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                        if let Some(f) = rfd::FileDialog::new().set_file_name(name).pick_file() {
                            match relink(lib, m, &f) {
                                Ok(a) => actions.push(a),
                                Err(e) => actions.push(Action::Status(e)),
                            }
                        }
                    }
                    ui.vertical(|ui| {
                        ui.label(m["name"].as_str().unwrap_or("?"));
                        ui.label(RichText::new(m["path"].as_str().unwrap_or("")).small().color(T.warn));
                    });
                });
            }
        });
        ui.horizontal(|ui| {
            if ui.button("Search a folder…").on_hover_text("Relink every missing file found by name in a folder (and the folders inside it)").clicked() {
                if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                    let (acts, n) = search(lib, &items, &dir);
                    actions.extend(acts);
                    actions.push(Action::Status(format!("Found {n} of {} missing file{}.", items.len(), if items.len() == 1 { "" } else { "s" })));
                }
            }
            if ui.button("Close").clicked() {
                *open = false;
            }
        });
    });
    if !keep {
        *open = false;
    }
}

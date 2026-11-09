//! Help: the keyboard shortcuts (F1) and the third-party licences (THIRD-PARTY.txt beside the executable, as
//! native/scripts/package.ps1 writes it).

use crate::theme::T;
use eframe::egui::{self, RichText};

#[derive(Default, PartialEq, Clone, Copy)]
pub enum Open {
    #[default]
    None,
    Keys,
    Licences,
}

const KEYS: &[(&str, &[(&str, &str)])] = &[
    ("Project", &[("Ctrl+N", "new project"), ("Ctrl+O", "open"), ("Ctrl+S / Ctrl+Shift+S", "save / save as"), ("Ctrl+E", "export"), ("Ctrl+Z / Ctrl+Shift+Z", "undo / redo")]),
    ("Playback", &[("Space", "play / pause"), ("J / K / L", "backwards / stop / forwards (again: faster)"), ("Left / Right", "a frame (Shift: 10)"), ("Up / Down", "previous / next edit point"), ("Home / End", "start / end"), ("I / O", "loop in / out"), ("M", "marker at the playhead")]),
    (
        "Editing",
        &[
            ("A / T / B", "Selection / Trim / Blade tool"),
            ("Ctrl+K, Ctrl+B", "split at the playhead"),
            ("Delete (Shift: ripple)", "remove the selection"),
            ("Shift/Ctrl-click", "select more"),
            ("Y / Alt+Y", "select forward on the track / every track"),
            (", / . (Shift: 5)", "nudge the selection"),
            ("Ctrl+C / Ctrl+V", "copy / paste clips"),
            ("Ctrl+D", "duplicate"),
            ("Ctrl+G", "combine into a mosh clip"),
            ("Ctrl+J", "consolidate: render the clip into its only source"),
            ("D", "disable / enable"),
            ("Alt-drag", "slip (Trim tool: Alt on an edge rolls)"),
            ("Ctrl-drag", "drop a copy"),
            ("N", "cycle snapping"),
            ("Shift+Z", "fit the timeline"),
        ],
    ),
    ("Look", &[("R / Shift+R", "reseed the comp / next take of the clip"), ("V", "variations"), ("S", "resample this frame into the clip's sources"), ("Wheel on the monitor", "zoom (middle-drag pans, double-click fits)"), ("Right-click a setting", "automate, LFO, macro, MIDI / OSC learn")]),
];

/// One-line help for every effect and setting: packages/engine/src/help.ts, exported to help.json (re-export it
/// with `node -e "import('./packages/engine/src/help.ts')…"` as CLAUDE.md says when the TypeScript text changes).
fn table() -> &'static serde_json::Value {
    static T: std::sync::OnceLock<serde_json::Value> = std::sync::OnceLock::new();
    T.get_or_init(|| serde_json::from_str(include_str!("help.json")).unwrap_or_default())
}

/// What an effect does.
pub fn effect(kind: &str) -> Option<&'static str> {
    table()["effects"][kind].as_str()
}

/// What a setting does ("base" for the base mix).
pub fn param(kind: &str, key: &str) -> Option<&'static str> {
    table()["params"][kind][key].as_str()
}

pub fn show(ctx: &egui::Context, open: &mut Open) {
    let mut keep = true;
    match *open {
        Open::None => return,
        Open::Keys => {
            egui::Window::new("Keyboard shortcuts").open(&mut keep).collapsible(false).default_width(460.0).show(ctx, |ui| {
                egui::ScrollArea::vertical().max_height(520.0).show(ui, |ui| {
                    for (group, keys) in KEYS {
                        ui.label(RichText::new(*group).strong());
                        egui::Grid::new(group).num_columns(2).spacing([16.0, 2.0]).show(ui, |ui| {
                            for (k, what) in *keys {
                                ui.monospace(*k);
                                ui.label(RichText::new(*what).color(T.dim));
                                ui.end_row();
                            }
                        });
                        ui.add_space(6.0);
                    }
                });
            });
        }
        Open::Licences => {
            let text = std::env::current_exe().ok().and_then(|e| std::fs::read_to_string(e.with_file_name("THIRD-PARTY.txt")).ok());
            egui::Window::new("Third-party licences").open(&mut keep).collapsible(false).default_width(520.0).show(ctx, |ui| match &text {
                Some(t) => {
                    egui::ScrollArea::vertical().max_height(480.0).show(ui, |ui| {
                        ui.monospace(t);
                    });
                }
                None => {
                    ui.label("This build runs from the source tree: the packaged app lists every crate and its licence in THIRD-PARTY.txt beside the executable (native/scripts/package.ps1 writes it).");
                }
            });
        }
    }
    if !keep {
        *open = Open::None;
    }
}

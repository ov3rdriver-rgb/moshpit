//! Help: the Quick guide (F1), the keyboard shortcuts, the walkthrough offered on first launch, and the third-party
//! licences (THIRD-PARTY.txt beside the executable, as native/scripts/package.ps1 writes it).

use crate::theme::T;
use eframe::egui::{self, RichText};

#[derive(Default, PartialEq, Clone, Copy)]
pub enum Open {
    #[default]
    None,
    Guide,
    Keys,
    Licences,
}

/// The Quick guide (the Electron Guide's sections, for this app's controls).
const GUIDE: &[(&str, &[&str])] = &[
    ("Start", &[
        "Drop images, video or audio anywhere (or Import… in the bin). Drag them onto a track, or double-click to put them at the playhead.",
        "Click a clip to edit it in the rack on the left: its sources, base mix and effect chain. Add effect… adds one; drag an effect's name to reorder.",
        "R reseeds, S resamples the frame back into the clip's sources, V auditions six takes. Ctrl+E exports; File > Export this frame as PNG for stills up to 8K.",
    ]),
    ("Make a still move", &[
        "Right-click any slider > Animate with an LFO: a sine, saw, step or noise sweep in tempo, per clip or per second.",
        "Transform and Wave move the picture; Feedback, Datamosh bleed, Stutter and Slit-scan smear that motion over time.",
        "Try the recipes Moving datamosh, Kaleido tunnel or Slit-scan drift. Space plays; a still becomes 4 s long when you play it.",
    ]),
    ("Music", &[
        "Put songs or stems on audio tracks. Detect finds the tempo (right-click a sound in the bin for its BPM and key); snapping follows beats and bars.",
        "Right-click a slider > Automate with a curve, or from audio. Lanes sit under the track they drive; P draws steps, Alt-drag bends a segment.",
        "Triggers (Comp tab) fire on beats, bars, onsets or markers: reseed, toggle, gate, switch recipes or takes, resample.",
        "Macros (Comp tab): right-click a slider > Map to a macro; one knob turns everything mapped to it.",
        "F on a track header freezes it: a rendered video plays instead of its clips while you work on the others.",
    ]),
    ("Go deeper", &[
        "Right-click a video clip > Codec mosh: a real broken-codec datamosh, or one clip's motion spliced onto another.",
        "Nodes (over the monitor; Both shows them side by side) wrap a clip in a graph: blend, key, delay and branch around its chain.",
        "Tools: A select, T trim (ripple, roll, slip, slide), B blade, P pencil. J/K/L shuttle; F9–F12 edit from the bin item you clicked. A on a header is auto-select. Shift/Ctrl-click headers and Ctrl+G groups tracks.",
    ]),
    ("Live", &[
        "Live > output on a second screen, a camera, the mic; Spout sends the picture to VJ software.",
        "Right-click a slider > Learn MIDI / OSC, then move a knob. MIDI notes and OSC can fire triggers.",
        "Scripts and AI assistants can drive the open app: the control API, and `cli mcp` as an MCP server.",
    ]),
];

/// The walkthrough's steps (offered on first launch): a title and what to do.
pub const TOUR: &[(&str, &str)] = &[
    ("Welcome", "This is a glitch-art tool: pictures, video and sound go in, effects mosh them, and stills or video come out. Six short steps."),
    ("The bin", "On the right. Drop files on the window, or use Import…. Use sample pictures below to start with three generated ones."),
    ("The timeline", "At the bottom. Drag bin items onto a track; drag clips to move them, their edges to trim. Space plays."),
    ("The rack", "On the left: the selected clip's sources, base mix and effects. Pick a Recipe… for a whole look, or Add effect… one at a time."),
    ("Make it move", "Right-click any slider: Animate with an LFO, Automate with a curve, map it to a macro or a MIDI knob."),
    ("Out", "Ctrl+E exports video (H.264, ProRes, WebM, GIF); File > Export this frame as PNG makes stills up to 8K. Help > Quick guide (F1) has the rest."),
];

const KEYS: &[(&str, &[(&str, &str)])] = &[
    ("Project", &[("F1", "Quick guide"), ("?", "info view"), ("Ctrl+N", "new project"), ("Ctrl+O", "open"), ("Ctrl+S / Ctrl+Shift+S", "save / save as"), ("Ctrl+E", "export"), ("Ctrl+Z / Ctrl+Shift+Z", "undo / redo")]),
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
    ("Look", &[("R / Shift+R", "reseed the comp / next take of the clip"), ("V", "variations"), ("X / Shift+X", "roll the clip's effects / roll the comp's look"), ("Q", "A/B: back to the look before the last roll"), ("S", "resample this frame into the clip's sources"), ("Wheel on the monitor", "zoom (middle-drag pans, double-click fits)"), ("Right-click a setting", "automate, LFO, macro, MIDI / OSC learn")]),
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

/// The walkthrough window (offered on first launch, and from Help). Returns true once it's finished or skipped.
pub fn tour(ctx: &egui::Context, step: &mut Option<usize>, actions: &mut Vec<crate::Action>) -> bool {
    let Some(i) = *step else { return false };
    let (title, text) = TOUR[i.min(TOUR.len() - 1)];
    let mut done = false;
    egui::Window::new(format!("Walkthrough · {} of {}", i + 1, TOUR.len())).collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
        ui.label(RichText::new(title).strong());
        ui.label(text);
        if i == 1 && ui.button("Use sample pictures").on_hover_text("Three generated pictures (a gradient, a solid colour and a title) in the bin and on the timeline").clicked() {
            for g in ["gradient", "solid", "text"] {
                actions.push(crate::Action::Generator(g.into()));
            }
        }
        ui.horizontal(|ui| {
            if i > 0 && ui.button("Back").clicked() {
                *step = Some(i - 1);
            }
            if i + 1 < TOUR.len() {
                if ui.button("Next").clicked() {
                    *step = Some(i + 1);
                }
                if ui.button("Skip").clicked() {
                    done = true;
                }
            } else if ui.button("Done").clicked() {
                done = true;
            }
        });
    });
    if done {
        *step = None;
    }
    done
}

pub fn show(ctx: &egui::Context, open: &mut Open) {
    let mut keep = true;
    match *open {
        Open::None => return,
        Open::Guide => {
            egui::Window::new("Quick guide").open(&mut keep).collapsible(false).default_width(560.0).show(ctx, |ui| {
                egui::ScrollArea::vertical().max_height(560.0).show(ui, |ui| {
                    for (title, lines) in GUIDE {
                        ui.label(RichText::new(*title).strong());
                        for l in *lines {
                            ui.label(format!("· {l}"));
                        }
                        ui.add_space(6.0);
                    }
                    ui.label(RichText::new("Point at anything for its tooltip; Help > Info view (?) shows them at once. Help > Keyboard shortcuts lists the keys, and Report a bug saves what's needed to fix one.").small().color(T.dim));
                });
            });
        }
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

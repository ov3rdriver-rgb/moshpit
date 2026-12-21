//! The desktop app (working name `app`; NATIVE-PLAN N4). Panels: the bin (right), the rack (left), the monitor
//! (centre), the timeline (bottom), a transport and menus on top. The document lives in `control` and the
//! control API runs inside the app (`~/.moshpit/control.json`), so scripts, the MCP server and the e2e tests drive
//! exactly what the window shows. Each frame the panels draw from a snapshot of the document and queue actions,
//! which run afterwards under one short lock.

#![windows_subsystem = "windows"]

mod autosave;
mod bin;
mod codecmosh;
mod drops;
mod edits;
mod exports;
mod gizmo;
mod maskgizmo;
mod help;
mod icons;
mod host;
mod mixer;
mod missing;
#[cfg(feature = "motion")]
mod motion_rack;
mod monitor;
mod nodes;
mod panels;
mod perform;
mod keys;
mod presets;
mod versions;
mod rack;
mod recent;
mod report;
mod resample;
mod scrub;
mod palette;
mod settings;
mod shuffle;
mod tempo;
mod theme;
mod thumbs;
mod timeline;
mod update;
mod variations;
mod visible;

// Frames are large and render threads allocate them at once: Windows' default heap serialises that.
#[global_allocator]
static ALLOC: mimalloc::MiMalloc = mimalloc::MiMalloc;

use control::{Control, Doc, Renderer, Server};
use eframe::egui::{self, Key, KeyboardShortcut, Modifiers};
use media::Library;
use modulate::Timeline;
use serde_json::{Value, json};
use session::files::Files;
use session::player::{MakeProvider, Options, Player};
use std::path::PathBuf;
use std::sync::Arc;
use theme::T;

/// What the panels ask for; run after drawing.
pub enum Action {
    Run(String, Value),
    /// A new motion comp on the timeline at the playhead, its clip selected (the rack shows its layers).
    #[cfg(feature = "motion")]
    NewMotion,
    /// app.motion from the control API, and where its answer goes.
    #[cfg(feature = "motion")]
    Motion(Value, host::Reply),
    /// A slider drag: merged into one undo step while `key` stays the same.
    Merged(String, Value, String),
    EndMerge,
    Select(Option<String>),
    Seek(f64),
    TogglePlay,
    Undo,
    Redo,
    /// Step through the undo history: back (negative) or forward that many steps.
    History(i32),
    /// Paste copied effects into a chain (None: the selected clip's, else the comp's final chain).
    PasteEffects(Vec<Value>, Option<String>),
    Import(Vec<PathBuf>),
    /// Put a media item on the timeline at the playhead (on the selected track, or the top one).
    Place(String),
    /// A new generator (solid, gradient, text) at the comp's size, into the bin and onto the timeline.
    Generator(String),
    /// Automate a setting (its target) with a "curve" or from "audio": a lane and a clip, one undo step.
    Automate(Value, String),
    /// A new macro with this setting mapped to it, one undo step.
    MapNewMacro(Value),
    /// Show the mixer (true) or the lanes.
    Mixer(bool),
    /// Learn MIDI / OSC for a setting (None cancels).
    Learn(Option<Value>),
    /// A control message (from the API, as if from MIDI or OSC).
    Control(live::Event),
    /// A Live menu choice.
    Perform(perform::Do),
    /// Open the variations grid.
    Variations,
    /// Show the node editor (true) or the monitor.
    Nodes(bool),
    /// Freeze a picture track (render it to a video and play that), thaw it, or refreeze it when stale.
    Freeze(String),
    /// Flatten a frozen track: its video becomes its one clip.
    Flatten(String),
    /// Ask before flattening (the UI's right-click).
    AskFlatten(String),
    /// Detect the tempo from the selected (or first) audio clip.
    DetectTempo,
    /// Set (or clear) the loop region.
    Loop(Option<(f64, f64)>),
    /// Edit another comp (the playhead goes to its start, the selection and the loop clear).
    OpenComp(String),
    /// Open a nested comp or group from its clip, remembering where to come back to.
    OpenNested(String),
    /// Back to the comp a nested one was opened from.
    CompBack,
    /// Codec mosh a clip: drop its keyframes (false), or splice the next clip into it (true).
    CodecMosh(String, bool),
    /// Nest a comp on the timeline at the playhead (on the selected track, or the top one).
    PlaceComp(String),
    /// A new empty comp, or a duplicate of this one, opened.
    NewComp(Option<String>),
    /// Render this frame as a PNG (with alpha) at a long side, to a file, on a thread.
    Still(String, f64),
    /// Wait for a click on the monitor to set a colour or a point (None cancels).
    Pick(Option<monitor::Pick>),
    /// Click the monitor at (u, v) (0-1) for the waiting pick (the control API's app.pick).
    PickAt(f64, f64),
    /// Input for the next frames (the control API's app.input): events with modifiers held.
    Input(Vec<egui::Event>, egui::Modifiers, host::Reply),
    /// Files dropped on the window by the control API (app.input {drop}), in the next frame's input.
    InjectDrop(Vec<PathBuf>),
    /// Answer the recovery offer: bring the newest snapshot back (true) or drop it (false).
    Recover(bool),
    /// The control API's app.update: check, download or install, and answer the state.
    Update(Value, host::Reply),
    /// Resample this frame into the target clip (a mode, or the rack's).
    Resample(Option<resample::Mode>, Option<String>),
    /// Resample a range (default: the loop, else the comp) into a clip (default: the target clip).
    ResampleRange(Option<(f64, f64)>, Option<resample::Mode>, Option<String>),
    /// Consolidate a clip (default: the target clip; Ctrl+J).
    Consolidate(Option<String>),
    /// The rack's resample mode.
    ResampleMode(resample::Mode),
    /// Link or unlink a clip's picture and sound (Ctrl+L).
    ToggleLink(String),
    /// A dissolve on the selected clips' cuts, or off (Ctrl+T).
    ToggleTransition,
    /// The bin item F9–F12 use (a click in the bin).
    BinSelect(Option<String>),
    /// F9 insert, F10 overwrite, F11 replace, F12 on top, Shift+F12 append.
    BinEdit(edits::Edit),
    /// Split at the playhead (Ctrl+K): the selection and auto-selected tracks.
    Split,
    /// A mosh clip over the tracks below.
    AddMosh,
    /// Close the gap at the playhead on the current track.
    CloseGap,
    /// Show the Fit handles on the monitor.
    Handles(bool),
    /// The monitor alone (the rack, bin and timeline hidden): on, off, or (None) the other.
    MonitorOnly(Option<bool>),
    /// This frame at the comp's full size, onto the clipboard as a picture.
    CopyFrame,
    /// Open or close Help > Change shortcuts.
    KeysWindow(bool),
    /// The bin's picked items into a folder (None: out of theirs).
    BinFolder(Option<String>),
    /// Change shortcuts: id → key name, or null for its own key again ("" for none).
    Keys(Vec<(String, Option<String>)>),
    /// Open the Export dialog (true: with one file per section ticked).
    ExportDialog(bool),
    /// Save as the next numbered version beside the project (song-v2.mosh).
    SaveVersion,
    /// Go back to an earlier autosave (its file).
    Restore(PathBuf),
    /// Copy the project and every file it uses into a folder.
    Collect(PathBuf),
    /// The metronome during playback, and following incoming MIDI clock (tempo, start and stop).
    Metronome(bool),
    FollowClock(bool),
    /// The monitor's before view (effects off) and its guide.
    Before(bool),
    Guides(String),
    /// Write a bug report into a folder (the control API's app.report).
    Report(PathBuf),
    /// Another launch: come to the front, and open its project (asking about unsaved changes first).
    Focus(Option<PathBuf>),
    /// Record live hits as markers (on / off).
    RecordHits(bool),
    /// A bin item dropped on a track.
    DropItem(drops::BinItem, drops::Spot),
    /// A bin item dropped on the rack: a source of the selected clip.
    DropSource(drops::BinItem),
    /// Paste a clipboard image into the bin and onto the timeline.
    PasteImage,
    /// While a clip is trimmed: the monitor shows this frame of this project (the edit as it would be), keyed by
    /// the edit; None goes back to the playhead.
    Preview(Option<(Value, f64, String)>),
    /// Detect a bin item's tempo and key, and set the project's tempo from it.
    DetectTempoOf(String),
    /// Relink a missing media item to a file (Some(media)), or every missing item found in a folder (None).
    Relink(Option<String>, PathBuf),
    /// Group picture tracks into a comp behind one clip (Ctrl+G with tracks selected).
    GroupTracks(Vec<String>),
    /// Roll the dice: fresh settings for the target chain (first), a fresh look (second); one undo step.
    Roll(bool, bool),
    /// Back to the look before the last roll, A/B or morphed preset (and again to come back).
    AbSwap,
    /// How long looks glide when they change (ms; 0 cuts).
    MorphMs(f64),
    /// Load a v1 preset into a clip: morphed when its chain matches the clip's, else at once.
    PresetLoad(String, Value),
    /// Take five colours from a bin item and put them on the target chain's colour settings.
    TakePalette(String),
    Status(String),
}

/// The document as the panels see it this frame.
#[derive(Clone)]
pub struct Snap {
    pub project: Value,
    pub comp: Value,
    pub frame: f64,
    pub playing: bool,
    pub selected: Option<String>,
    pub rev: u64,
    pub path: Option<PathBuf>,
    pub dirty: bool,
    pub can_undo: bool,
    pub can_redo: bool,
    /// What the last steps did, newest first: the ones undo takes back, and the ones redo brings back.
    pub undo_names: Vec<String>,
    pub redo_names: Vec<String>,
    /// MIDI inputs and the OSC port.
    pub live_status: String,
    /// The setting waiting for MIDI / OSC learn.
    pub learning: Option<Value>,
    /// The last control message.
    pub last_control: Option<String>,
    /// The loop region (in, out: frames, out exclusive), if one is set: playback loops it and export renders it.
    pub loop_range: Option<(f64, f64)>,
    /// What Resample (S) does with the render in a clip.
    pub resample_mode: resample::Mode,
    /// The bin item clicked last.
    pub bin_sel: Option<String>,
    /// How long looks glide (ms), and whether Q has a look to swap back to.
    pub morph_ms: f64,
    pub has_ab: bool,
    /// The metronome clicks during playback; MIDI clock is followed.
    pub metronome: bool,
    pub midi_clock: bool,
}

impl Snap {
    /// What plays: the loop region if set, else the whole comp (player.ts playRange).
    pub fn play_range(&self) -> (f64, f64) {
        let n = self.comp["frames"].as_f64().unwrap_or(1.0).max(1.0);
        let (a, b) = self.loop_range.filter(|(a, b)| b > a).unwrap_or((0.0, n));
        (a.min(n - 1.0).max(0.0), b.min(n).max(1.0))
    }
}

impl Snap {
    pub fn media(&self, id: &str) -> Option<&Value> {
        self.project["media"].as_array()?.iter().find(|m| m["id"] == id)
    }
    /// The selected audio clip, with its track.
    pub fn selected_audio(&self) -> Option<(&Value, &Value)> {
        let sel = self.selected.as_deref()?;
        self.comp["audio"].as_array()?.iter().find_map(|t| t["clips"].as_array()?.iter().find(|k| k["id"] == sel).map(|k| (t, k)))
    }
    /// The selected automation clip.
    pub fn selected_auto(&self) -> Option<&Value> {
        let sel = self.selected.as_deref()?;
        self.comp["automation"].as_array()?.iter().find_map(|t| t["clips"].as_array()?.iter().find(|k| k["id"] == sel))
    }
    /// The selected track (picture): the one selected, or the selected clip's.
    pub fn selected_track(&self) -> Option<&Value> {
        let sel = self.selected.as_deref()?;
        let tracks = self.comp["tracks"].as_array()?;
        tracks.iter().find(|t| t["id"] == sel).or_else(|| self.selected_clip().map(|(ti, _)| &tracks[ti]))
    }
    /// Whether the selection is a track itself (not a clip on it).
    pub fn track_selected(&self) -> bool {
        self.selected.as_deref().is_some_and(|sel| self.comp["tracks"].as_array().is_some_and(|ts| ts.iter().any(|t| t["id"] == sel)))
    }
    /// The selected clip (picture), with its track index.
    pub fn selected_clip(&self) -> Option<(usize, &Value)> {
        let sel = self.selected.as_deref()?;
        self.comp["tracks"].as_array()?.iter().enumerate().find_map(|(ti, t)| t["clips"].as_array()?.iter().find(|k| k["id"] == sel).map(|k| (ti, k)))
    }
}

struct Native {
    lib: Arc<Library>,
}

impl Renderer for Native {
    fn render(&self, project: &model::Project, comp: &str, frame: f64, long_side: f64) -> Result<engine::Frame, String> {
        let tl = Timeline::of(project)?;
        let files = Files::new(self.lib.clone()).with_gpu(session::files::shared_gpu());
        let mut notes = vec![];
        // The live audio input, when one runs, reads as the track "live".
        let sampler = audio::input::with_live(audio::cache::sampler(&self.lib, &tl, &mut notes));
        let mut session = ::timeline::Session::new(&tl, &files);
        match &sampler {
            Ok(s) => session = session.with_sampler(s),
            Err(Some(s)) => session = session.with_sampler(s),
            Err(None) => {}
        }
        session.render(comp, frame, Some(long_side))
    }
}

/// Playback: the session's player, for one revision of the project.
struct Playing {
    player: Player,
    rev: u64,
    comp: String,
    range: (f64, f64),
    /// The metronome was mixed into its sound.
    click: bool,
}

/// What to do once unsaved changes are dealt with.
#[derive(Clone)]
enum Pending {
    Open(Option<PathBuf>),
    New,
    Quit,
    /// Download the update found and install it.
    Update,
}

pub struct App {
    ctl: Arc<Control>,
    lib: Arc<Library>,
    _server: Option<Server>,
    host: host::Inbox,
    monitor: monitor::Monitor,
    playing: Option<Playing>,
    timeline: timeline::View,
    rack: rack::View,
    exports: exports::Queue,
    export_dialog: Option<exports::Dialog>,
    status: String,
    confirm: Option<Pending>,
    quitting: bool,
    rate: (std::time::Instant, f64, f64),
    live: live::Live,
    inputs: Option<live::Inputs>,
    perform: perform::Perform,
    ctx: egui::Context,
    variations: Option<variations::Variations>,
    nodes: nodes::View,
    stage_nodes: bool,
    /// Freezes rendering in the export queue.
    freezing: Vec<Freezing>,
    /// The help window open, and a still on its way (its file, and the outcome).
    help: help::Open,
    still: Option<(String, std::sync::mpsc::Receiver<Result<(usize, usize), String>>)>,
    /// Changed keyboard shortcuts.
    keys: keys::Keys,
    /// A project being collected into a folder.
    collecting: Option<std::sync::mpsc::Receiver<Result<versions::Collected, String>>>,
    /// A frame on its way to the clipboard.
    copying: Option<std::sync::mpsc::Receiver<Result<(usize, usize), String>>>,
    /// The monitor alone: the rack, bin and timeline are hidden.
    monitor_only: bool,
    /// Recent projects, and the window title last set.
    recent: recent::Recent,
    title: String,
    /// Codec moshes rendering.
    moshing: Vec<codecmosh::Job>,
    /// A tempo detection on its way.
    detect: Option<tempo::Detect>,
    autosave: autosave::Autosave,
    updates: update::Updates,
    /// Snapshots left by sessions that didn't save, newest first, still to answer.
    recover: Vec<autosave::Snapshot>,
    /// A setting waiting for a click on the monitor.
    pick: Option<monitor::Pick>,
    /// J/K/L shuttle: frames of comp time per frame of real time (negative: backwards; 0: off), where the playhead
    /// is between frames, and when it last moved.
    shuttle: (f64, f64, std::time::Instant),
    /// Playback stops at the end (or the loop region's end) in place of going round again (the transport's loop button).
    no_loop: bool,
    /// The look before the last roll (Q swaps to it), a glide under way, its length (ms), and the dice.
    ab: Option<shuffle::State>,
    morph: Option<(shuffle::Morph, Vec<(String, Value)>)>,
    morph_ms: f64,
    dice: shuffle::Dice,
    /// Injected input waiting for its frame, one batch a frame.
    inject: std::collections::VecDeque<(Vec<egui::Event>, egui::Modifiers, host::Reply)>,
    /// Answers for injected input handled this frame (sent once it's drawn).
    injected: Vec<host::Reply>,
    /// Resamples rendering, and what Resample does with the render (the rack's setting).
    resampling: Vec<resample::Job>,
    resample_mode: resample::Mode,
    /// The bin item clicked last (F9–F12 place it).
    bin_sel: Option<String>,
    bin: bin::View,
    /// Thumbnails, filmstrips and waveforms.
    thumbs: thumbs::Thumbs,
    /// The Missing media window is open, and the project it was last checked for.
    missing_open: bool,
    missing_checked: Option<Option<PathBuf>>,
    /// Files to drop on the window in the next frame (the control API), and the bin rows' rectangles last frame.
    drop_next: Vec<PathBuf>,
    bin_geometry: Value,
    /// A frozen track waiting for Flatten to be confirmed.
    flatten_ask: Option<String>,
    /// The comps nested ones were opened from (and their frames), for Back.
    comp_stack: Vec<(String, f64)>,
    /// The monitor and the node editor side by side.
    stage_split: bool,
    /// The settings in effect, as last saved, and the Settings window.
    settings: settings::Settings,
    saved_settings: settings::Settings,
    settings_open: bool,
    /// The walkthrough's step, while it shows.
    tour: Option<usize>,
    /// Recent status messages (for bug reports).
    status_log: Vec<String>,
    /// Sound snippets while the playhead is dragged.
    scrub: scrub::Scrub,
    /// The revision the comp's length was last checked at.
    grown_rev: u64,
}

/// A freeze on its way: the track, its render and the span it covers.
struct Freezing {
    comp: String,
    track: String,
    name: String,
    out: String,
    from: f64,
    to: f64,
    again: bool,
}

/// The comp being edited, and every other comp to switch to; new and duplicate.
fn comp_switcher(ui: &mut egui::Ui, s: &Snap, actions: &mut Vec<Action>) {
    let main = s.project["mainComp"].clone();
    let cur = s.comp["name"].as_str().unwrap_or("Comp").to_string();
    egui::ComboBox::from_id_salt("comps")
        .selected_text(format!("comp: {cur}"))
        .show_ui(ui, |ui| {
            for c in s.project["comps"].as_array().into_iter().flatten() {
                let label = format!("{}{}", c["name"].as_str().unwrap_or("?"), if c["id"] == main { "  (main)" } else { "" });
                if ui.selectable_label(c["id"] == s.comp["id"], label).clicked() && c["id"] != s.comp["id"] {
                    actions.push(Action::OpenComp(c["id"].as_str().unwrap_or("").to_string()));
                }
            }
            ui.separator();
            if ui.selectable_label(false, "New comp").clicked() {
                actions.push(Action::NewComp(None));
            }
            if ui.selectable_label(false, format!("Duplicate {cur}")).clicked() {
                actions.push(Action::NewComp(s.comp["id"].as_str().map(str::to_string)));
            }
        })
        .response
        .on_hover_text("The comp you are editing; comps nest as sources (the bin lists them)");
}

/// Wake the next frame from outside this one (a repaint asked for inside a pass can wait for other input when the
/// window is in the background).
fn wake(ctx: &egui::Context) {
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(2));
        ctx.request_repaint();
    });
}

fn project_of(v: &Value) -> Result<model::Project, String> {
    serde_json::from_value(v.clone()).map_err(|e| format!("the project doesn't read: {e}"))
}

impl App {
    fn snap(&self) -> Snap {
        let d = self.ctl.doc();
        Snap {
            project: d.project.clone(),
            comp: d.comp().clone(),
            frame: d.frame(),
            playing: d.playing(),
            selected: d.selected.clone(),
            rev: d.rev,
            path: d.path.clone(),
            dirty: d.dirty(),
            can_undo: !d.history.undo.is_empty(),
            can_redo: !d.history.redo.is_empty(),
            undo_names: d.history.undo_names.iter().rev().take(40).cloned().collect(),
            redo_names: d.history.redo_names.iter().rev().take(40).cloned().collect(),
            live_status: self.inputs.as_ref().map_or_else(|| "live input off".into(), |i| i.status()),
            learning: self.live.learn.clone(),
            last_control: self.live.last.clone(),
            loop_range: self.timeline.loop_range,
            resample_mode: self.resample_mode,
            bin_sel: self.bin_sel.clone(),
            morph_ms: self.morph_ms,
            has_ab: self.ab.is_some(),
            metronome: self.settings.metronome,
            midi_clock: self.settings.midi_clock,
        }
    }

    fn apply(&mut self, actions: Vec<Action>, s: &Snap) {
        for a in actions {
            let mut d = self.ctl.doc();
            let r = match a {
                Action::Run(name, args) => d.run(&name, &args).map(|_| ()),
                Action::Merged(name, args, key) => d.run_merged(&name, &args, &key).map(|_| ()),
                Action::EndMerge => {
                    d.end_merge();
                    Ok(())
                }
                Action::Select(c) => {
                    d.selected = c;
                    Ok(())
                }
                Action::Seek(f) => {
                    let last = (s.comp["frames"].as_f64().unwrap_or(1.0) - 1.0).max(0.0);
                    d.set_playhead(f.round().clamp(0.0, last), false);
                    Ok(())
                }
                Action::TogglePlay => {
                    let on = !d.playing();
                    // A still comp is one frame: give it 4 seconds (as the Electron app does) so animators and
                    // feedback can play.
                    if on && d.comp()["frames"].as_f64().unwrap_or(1.0) <= 1.0 {
                        let (cid, fps) = (d.comp()["id"].clone(), d.comp()["fps"].as_f64().unwrap_or(30.0));
                        if d.run("comp.set", &json!({ "comp": cid, "frames": (4.0 * fps).round() })).is_ok() {
                            self.status = "This was a single frame: made it 4 seconds long to play it (undo to go back).".into();
                        }
                    }
                    d.set_playing(on);
                    Ok(())
                }
                Action::Undo => {
                    d.undo();
                    Ok(())
                }
                Action::Redo => {
                    d.redo();
                    Ok(())
                }
                Action::History(n) => {
                    for _ in 0..n.abs() {
                        if !(if n < 0 { d.undo() } else { d.redo() }) {
                            break;
                        }
                    }
                    Ok(())
                }
                Action::PasteEffects(effects, target) => {
                    let target = target.or_else(|| s.selected_clip().and_then(|(_, k)| k["id"].as_str().map(str::to_string))).unwrap_or_else(|| format!("final:{}", s.comp["id"].as_str().unwrap_or("")));
                    let n = effects.len();
                    d.run("effect.paste", &json!({ "target": target, "effects": effects })).map(|_| {
                        self.status = format!("Pasted {n} effect{}{}.", if n == 1 { "" } else { "s" }, if target.starts_with("final:") { " onto the comp's final chain" } else { "" });
                    })
                }
                Action::Import(paths) => {
                    drop(d);
                    self.import(paths, s);
                    Ok(())
                }
                Action::Place(media) => {
                    drop(d);
                    self.place(&media, s)
                }
                Action::Generator(kind) => {
                    drop(d);
                    self.generator(&kind, s)
                }
                #[cfg(feature = "motion")]
                Action::NewMotion => {
                    drop(d);
                    self.new_motion(s)
                }
                #[cfg(feature = "motion")]
                Action::Motion(p, reply) => {
                    drop(d);
                    let _ = reply.send(self.motion_api(&p, s));
                    Ok(())
                }
                Action::Automate(target, kind) => {
                    drop(d);
                    self.automate(target, &kind, s)
                }
                Action::MapNewMacro(target) => {
                    let key = format!("macro:{}", s.rev);
                    let r = d.run_merged("macro.add", &json!({ "comp": s.comp["id"] }), &key).and_then(|m| d.run_merged("macro.map", &json!({ "macro": m, "target": target }), &key));
                    d.end_merge();
                    if r.is_ok() {
                        self.rack.show_comp();
                        self.status = "Mapped to a new macro: it's on the rack's Comp tab, under Macros.".into();
                    }
                    r.map(|_| ())
                }
                Action::Learn(t) => {
                    self.status = match &t {
                        Some(t) => format!("Learning: move a MIDI knob, press a key or send an OSC message for {} (Esc cancels).", rack::target_label(s, t)),
                        None => "Stopped learning.".into(),
                    };
                    self.live.learn = t;
                    Ok(())
                }
                Action::BinFolder(folder) => {
                    let ids: Vec<String> = self.bin.picked.iter().cloned().collect();
                    d.run("media.folder", &json!({ "media": ids, "folder": folder })).map(|_| ())
                }
                Action::KeysWindow(on) => {
                    self.keys.open = on;
                    Ok(())
                }
                Action::Keys(set) => {
                    drop(d);
                    let mut r = Ok(());
                    for (id, key) in set {
                        r = r.and(match key.as_deref() {
                            None => self.keys.reset(&id),
                            Some("") => self.keys.bind(&id, None),
                            Some(k) => match keys::Combo::parse(k) {
                                Some(c) => self.keys.bind(&id, Some(c)),
                                None => Err(format!("{k} is not a key (as in Ctrl+Shift+S).")),
                            },
                        });
                    }
                    r
                }
                Action::ExportDialog(sections) => {
                    drop(d);
                    self.export_dialog = Some(exports::Dialog::new(s, &self.settings).by_section(sections));
                    Ok(())
                }
                Action::SaveVersion => {
                    let path = d.path.clone();
                    drop(d);
                    match path {
                        // No file yet: an ordinary save names it.
                        None => {
                            self.save(false);
                        }
                        Some(was) => {
                            let next = versions::next_version(&was, &|p| p.exists());
                            match self.ctl.doc().save(Some(next)) {
                                Ok(p) => {
                                    self.autosave.saved(Some(&p), Some(&was));
                                    self.status = format!("Saved a new version, {}: the one before stays as it was.", p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
                                }
                                Err(e) => self.status = e,
                            }
                        }
                    }
                    Ok(())
                }
                Action::Restore(file) => match autosave::read(&file) {
                    Some(snap) => {
                        // What is open now goes into the history first, so this can be undone the same way.
                        let _ = self.autosave.write(&d, true);
                        *d = Doc::recovered(snap.project.clone(), d.path.clone(), &snap.comp, snap.frame);
                        self.status = format!("Went back to the autosave from {}: save to keep it (what was open is in Earlier autosaves).", snap.when());
                        Ok(())
                    }
                    None => Err("That autosave can't be read.".into()),
                },
                Action::Collect(folder) => {
                    let project = d.project.clone();
                    let stem = d.path.as_ref().and_then(|p| p.file_stem()).map_or_else(|| "Untitled".to_string(), |n| n.to_string_lossy().into_owned());
                    drop(d);
                    let (tx, rx) = std::sync::mpsc::channel();
                    let ctx = self.ctx.clone();
                    std::thread::spawn(move || {
                        let _ = tx.send(versions::collect(&project, &folder, &stem));
                        wake(&ctx);
                    });
                    self.status = "Collecting the project and its files…".into();
                    self.collecting = Some(rx);
                    Ok(())
                }
                Action::Metronome(on) => {
                    self.settings.metronome = on;
                    Ok(())
                }
                Action::FollowClock(on) => {
                    self.settings.midi_clock = on;
                    self.status = if on { "Following MIDI clock: its tempo sets the project's, and its start and stop play and stop.".into() } else { "Stopped following MIDI clock.".into() };
                    Ok(())
                }
                // MIDI clock and transport: followed when Live > Follow MIDI clock is on, else ignored.
                Action::Control(live::Event::Tempo { bpm }) => {
                    if self.settings.midi_clock && (d.project["tempo"]["bpm"].as_f64().unwrap_or(120.0) - bpm).abs() >= 0.05 {
                        d.run_merged("tempo.set", &json!({ "bpm": bpm.clamp(20.0, 400.0) }), "midi clock").map(|_| ())
                    } else {
                        Ok(())
                    }
                }
                Action::Control(live::Event::Transport(t)) => {
                    if self.settings.midi_clock {
                        match t {
                            live::Transport::Start => {
                                d.set_playhead(s.play_range().0, false);
                                d.set_playing(true);
                            }
                            live::Transport::Continue => d.set_playing(true),
                            live::Transport::Stop => d.set_playing(false),
                        }
                    }
                    Ok(())
                }
                Action::Control(e) => {
                    let out = self.live.handle(&mut d, &e);
                    if let Some(m) = out.status {
                        self.status = m;
                    }
                    Ok(())
                }
                Action::Perform(x) => {
                    drop(d);
                    let tx = self.inputs.as_ref().map(|i| i.sender());
                    let ctx = self.ctx.clone();
                    self.perform.apply(x, tx, &ctx).map(|m| {
                        if !m.is_empty() {
                            self.status = m;
                        }
                    })
                }
                Action::Variations => {
                    drop(d);
                    self.variations = Some(variations::Variations::new(s, &self.ctl, &self.ctx));
                    Ok(())
                }
                Action::Nodes(on) => {
                    self.stage_nodes = on;
                    Ok(())
                }
                Action::Mixer(on) => {
                    self.timeline.mixer = on;
                    Ok(())
                }
                Action::Freeze(track) => {
                    drop(d);
                    self.freeze(&track, s)
                }
                Action::AskFlatten(track) => {
                    self.flatten_ask = Some(track);
                    Ok(())
                }
                Action::Flatten(track) => {
                    let name = s.comp["tracks"].as_array().and_then(|ts| ts.iter().find(|t| t["id"] == track.as_str())).and_then(|t| t["name"].as_str()).unwrap_or("").to_string();
                    d.run("track.flatten", &json!({ "track": track })).map(|clip| {
                        d.selected = clip.as_str().map(str::to_string);
                        self.status = format!("Flattened {name}: the rendered video is now its clip (Ctrl+Z brings the old clips back).");
                    })
                }
                Action::Loop(l) => {
                    let n = s.comp["frames"].as_f64().unwrap_or(1.0);
                    self.timeline.loop_range = l.map(|(a, b)| (a.min(n - 1.0), b.min(n)));
                    Ok(())
                }
                Action::Pick(p) => {
                    self.status = match &p {
                        Some(p) => format!("Click the monitor to pick {} for {} (Esc cancels).", if p.color { "a colour" } else { "a point" }, p.label),
                        None if self.pick.is_some() => "Picked.".into(),
                        None => self.status.clone(),
                    };
                    self.pick = p;
                    Ok(())
                }
                Action::InjectDrop(paths) => {
                    self.drop_next = paths;
                    wake(&self.ctx);
                    Ok(())
                }
                Action::Input(evs, mods, reply) => {
                    self.inject.push_back((evs, mods, reply));
                    wake(&self.ctx);
                    Ok(())
                }
                Action::OpenComp(id) => {
                    if d.playing() {
                        d.set_playing(false);
                    }
                    d.comp = id;
                    d.selected = None;
                    d.set_playhead(0.0, false);
                    drop(d);
                    self.timeline.loop_range = None;
                    self.timeline.also.clear();
                    self.shuttle.0 = 0.0;
                    let name = self.ctl.doc().comp()["name"].as_str().unwrap_or("").to_string();
                    self.status = format!("Editing {name}.");
                    Ok(())
                }
                Action::OpenNested(id) => {
                    self.comp_stack.push((d.comp().get("id").and_then(Value::as_str).unwrap_or("").to_string(), d.frame()));
                    drop(d);
                    self.apply(vec![Action::OpenComp(id)], s);
                    Ok(())
                }
                Action::CompBack => match self.comp_stack.pop() {
                    Some((comp, frame)) => {
                        drop(d);
                        self.apply(vec![Action::OpenComp(comp)], s);
                        self.ctl.doc().set_playhead(frame, false);
                        Ok(())
                    }
                    None => Ok(()),
                },
                Action::CodecMosh(clip, splice) => {
                    drop(d);
                    if self.moshing.iter().any(|j| j.clip == clip) {
                        Err("That clip is already moshing.".to_string())
                    } else {
                        codecmosh::Job::start(s, &clip, splice, &self.ctx).map(|j| {
                            self.status = format!("Codec moshing {}{}…", j.name, if splice { " into the next clip" } else { "" });
                            self.moshing.push(j);
                        })
                    }
                }
                Action::PlaceComp(id) => {
                    let ti = s.selected_track().and_then(|t| s.comp["tracks"].as_array()?.iter().position(|x| x["id"] == t["id"])).unwrap_or(0);
                    let track = s.comp["tracks"][ti]["id"].clone();
                    d.run("clip.add", &json!({ "track": track, "start": s.frame.round(), "sources": [{ "comp": id }] })).map(|k| {
                        d.selected = k.as_str().map(str::to_string);
                    })
                }
                Action::NewComp(from) => {
                    let made = match &from {
                        Some(c) => d.run("comp.duplicate", &json!({ "comp": c })),
                        None => d.run("comp.add", &json!({})),
                    };
                    drop(d);
                    made.map(|id| self.apply(vec![Action::OpenComp(id.as_str().unwrap_or("").to_string())], s))
                }
                Action::Still(out, long) => {
                    let project = project_of(&d.project);
                    let (comp, frame) = (d.comp().get("id").and_then(Value::as_str).unwrap_or("").to_string(), d.frame());
                    drop(d);
                    project.map(|project| {
                        let (tx, rx) = std::sync::mpsc::channel();
                        let (ctl, o, ctx) = (self.ctl.clone(), out.clone(), self.ctx.clone());
                        let long = long.clamp(16.0, control::MAX_EXPORT);
                        std::thread::spawn(move || {
                            let r = ctl.render(&project, &comp, frame, long).and_then(|img| engine::io::save_png(&o, &img).map(|_| (img.width, img.height)));
                            let _ = tx.send(r);
                            wake(&ctx);
                        });
                        self.status = format!("Rendering this frame at {long:.0} px…");
                        self.still = Some((out, rx));
                    })
                }
                Action::PickAt(u, v) => {
                    drop(d);
                    let mut more = vec![];
                    match &self.pick {
                        Some(p) => self.monitor.pick_at(p, u, v, &mut more),
                        None => self.status = "Nothing is waiting for a pick.".into(),
                    }
                    self.apply(more, s);
                    Ok(())
                }
                Action::Recover(take) => {
                    drop(d);
                    self.answer_recovery(take);
                    Ok(())
                }
                Action::Update(p, reply) => {
                    drop(d);
                    if p["check"] == true {
                        self.updates.check(true);
                    }
                    if p["download"] == true {
                        self.updates.download(false);
                    }
                    let r = if p["install"] == true { self.install_update().map(|_| Value::Null) } else { Ok(self.updates.json()) };
                    let _ = reply.send(r);
                    Ok(())
                }
                Action::DetectTempo => tempo::detect(s, &self.lib, &self.ctx).map(|d| {
                    self.detect = Some(d);
                    self.status = "Detecting the tempo…".into();
                }),
                Action::DetectTempoOf(media) => match s.media(&media) {
                    Some(m) => tempo::detect_media(m, 0.0, 0.0, &self.lib, &self.ctx).map(|d| {
                        self.detect = Some(d);
                        self.status = "Detecting the tempo and key…".into();
                    }),
                    None => Err("That media is gone.".into()),
                },
                Action::Status(m) => {
                    self.status = m;
                    Ok(())
                }
                Action::Resample(mode, clip) => {
                    drop(d);
                    self.resample_frame(s, mode, clip)
                }
                Action::ResampleRange(range, mode, clip) => {
                    drop(d);
                    self.resample_range(s, range, mode, clip)
                }
                Action::Consolidate(clip) => {
                    drop(d);
                    self.consolidate(s, clip)
                }
                Action::ResampleMode(m) => {
                    self.resample_mode = m;
                    Ok(())
                }
                Action::ToggleLink(id) => {
                    drop(d);
                    self.toggle_link(s, &id)
                }
                Action::ToggleTransition => {
                    drop(d);
                    self.toggle_transition(s)
                }
                Action::BinSelect(m) => {
                    self.bin_sel = m;
                    Ok(())
                }
                Action::BinEdit(e) => {
                    drop(d);
                    self.bin_edit(s, e)
                }
                Action::Split => {
                    drop(d);
                    self.split_at_playhead(s)
                }
                Action::Roll(fx, look) => {
                    drop(d);
                    let mut to = if fx { shuffle::roll_effects(s, &mut self.dice) } else { shuffle::capture(s) };
                    if look {
                        to.look = shuffle::roll_look(s, &mut self.dice).look;
                    }
                    let what = match (fx, look) {
                        (true, true) => "the effects and the look",
                        (true, false) => "the effects",
                        _ => "the look",
                    };
                    self.status = format!("Rolled {what} (Q: back to the last look; Ctrl+Z: undo).");
                    self.go_look(s, to, vec![]);
                    Ok(())
                }
                Action::AbSwap => {
                    drop(d);
                    match self.ab.take() {
                        Some(prev) => {
                            self.status = "Swapped to the other look (Q again: back).".into();
                            self.go_look(s, prev, vec![]);
                        }
                        None => self.status = "Nothing to swap to yet: roll a look (X, Shift+X) first.".into(),
                    }
                    Ok(())
                }
                Action::MorphMs(ms) => {
                    self.morph_ms = ms.clamp(0.0, 8000.0);
                    Ok(())
                }
                Action::TakePalette(mid) => {
                    drop(d);
                    self.take_palette(s, &mid)
                }
                Action::PresetLoad(clip, preset) => {
                    drop(d);
                    self.preset_load(s, &clip, preset)
                }
                Action::AddMosh => {
                    drop(d);
                    self.add_mosh(s)
                }
                Action::CloseGap => {
                    drop(d);
                    self.close_gap(s)
                }
                Action::RecordHits(on) => {
                    self.live.record = on;
                    self.status = if on { "Recording hits: play, and each live hit drops a marker.".into() } else { "Stopped recording hits.".into() };
                    Ok(())
                }
                Action::Focus(path) => {
                    drop(d);
                    self.ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                    self.ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                    if let Some(p) = path {
                        self.confirm_then(Pending::Open(Some(p)), s);
                    }
                    Ok(())
                }
                Action::Report(dir) => {
                    drop(d);
                    let ctx = self.ctx.clone();
                    self.report_bug(&ctx, dir, false).map(|_| ())
                }
                Action::Handles(h) => {
                    self.monitor.gizmo = h;
                    Ok(())
                }
                Action::Before(b) => {
                    self.monitor.before = b;
                    Ok(())
                }
                Action::Guides(g) => {
                    self.monitor.guides = if monitor::GUIDES.iter().any(|(k, _)| *k == g) { g } else { String::new() };
                    Ok(())
                }
                Action::MonitorOnly(on) => {
                    self.monitor_only = on.unwrap_or(!self.monitor_only);
                    self.status = if self.monitor_only { "The monitor alone: ` brings the rack, bin and timeline back.".into() } else { String::new() };
                    Ok(())
                }
                Action::CopyFrame => {
                    let project = project_of(&d.project);
                    let (comp, frame) = (d.comp().get("id").and_then(Value::as_str).unwrap_or("").to_string(), d.frame());
                    let long = d.comp().get("longSide").and_then(Value::as_f64).unwrap_or(1024.0).clamp(16.0, control::MAX_EXPORT);
                    drop(d);
                    project.map(|project| {
                        let (tx, rx) = std::sync::mpsc::channel();
                        let (ctl, ctx) = (self.ctl.clone(), self.ctx.clone());
                        std::thread::spawn(move || {
                            let r = ctl.render(&project, &comp, frame, long).and_then(|img| {
                                let (w, h) = (img.width, img.height);
                                let mut cb = arboard::Clipboard::new().map_err(|e| e.to_string())?;
                                cb.set_image(arboard::ImageData { width: w, height: h, bytes: img.data.into() }).map_err(|e| e.to_string())?;
                                Ok((w, h))
                            });
                            let _ = tx.send(r);
                            wake(&ctx);
                        });
                        self.status = "Copying this frame…".into();
                        self.copying = Some(rx);
                    })
                }
                Action::Relink(media, path) => {
                    drop(d);
                    let items = missing::missing(s);
                    match media {
                        Some(id) => match s.media(&id) {
                            Some(m) => missing::relink(&self.lib, m, &path).map(|a| self.apply(vec![a], s)),
                            None => Err("That media is gone.".into()),
                        },
                        None => {
                            let (acts, n) = missing::search(&self.lib, &items, &path);
                            self.apply(acts, s);
                            self.status = format!("Found {n} of {} missing file{}.", items.len(), if items.len() == 1 { "" } else { "s" });
                            Ok(())
                        }
                    }
                }
                Action::PasteImage => {
                    drop(d);
                    self.paste_image(s)
                }
                Action::Preview(p) => {
                    self.monitor.preview = p;
                    Ok(())
                }
                Action::DropItem(item, spot) => {
                    drop(d);
                    self.drop_item(s, item, spot)
                }
                Action::DropSource(item) => match s.selected_clip() {
                    Some((_, k)) => {
                        let key = format!("tosource:{}", s.rev);
                        let src = match &item {
                            drops::BinItem::Media(m) => json!({ "media": m }),
                            drops::BinItem::Comp(c) => json!({ "comp": c }),
                        };
                        let r = if k["kind"] == "media" { d.run_merged("clip.convert", &json!({ "clip": k["id"] }), &key).map(|_| ()) } else { Ok(()) };
                        let r = r.and_then(|_| d.run_merged("source.add", &json!({ "clip": k["id"], "source": src }), &key).map(|_| ()));
                        d.end_merge();
                        r
                    }
                    None => Err("Select a clip to add a source to.".into()),
                },
                Action::GroupTracks(tracks) => {
                    if tracks.is_empty() {
                        Err("Select tracks (Shift/Ctrl-click their headers) to group them.".into())
                    } else {
                        let n = tracks.len();
                        d.run("track.group", &json!({ "comp": s.comp["id"], "tracks": tracks })).map(|clip| {
                            d.selected = clip.as_str().map(str::to_string);
                            self.status = format!("Grouped {n} track{}: effects on the group run on top of them; right-click it to open or ungroup.", if n == 1 { "" } else { "s" });
                        })
                    }
                }
            };
            if let Err(e) = r {
                self.status = e;
            }
        }
    }

    /// Freeze (as the Electron app's freezeTrack): a frozen, matching track thaws; otherwise the track's clips
    /// render alone over their span to ProRes 4444 in the export queue, and `poll_freezes` swaps the video in. A
    /// stale freeze renders the clips again, not the old video.
    fn freeze(&mut self, track: &str, s: &Snap) -> Result<(), String> {
        let t = s.comp["tracks"].as_array().and_then(|ts| ts.iter().find(|t| t["id"] == track)).ok_or("That track is gone.")?.clone();
        let name = t["name"].as_str().unwrap_or("track").to_string();
        let frozen = t.get("frozen").is_some_and(|f| !f.is_null());
        let stale = frozen && commands::freeze::freeze_stale(&s.project, track).unwrap_or(true);
        if frozen && !stale {
            self.ctl.doc().run("track.freeze", &json!({ "track": track }))?;
            self.status = format!("Unfroze {name}: its clips play again.");
            return Ok(());
        }
        if self.freezing.iter().any(|f| f.track == track) {
            return Err(format!("{name} is already freezing."));
        }
        let clips: Vec<&Value> = t["clips"].as_array().into_iter().flatten().filter(|k| k["disabled"] != true).collect();
        if clips.is_empty() {
            return Err(format!("{name} has no clips to freeze."));
        }
        let frames = s.comp["frames"].as_f64().unwrap_or(1.0);
        let from = clips.iter().map(|k| k["start"].as_f64().unwrap_or(0.0)).fold(f64::MAX, f64::min).max(0.0);
        let to = clips.iter().map(|k| k["start"].as_f64().unwrap_or(0.0) + k["length"].as_f64().unwrap_or(0.0)).fold(0.0, f64::max).min(frames);
        if to <= from {
            return Err(format!("{name} has nothing inside the comp to freeze."));
        }
        let dir = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir).join("moshpit-native").join("resamples");
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let safe: String = name.chars().map(|c| if c.is_alphanumeric() || c == '-' || c == '.' { c } else { '_' }).collect();
        let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis());
        let out = dir.join(format!("freeze-{safe}-{from}-{to}-{stamp:x}.mov")).to_string_lossy().into_owned();
        // A refreeze renders the clips: the job sees the track thawed.
        let mut project = s.project.clone();
        for c in project["comps"].as_array_mut().into_iter().flatten().filter(|c| c["id"] == s.comp["id"]) {
            for tr in c["tracks"].as_array_mut().into_iter().flatten().filter(|tr| tr["id"] == track) {
                if let Some(o) = tr.as_object_mut() {
                    o.remove("frozen");
                }
            }
        }
        let comp = s.comp["id"].as_str().unwrap_or("").to_string();
        let job = session::export::Job {
            out: out.clone(),
            format: media::export::Format::ProRes4444,
            comp: comp.clone(),
            from,
            to,
            size: s.comp["longSide"].as_f64(),
            audio: session::export::Soundtrack::None,
            encoder: media::export::Encoder::Auto,
            effort: media::export::Effort::Fast,
            only_track: Some(track.to_string()),
            gpu: true,
            fps: None,
        };
        self.exports.add(job, project_of(&project)?, self.lib.clone(), &self.ctx);
        self.status = format!("{} {name}: {} frames…", if stale { "Refreezing" } else { "Freezing" }, to - from);
        self.freezing.push(Freezing { comp, track: track.to_string(), name, out, from, to, again: stale });
        Ok(())
    }

    /// Freezes whose render finished: the video goes in the bin and the track plays it (one undo step).
    fn poll_freezes(&mut self) {
        let mut i = 0;
        while i < self.freezing.len() {
            let Some(r) = self.exports.outcome(&self.freezing[i].out) else {
                i += 1;
                continue;
            };
            let f = self.freezing.remove(i);
            let done = r.and_then(|_| {
                let mut item = session::files::probe(&self.lib, &f.out)?;
                item["name"] = json!(format!("{} (frozen)", f.name));
                item["origin"] = json!("freeze");
                let key = format!("freeze:{}", f.out);
                let mut d = self.ctl.doc();
                if d.comp()["id"] != f.comp.as_str() {
                    return Err(format!("{} froze in another comp: open it to see it.", f.name));
                }
                let media = d.run_merged("media.add", &json!({ "item": item }), &key)?;
                let r = d.run_merged("track.freeze", &json!({ "track": f.track, "media": media, "from": f.from, "to": f.to }), &key);
                d.end_merge();
                r.map(|_| ())
            });
            self.status = match done {
                Ok(()) => format!("{} {}: its video plays instead of its clips (F on the header thaws it; right-click flattens).", if f.again { "Refroze" } else { "Froze" }, f.name),
                Err(e) => format!("Freezing {} failed: {e}", f.name),
            };
        }
    }

    /// Codec moshes whose render finished: the video goes in the bin and into the clip (a splice covers the
    /// next clip too), one undo step.
    fn poll_moshes(&mut self) {
        let mut i = 0;
        while i < self.moshing.len() {
            let Some(r) = self.moshing[i].poll() else {
                self.status = format!("Codec moshing {}: {:.0}%", self.moshing[i].name, self.moshing[i].progress() * 100.0);
                i += 1;
                continue;
            };
            let j = self.moshing.remove(i);
            let done = r.and_then(|_| {
                let mut item = session::files::probe(&self.lib, &j.out)?;
                item["name"] = json!(format!("{} (mosh)", j.name));
                item["origin"] = json!("mosh");
                item["codecMosh"] = json!({ "pieces": j.pieces });
                let key = format!("mosh:{}", j.out);
                let mut d = self.ctl.doc();
                if d.comp()["id"] != j.comp.as_str() {
                    return Err(format!("{} moshed in another comp: open it to see it.", j.name));
                }
                let media = d.run_merged("media.add", &json!({ "item": item }), &key)?;
                let r = (|| {
                    if let Some(n) = &j.next {
                        d.run_merged("clip.remove", &json!({ "clip": n }), &key)?;
                    }
                    d.run_merged("clip.replace", &json!({ "clip": j.clip, "source": { "media": media, "in": 0 } }), &key)?;
                    if j.next.is_some() {
                        d.run_merged("clip.trim", &json!({ "clip": j.clip, "edge": "end", "frame": j.end }), &key)?;
                    }
                    Ok::<(), String>(())
                })();
                d.end_merge();
                r
            });
            self.status = match done {
                Ok(()) => format!("Codec moshed {}: the moshed video is in the clip and the bin (undo puts the clip back).", j.name),
                Err(e) => format!("Codec mosh of {} failed: {e}", j.name),
            };
        }
    }

    /// Probe files into the bin.
    fn import(&mut self, paths: Vec<PathBuf>, _s: &Snap) {
        let (mut ok, mut bad) = (0, vec![]);
        for p in paths {
            match session::files::probe(&self.lib, &p.to_string_lossy()) {
                Ok(item) => match self.ctl.doc().run("media.add", &json!({ "item": item })) {
                    Ok(_) => ok += 1,
                    Err(e) => bad.push(e),
                },
                Err(e) => bad.push(e),
            }
        }
        self.status = if bad.is_empty() { format!("Imported {ok} file{}.", if ok == 1 { "" } else { "s" }) } else { bad.join(" · ") };
    }

    /// A new generator (controller.ts addGenerator): into the bin at the comp's size, then onto the timeline at the
    /// playhead, one undo step.
    /// app.motion: `{new: true}` makes a motion comp (as + Motion); `{edit: op, media?}` applies one of the rack's
    /// operations (`motion::edit::Op`) to a motion comp (the selected clip's when no media is given), one undo step.
    /// Answers the motion comp's media id, what the edit made (a new layer's id) and its layers.
    #[cfg(feature = "motion")]
    fn motion_api(&mut self, p: &Value, s: &Snap) -> Result<Value, String> {
        if p["new"] == true {
            self.new_motion(s)?;
        }
        let s = self.snap();
        let media = match p["media"].as_str() {
            Some(m) => m.to_string(),
            None => s.selected_clip().and_then(|(_, k)| motion_rack::media_of(&s, k)).and_then(|m| m["id"].as_str()).map(str::to_string).ok_or("Select a clip of a motion comp (or pass media).")?,
        };
        let mut made = Value::Null;
        if let Some(e) = p.get("edit").filter(|e| e.is_object()) {
            let op: motion::edit::Op = serde_json::from_value(e.clone()).map_err(|e| format!("app.motion edit: {e}"))?;
            let m = s.project["media"].as_array().into_iter().flatten().find(|m| m["id"] == media.as_str()).ok_or("No such motion comp.")?;
            let mut project = motion::project_of(&m["motion"])?;
            made = json!(motion::edit::apply(&mut project, &op)?);
            let doc = motion::doc_of(&project, m["motion"]["dir"].as_str());
            self.ctl.doc().run("media.motion", &session::files::motion_update(&media, &doc)?)?;
        }
        let s = self.snap();
        let m = s.project["media"].as_array().into_iter().flatten().find(|m| m["id"] == media.as_str()).cloned().unwrap_or_default();
        Ok(json!({ "media": media, "made": made, "layers": motion_rack::layers_json(&m) }))
    }

    /// A new motion comp: one empty composition at the comp's size, rate and length, on the timeline at the playhead
    /// (one undo step), its clip selected so the rack shows its layers.
    #[cfg(feature = "motion")]
    fn new_motion(&mut self, s: &Snap) -> Result<(), String> {
        let (w, h) = commands::doc::comp_size(&s.project, &s.comp, s.comp["longSide"].as_f64().unwrap_or(1024.0), 0);
        let fps = s.comp["fps"].as_f64().unwrap_or(30.0);
        let seconds = (s.comp["frames"].as_f64().unwrap_or(1.0) / fps).max(5.0);
        let n = s.project["media"].as_array().into_iter().flatten().filter(|m| m["origin"] == "motion").count();
        let name = if n > 0 { format!("Motion {}", n + 1) } else { "Motion".to_string() };
        let doc = motion::doc_of(&motion::new_project(&name, w as u32, h as u32, fps, seconds), None);
        let mut item = session::files::motion_item(&name, &doc)?;
        item["name"] = json!(name);
        let key = format!("motion:{}", item["id"].as_str().unwrap_or(""));
        let media = self.ctl.doc().run_merged("media.add", &json!({ "item": item }), &key)?;
        let placed = self.place_as(media.as_str().unwrap_or(""), &self.snap(), Some(&key));
        self.ctl.doc().end_merge();
        placed?;
        let snap = self.snap();
        let clip = snap.project["comps"].as_array().into_iter().flatten().flat_map(|c| c["tracks"].as_array().into_iter().flatten()).flat_map(|t| t["clips"].as_array().into_iter().flatten()).find(|k| k["sources"][0]["media"] == media).and_then(|k| k["id"].as_str()).map(str::to_string);
        self.ctl.doc().selected = clip;
        self.status = format!("Added {name}: add text and shapes to it on the rack.");
        Ok(())
    }

    fn generator(&mut self, kind: &str, s: &Snap) -> Result<(), String> {
        let def = engine::generators::generator(kind).ok_or("No such generator.")?;
        let (w, h) = commands::doc::comp_size(&s.project, &s.comp, s.comp["longSide"].as_f64().unwrap_or(1024.0), 0);
        let params = engine::params::defaults(&def.params);
        let obj = params.clone();
        let n = s.project["media"].as_array().into_iter().flatten().filter(|m| m["generator"]["type"] == kind).count();
        let item = json!({
            "id": model::ids::uid("media"),
            "name": if n > 0 { format!("{} {}", def.label, n + 1) } else { def.label.to_string() },
            "hash": engine::generators::generator_hash(kind, &obj, w as f64, h as f64),
            "width": w, "height": h, "origin": "generator",
            "generator": { "type": kind, "params": params },
        });
        let key = format!("gen:{}", item["id"].as_str().unwrap_or(""));
        let media = self.ctl.doc().run_merged("media.add", &json!({ "item": item }), &key)?;
        let placed = self.place_as(media.as_str().unwrap_or(""), &self.snap(), Some(&key));
        self.ctl.doc().end_merge();
        placed?;
        self.status = format!("Added {}: its settings are on the clip's rack.", def.label.to_lowercase());
        Ok(())
    }

    /// Put media on the timeline at the playhead: pictures on the selected (or top) track, sound on an audio
    /// track; a video's sound goes with it, linked.
    fn place(&mut self, media: &str, s: &Snap) -> Result<(), String> {
        self.place_as(media, s, None)
    }

    /// `place`, merged into the undo step `key` when given.
    fn place_as(&mut self, media: &str, s: &Snap, key: Option<&str>) -> Result<(), String> {
        self.place_at(media, s, key, None, s.frame.round(), false)
    }

    /// The comp grows to fit its clips: an edit that put a clip (picture, sound or automation) past the comp's end
    /// lengthens the comp in the same undo step, so the timeline is open-ended as in an editor. Only after edits:
    /// a project opened as it is stays as it is.
    fn grow_comp(&mut self) {
        let mut d = self.ctl.doc();
        if d.rev == self.grown_rev {
            return;
        }
        self.grown_rev = d.rev;
        if d.history.undo.is_empty() {
            return;
        }
        let comp = d.comp().clone();
        let frames = comp["frames"].as_f64().unwrap_or(1.0);
        let end = ["tracks", "audio", "automation"]
            .iter()
            .flat_map(|l| comp[*l].as_array().into_iter().flatten())
            .flat_map(|t| t["clips"].as_array().into_iter().flatten())
            .map(|k| k["start"].as_f64().unwrap_or(0.0) + k["length"].as_f64().unwrap_or(0.0))
            .fold(0.0, f64::max)
            .ceil();
        if end > frames && d.amend("comp.set", &json!({ "comp": comp["id"], "frames": end })).is_ok() {
            self.grown_rev = d.rev;
            drop(d);
            let grew = format!("The comp grew to {end} frames to fit the clips.");
            self.status = if self.status.is_empty() { grew } else { format!("{} {grew}", self.status.trim_end()) };
        }
    }

    /// Put media on a picture track (default: the selected, else the top one) at a frame, overwriting or (insert)
    /// pushing later clips right; sound goes on the first audio track, linked to a video's picture.
    pub(crate) fn place_at(&mut self, media: &str, s: &Snap, key: Option<&str>, track: Option<Value>, at: f64, insert: bool) -> Result<(), String> {
        let m = s.media(media).ok_or("That media is gone.")?.clone();
        let comp = s.comp["id"].clone();
        let mut d = self.ctl.doc();
        let run = |d: &mut Doc, name: &str, a: &Value| match key {
            Some(k) => d.run_merged(name, a, k),
            None => d.run(name, a),
        };
        let audio_track = |d: &mut Doc| -> Result<Value, String> {
            match d.comp()["audio"].as_array().and_then(|a| a.first()).map(|t| t["id"].clone()) {
                Some(t) => Ok(t),
                None => run(d, "audio.addTrack", &json!({ "comp": comp })),
            }
        };
        if m.get("audio").is_some_and(|a| !a.is_null()) && m.get("video").is_none_or(|v| v.is_null()) {
            let t = audio_track(&mut d)?;
            run(&mut d, "audio.addClip", &json!({ "track": t, "start": at, "media": media }))?;
            return Ok(());
        }
        // The track asked for, else the selected track (or the selected clip's), else the top one.
        let tid = match track {
            Some(t) => t,
            None => {
                let i = s.selected_track().and_then(|t| s.comp["tracks"].as_array()?.iter().position(|x| x["id"] == t["id"])).unwrap_or(0);
                s.comp["tracks"][i]["id"].clone()
            }
        };
        // A still in a one-frame comp gets four seconds (as Play gives a still comp), and the comp grows to fit;
        // otherwise a still runs to the comp's end, as the Electron app places one.
        let still = m.get("video").is_none_or(Value::is_null) && m.get("audio").is_none_or(Value::is_null);
        let comp_frames = s.comp["frames"].as_f64().unwrap_or(1.0);
        let mut args = json!({ "track": tid, "start": at, "source": { "media": media }, "insert": insert });
        if still && (comp_frames <= 1.0 || at >= comp_frames - 1.0) {
            args["length"] = json!((4.0 * s.comp["fps"].as_f64().unwrap_or(30.0)).round());
        }
        let clip = run(&mut d, "clip.addMedia", &args)?;
        if m["video"]["hasAudio"] == true {
            let t = audio_track(&mut d)?;
            if let Ok(a) = run(&mut d, "audio.addClip", &json!({ "track": t, "start": at, "media": media })) {
                let _ = run(&mut d, "clip.link", &json!({ "clip": clip, "audio": a }));
            }
        }
        d.selected = clip.as_str().map(str::to_string);
        Ok(())
    }

    /// Automate a setting: a new lane (named for it) with a clip over the setting's clip, else the whole comp.
    fn automate(&mut self, target: Value, kind: &str, s: &Snap) -> Result<(), String> {
        let comp = &s.comp;
        if kind == "audio" && !comp["audio"].as_array().into_iter().flatten().any(|t| t["clips"].as_array().is_some_and(|c| !c.is_empty())) {
            return Err("Audio automation follows an audio track: put a song on the timeline first.".into());
        }
        // The picture clip the setting lives in (its base mix, or an effect in its chain or graph).
        let host = comp["tracks"].as_array().into_iter().flatten().flat_map(|t| t["clips"].as_array().into_iter().flatten()).find(|k| {
            k["id"] == target["base"]
                || commands::doc::clip_chains(k).into_iter().flatten().any(|f| target.get("effect").is_some() && f["id"] == target["effect"])
                // A motion comp's property: the clip that plays it.
                || (target.get("media").is_some() && k["sources"][0]["media"] == target["media"])
        });
        let (start, length) = match host {
            Some(k) => (k["start"].as_f64().unwrap_or(0.0), k["length"].as_f64().unwrap_or(1.0)),
            None => (0.0, comp["frames"].as_f64().unwrap_or(1.0)),
        };
        let name = rack::target_label(s, &target);
        let key = format!("automate:{}", s.rev);
        let mut d = self.ctl.doc();
        let track = d.run_merged("auto.addTrack", &json!({ "comp": comp["id"], "name": name }), &key)?;
        let mut args = json!({ "track": track, "start": start, "length": length.max(1.0), "target": target, "kind": kind });
        if kind == "curve" {
            args["preset"] = json!("flat");
        }
        let clip = d.run_merged("auto.addClip", &args, &key)?;
        d.end_merge();
        d.selected = clip.as_str().map(str::to_string);
        Ok(())
    }

    fn open(&mut self, path: Option<PathBuf>) {
        let path = path.or_else(|| rfd::FileDialog::new().add_filter("Moshpit project", &["mosh"]).pick_file());
        let Some(path) = path else { return };
        self.stop_playing();
        match control::open_project(&path) {
            Ok(p) => {
                perform::relink(&p);
                *self.ctl.doc() = Doc::new(p, Some(path.clone()));
                self.status = format!("Opened {}.", path.display());
            }
            Err(e) => self.status = e,
        }
    }

    /// Recover the newest snapshot left behind (then drop the rest), or drop it and offer the next.
    fn answer_recovery(&mut self, take: bool) {
        if self.recover.is_empty() {
            return;
        }
        let s = self.recover.remove(0);
        if take {
            self.stop_playing();
            perform::relink(&s.project);
            *self.ctl.doc() = Doc::recovered(s.project.clone(), s.path.clone(), &s.comp, s.frame);
            self.status = format!("Recovered unsaved work on {} from {}: save it to keep it.", s.name(), s.when());
            let rest: Vec<PathBuf> = self.recover.drain(..).map(|x| x.file).collect();
            autosave::remove(&rest);
        }
        autosave::remove(&[s.file]);
    }

    fn save(&mut self, save_as: bool) -> bool {
        let was = self.ctl.doc().path.clone();
        let mut path = was.clone();
        if path.is_none() || save_as {
            path = rfd::FileDialog::new().add_filter("Moshpit project", &["mosh"]).set_file_name("Untitled.mosh").save_file();
            if path.is_none() {
                return false;
            }
        }
        match self.ctl.doc().save(path) {
            Ok(p) => {
                self.autosave.saved(Some(&p), was.as_deref());
                self.status = format!("Saved {}.", p.display());
                true
            }
            Err(e) => {
                self.status = e;
                false
            }
        }
    }

    fn stop_playing(&mut self) {
        if let Some(p) = self.playing.take() {
            p.player.stop();
        }
    }

    /// Keep the player in step with the document: start, restart after an edit, stop.
    /// J/K/L (player.ts shuttle): J plays backwards (again: faster, to 8×), L forwards (from playing: 2×, 4×, 8×), K
    /// stops. Shuttling moves the playhead and the monitor renders what it can (no sound); 1× forwards is plain play.
    fn shuttle_key(&mut self, dir: i32, s: &Snap, actions: &mut Vec<Action>) {
        let rate = self.shuttle.0;
        let next = match dir {
            0 => 0.0,
            1 if rate > 0.0 => (rate * 2.0).min(8.0),
            1 if s.playing => 2.0,
            1 => 1.0,
            _ if rate < 0.0 => (rate * 2.0).max(-8.0),
            _ => -1.0,
        };
        if s.playing && next != 1.0 {
            actions.push(Action::TogglePlay);
        }
        if next == 1.0 && !s.playing {
            actions.push(Action::TogglePlay);
            self.shuttle.0 = 0.0;
            return;
        }
        self.shuttle = (next, s.frame, std::time::Instant::now());
        wake(&self.ctx);
        self.status = if next == 0.0 { "Stopped.".into() } else { format!("Shuttle {}{}×", if next < 0.0 { "back " } else { "" }, next.abs()) };
    }

    /// Change the look (the comp's knobs and the target chain's settings) to `to`, gliding over the morph time
    /// (one undo step), with `after` run at the end; the look it leaves is what Q swaps back to.
    fn go_look(&mut self, s: &Snap, to: shuffle::State, after: Vec<(String, Value)>) {
        let from = shuffle::capture(s);
        if from == to && after.is_empty() {
            return;
        }
        self.ab = Some(from.clone());
        self.ctl.doc().end_merge();
        self.morph = Some((shuffle::Morph { from, to, start: std::time::Instant::now(), ms: self.morph_ms }, after));
        self.tick_morph(&self.ctx.clone());
    }

    /// The next step of a glide under way (merged into one undo step).
    fn tick_morph(&mut self, ctx: &egui::Context) {
        let Some((m, _)) = &self.morph else { return };
        let t = m.t();
        let target = if t >= 1.0 { m.to.clone() } else { shuffle::mix(&m.from, &m.to, t) };
        let now = shuffle::capture(&self.snap());
        let mut cmds = shuffle::commands(&now, &target);
        if t >= 1.0 {
            cmds.extend(self.morph.take().map(|(_, a)| a).unwrap_or_default());
        }
        let mut d = self.ctl.doc();
        for (name, args) in cmds {
            if let Err(e) = d.run_merged(&name, &args, "look-morph") {
                self.status = e;
            }
        }
        if t >= 1.0 {
            d.end_merge();
        } else {
            ctx.request_repaint();
        }
    }

    /// Load a preset into a clip: when its chain has the clip's effects in the same order and a morph time is
    /// set, the settings glide there (then the base mix and comp settings land); otherwise it loads at once.
    fn preset_load(&mut self, s: &Snap, clip: &str, preset: Value) -> Result<(), String> {
        let st = engine::still::import_preset_v1(&preset)?;
        let k = s.comp["tracks"].as_array().into_iter().flatten().flat_map(|t| t["clips"].as_array().into_iter().flatten()).find(|k| k["id"] == clip).cloned();
        let chain = k.as_ref().and_then(|k| k["chain"].as_array().cloned()).unwrap_or_default();
        let same = self.morph_ms > 0.0 && k.as_ref().is_some_and(|k| k["graph"].is_null()) && chain.len() == st.clip.chain.len() && chain.iter().zip(&st.clip.chain).all(|(a, b)| a["type"] == b.kind.as_str());
        if !same {
            self.ctl.doc().run("preset.import", &json!({ "clip": clip, "preset": preset }))?;
            return Ok(());
        }
        let mut sel = s.clone();
        sel.selected = Some(clip.to_string());
        let mut to = shuffle::capture(&sel);
        for (fx, new) in chain.iter().zip(&st.clip.chain) {
            let id = fx["id"].as_str().unwrap_or("");
            let Some(def) = engine::effects::effect(&new.kind) else { continue };
            let resolved = engine::params::resolve(&def.params, &new.params);
            for p in to.params.iter_mut().filter(|p| p.0 == id) {
                if let Some(v) = resolved.get(&p.1) {
                    p.2 = v.clone();
                }
            }
        }
        let mut after: Vec<(String, Value)> = st.clip.base.iter().map(|(key, v)| ("base.set".to_string(), json!({ "clip": clip, "key": key, "value": v }))).collect();
        after.push(("comp.set".into(), json!({ "comp": s.comp["id"], "seed": st.seed, "longSide": st.long_side, "aspect": st.aspect, "background": st.background })));
        self.ctl.doc().selected = Some(clip.to_string());
        self.go_look(&sel, to, after);
        Ok(())
    }

    /// Five colours from a bin item onto the target chain's colour settings (one undo step).
    fn take_palette(&mut self, s: &Snap, mid: &str) -> Result<(), String> {
        let m = s.media(mid).cloned().ok_or("That item is gone.")?;
        let img = thumbs::picture(&self.lib, &m, 0.0)?;
        let pal = palette::extract(&img);
        let names: Vec<String> = pal.iter().map(|c| palette::hex(*c)).collect();
        let cmds = palette::commands(s, &pal);
        if cmds.is_empty() {
            self.status = format!("Colours of {}: {}. Nothing here takes colours: add Duotone or Glow to the clip, then take them again.", m["name"].as_str().unwrap_or("it"), names.join(" "));
            return Ok(());
        }
        let n = cmds.len();
        let mut d = self.ctl.doc();
        for (i, (name, args)) in cmds.into_iter().enumerate() {
            if i == 0 { d.run(&name, &args)?; } else { d.amend(&name, &args)?; }
        }
        self.status = format!("Took the colours of {} ({}) onto {n} colour setting{}.", m["name"].as_str().unwrap_or("it"), names.join(" "), if n == 1 { "" } else { "s" });
        Ok(())
    }

    fn drive_shuttle(&mut self, ctx: &egui::Context, s: &Snap) {
        let (rate, at, since) = self.shuttle;
        if rate == 0.0 {
            return;
        }
        if s.playing {
            self.shuttle.0 = 0.0;
            return;
        }
        let now = std::time::Instant::now();
        let fps = s.comp["fps"].as_f64().unwrap_or(30.0);
        let last = (s.comp["frames"].as_f64().unwrap_or(1.0) - 1.0).max(0.0);
        let pos = (at + rate * fps * now.duration_since(since).as_secs_f64()).clamp(0.0, last);
        self.ctl.doc().set_playhead(pos.round(), false);
        self.shuttle = if pos <= 0.0 || pos >= last { (0.0, pos, now) } else { (rate, pos, now) };
        ctx.request_repaint();
        wake(ctx);
    }

    fn drive_player(&mut self, s: &Snap) {
        let want = s.playing;
        let range = s.play_range();
        let stale = self.playing.as_ref().is_some_and(|p| p.rev != s.rev || p.comp != s.comp["id"] || p.range != range || p.click != s.metronome);
        if !want || stale {
            if let Some(p) = self.playing.take() {
                p.player.stop();
            }
        }
        if !want || self.playing.is_some() {
            return;
        }
        let start = || -> Result<Playing, String> {
            let project = project_of(&s.project)?;
            let tl = Arc::new(Timeline::of(&project)?.mask_views());
            let cid = s.comp["id"].as_str().unwrap_or("").to_string();
            let comp = tl.comp(&cid).ok_or("No comp.")?;
            let mut sound = comp.audio.iter().any(|t| !t.clips.is_empty()).then(|| media::mix::mixdown(&self.lib, &tl, comp, 0.0, comp.frames));
            // The metronome: a click on each beat of the project's tempo, over the sound (or over silence).
            if s.metronome {
                let t = &s.project["tempo"];
                let pcm = sound.get_or_insert_with(|| {
                    let n = (comp.frames / comp.fps.max(1.0) * 48000.0).round().max(0.0) as usize;
                    [vec![0f32; n], vec![0f32; n]]
                });
                audio::click::mix(pcm, t["bpm"].as_f64().unwrap_or(120.0), t["offset"].as_f64().unwrap_or(0.0), t["beatsPerBar"].as_f64().unwrap_or(4.0), 0.5);
            }
            let sound = sound.map(Arc::new);
            let mut notes = vec![];
            let sampler: Option<Arc<dyn modulate::FeatureSampler + Send + Sync>> = match audio::input::with_live(audio::cache::sampler(&self.lib, &tl, &mut notes)) {
                Ok(l) => Some(Arc::new(l)),
                Err(s) => s.map(|x| Arc::new(x) as Arc<dyn modulate::FeatureSampler + Send + Sync>),
            };
            let lib = self.lib.clone();
            let make: MakeProvider = Arc::new(move || Box::new(Files::new(lib.clone()).with_gpu(session::files::shared_gpu())));
            let threads = std::thread::available_parallelism().map_or(4, |n| n.get()).min(12);
            // Inside the loop region from the playhead, else from its start; it loops between its ends.
            let from = if s.frame >= range.0 && s.frame < range.1 { s.frame } else { range.0 };
            let opts = Options { comp: cid.clone(), from: from as usize, long_side: Some(self.monitor.preview_size()), threads, looping: !self.no_loop, muted: false, to: Some(range.1 as usize), loop_from: Some(range.0 as usize), cache_bytes: 2 << 30 };
            let player = Player::start(tl, opts, make, sampler, sound)?;
            Ok(Playing { player, rev: s.rev, comp: cid, range, click: s.metronome })
        };
        match start() {
            Ok(p) => self.playing = Some(p),
            Err(e) => {
                self.status = e;
                self.ctl.doc().set_playing(false);
            }
        }
    }

    fn shortcuts(&mut self, ctx: &egui::Context, s: &Snap, actions: &mut Vec<Action>) {
        let typing = ctx.egui_wants_keyboard_input();
        let cmd = |k| KeyboardShortcut::new(Modifiers::COMMAND, k);
        let cmd_shift = |k| KeyboardShortcut::new(Modifiers::COMMAND | Modifiers::SHIFT, k);
        if ctx.input_mut(|i| i.consume_shortcut(&cmd_shift(Key::Z)) || i.consume_shortcut(&cmd(Key::Y))) {
            actions.push(Action::Redo);
        } else if ctx.input_mut(|i| i.consume_shortcut(&cmd(Key::Z))) {
            actions.push(Action::Undo);
        }
        if ctx.input_mut(|i| i.consume_shortcut(&KeyboardShortcut::new(Modifiers::COMMAND | Modifiers::ALT, Key::S))) {
            actions.push(Action::SaveVersion);
        } else if ctx.input_mut(|i| i.consume_shortcut(&cmd_shift(Key::S))) {
            self.save(true);
        } else if ctx.input_mut(|i| i.consume_shortcut(&cmd(Key::S))) {
            self.save(false);
        }
        if ctx.input_mut(|i| i.consume_shortcut(&cmd(Key::N))) {
            self.confirm_then(Pending::New, s);
        }
        if ctx.input_mut(|i| i.consume_shortcut(&cmd(Key::O))) {
            self.confirm_then(Pending::Open(None), s);
        }
        if ctx.input_mut(|i| i.consume_shortcut(&cmd(Key::E))) {
            self.export_dialog = Some(exports::Dialog::new(s, &self.settings));
        }
        if typing {
            return;
        }
        let last = (s.comp["frames"].as_f64().unwrap_or(1.0) - 1.0).max(0.0);
        let mut shuttle = None;
        ctx.input(|i| {
            if i.key_pressed(Key::Space) {
                actions.push(Action::TogglePlay);
            }
            // Before / after on the monitor, and the monitor alone.
            if i.key_pressed(Key::Backslash) && !i.modifiers.command {
                self.monitor.before = !self.monitor.before;
            }
            if i.key_pressed(Key::Backtick) && !i.modifiers.command {
                actions.push(Action::MonitorOnly(None));
            }
            let step = if i.modifiers.shift { 10.0 } else { 1.0 };
            if i.key_pressed(Key::ArrowLeft) {
                actions.push(Action::Seek((s.frame - step).max(0.0)));
            }
            if i.key_pressed(Key::ArrowRight) {
                actions.push(Action::Seek((s.frame + step).min(last)));
            }
            if i.key_pressed(Key::V) && i.modifiers.is_none() {
                actions.push(Action::Variations);
            }
            if i.key_pressed(Key::S) && i.modifiers.is_none() {
                actions.push(Action::Resample(None, None));
            }
            if i.key_pressed(Key::J) && i.modifiers.command && !i.modifiers.shift {
                actions.push(Action::Consolidate(None));
            }
            if i.key_pressed(Key::L) && i.modifiers.command && !i.modifiers.alt {
                match s.selected.clone() {
                    Some(id) => actions.push(Action::ToggleLink(id)),
                    None => actions.push(Action::Status("Select a clip first.".into())),
                }
            }
            if i.key_pressed(Key::T) && i.modifiers.command {
                actions.push(Action::ToggleTransition);
            }
            edits::keys(i, actions);
            if i.key_pressed(Key::R) && !i.modifiers.command {
                if i.modifiers.shift {
                    match variations::target_clip(s) {
                        Some(k) => actions.push(Action::Run("clip.take".into(), json!({ "clip": k, "step": 1 }))),
                        None => actions.push(Action::Run("comp.set".into(), json!({ "comp": s.comp["id"], "seed": rack::random_seed() }))),
                    }
                } else {
                    actions.push(Action::Run("comp.set".into(), json!({ "comp": s.comp["id"], "seed": rack::random_seed() })));
                }
            }
            if i.key_pressed(Key::N) && i.modifiers.is_none() && !(self.stage_nodes && self.nodes.hovered) {
                self.timeline.snap = self.timeline.snap.next();
                actions.push(Action::Status(format!("Snap: {}", self.timeline.snap.name())));
            }
            if i.key_pressed(Key::I) && i.modifiers.is_none() {
                self.timeline.set_loop(s, "in");
            }
            if i.key_pressed(Key::O) && i.modifiers.is_none() {
                self.timeline.set_loop(s, "out");
            }
            if i.key_pressed(Key::X) && !i.modifiers.command && !i.modifiers.alt && !(self.stage_nodes && self.nodes.hovered) {
                actions.push(if i.modifiers.shift { Action::Roll(false, true) } else { Action::Roll(true, false) });
            }
            if i.key_pressed(Key::Q) && i.modifiers.is_none() {
                actions.push(Action::AbSwap);
            }
            if i.key_pressed(Key::M) && i.modifiers.is_none() {
                actions.push(Action::Run("marker.add".into(), json!({ "frame": s.frame.round() })));
            }
            for (k, dir) in [(Key::J, -1), (Key::K, 0), (Key::L, 1)] {
                if i.key_pressed(k) && i.modifiers.is_none() {
                    shuttle = Some(dir);
                }
            }
            if i.key_pressed(Key::Home) {
                actions.push(Action::Seek(0.0));
            }
            if i.key_pressed(Key::End) {
                actions.push(Action::Seek(last));
            }
        });
        if let Some(dir) = shuttle {
            self.shuttle_key(dir, s, actions);
        }
        // Performing: keys 1–6 load a recipe onto the selected clip (or the first one).
        if self.perform.output {
            let recipes = engine::still::recipes();
            for (i, k) in [Key::Num1, Key::Num2, Key::Num3, Key::Num4, Key::Num5, Key::Num6].into_iter().enumerate() {
                if ctx.input(|inp| inp.key_pressed(k)) {
                    let clip = s.selected_clip().map(|(_, c)| c["id"].clone()).or_else(|| s.comp["tracks"][0]["clips"][0].get("id").cloned());
                    if let (Some(clip), Some((name, _))) = (clip, recipes.get(i)) {
                        actions.push(Action::Run("recipe.apply".into(), json!({ "clip": clip, "recipe": name })));
                        actions.push(Action::Status(format!("Recipe {}: {name}", i + 1)));
                    }
                }
            }
        }
        if !(self.stage_nodes && self.nodes.hovered) {
            self.timeline.shortcuts(ctx, s, actions);
        }
    }

    /// Run `p` now, or ask about unsaved changes first.
    fn confirm_then(&mut self, p: Pending, s: &Snap) {
        if s.dirty {
            self.confirm = Some(p);
        } else {
            self.go(p);
        }
    }

    /// Install the downloaded update: the app ends here and the new version opens. Changes made since the user
    /// was asked about saving are written as a snapshot first, so the new version offers them back.
    fn install_update(&mut self) -> Result<(), String> {
        self.stop_playing();
        self.exports.cancel_all();
        if self.ctl.doc().dirty() {
            self.autosave.write(&self.ctl.doc(), true)?;
        } else {
            self.autosave.quit();
        }
        self.settings.save();
        self.updates.install()
    }

    fn go(&mut self, p: Pending) {
        match p {
            Pending::Open(path) => self.open(path),
            Pending::New => {
                self.stop_playing();
                *self.ctl.doc() = Doc::new(commands::new_project(vec![]), None);
                self.status = "New project.".into();
            }
            Pending::Quit => self.quitting = true,
            Pending::Update => {
                self.updates.open = true;
                self.updates.download(true);
            }
        }
    }

    fn menus(&mut self, ui: &mut egui::Ui, s: &Snap, actions: &mut Vec<Action>) {
        egui::MenuBar::new().ui(ui, |ui| {
            ui.menu_button("File", |ui| {
                if ui.button("New  Ctrl+N").clicked() {
                    self.confirm_then(Pending::New, s);
                }
                if ui.button("Open…  Ctrl+O").clicked() {
                    self.confirm_then(Pending::Open(None), s);
                }
                ui.menu_button("Open recent", |ui| {
                    if self.recent.paths.is_empty() {
                        ui.label(egui::RichText::new("Nothing yet").color(T.dim));
                    }
                    for p in self.recent.paths.clone() {
                        let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                        if ui.button(&name).on_hover_text(p.display().to_string()).clicked() {
                            if p.exists() {
                                self.confirm_then(Pending::Open(Some(p.clone())), s);
                            } else {
                                self.recent.forget(&p);
                                self.status = format!("{} is gone (moved or deleted); it's off the list.", p.display());
                            }
                            ui.close();
                        }
                    }
                });
                if ui.button("Save  Ctrl+S").clicked() {
                    self.save(false);
                }
                if ui.button("Save as…  Ctrl+Shift+S").clicked() {
                    self.save(true);
                }
                if ui.button("Save a new version  Ctrl+Alt+S").on_hover_text("Save as the next numbered file beside this one (song-v2.mosh, song-v3.mosh…) and carry on in it: the one before stays as it was").clicked() {
                    actions.push(Action::SaveVersion);
                    ui.close();
                }
                ui.menu_button("Earlier autosaves", |ui| {
                    let list = autosave::history(s.path.as_deref());
                    if list.is_empty() {
                        ui.label(egui::RichText::new("None yet: the last 20 autosaves of each project are kept here.").small().color(T.dim));
                    }
                    for (file, time) in list {
                        if ui.button(autosave::ago(time)).on_hover_text("Go back to the project as it was then (what is open now is kept in this list first)").clicked() {
                            actions.push(Action::Restore(file));
                            ui.close();
                        }
                    }
                });
                if ui.button("Collect project…").on_hover_text("Copy the project and every file it uses into a folder you pick, to archive it or move it to another machine. The project open stays the original.").clicked() {
                    if let Some(folder) = rfd::FileDialog::new().set_title("Collect the project into this folder").pick_folder() {
                        actions.push(Action::Collect(folder));
                    }
                    ui.close();
                }
                ui.separator();
                if ui.button("Import media…").clicked() {
                    if let Some(files) = rfd::FileDialog::new().add_filter("Media", &["png", "jpg", "jpeg", "mp4", "mov", "mkv", "webm", "wav", "mp3", "flac", "m4a", "aac", "ogg", "ecproj"]).pick_files() {
                        actions.push(Action::Import(files));
                    }
                }
                if ui.button("Export…  Ctrl+E").clicked() {
                    self.export_dialog = Some(exports::Dialog::new(s, &self.settings));
                }
                if ui.button("Relink missing media…").clicked() {
                    self.missing_open = true;
                    if missing::missing(s).is_empty() {
                        self.status = "No media is missing.".into();
                    }
                    ui.close();
                }
                if ui.button("Save preset of the clip…").on_hover_text("The selected clip's base mix and chain, with the comp's seed and size, as a prototype-style preset file").clicked() {
                    actions.push(presets::save(s));
                    ui.close();
                }
                if ui.button("Load preset into the clip…").clicked() {
                    actions.extend(presets::load(s));
                    ui.close();
                }
                ui.menu_button("Export this frame as PNG", |ui| {
                    let comp_long = s.comp["longSide"].as_f64().unwrap_or(1024.0);
                    for (label, long) in [(format!("Comp size ({comp_long:.0})"), comp_long), ("2K (2048)".into(), 2048.0), ("4K (4096)".into(), 4096.0), ("8K (8192)".into(), 8192.0)] {
                        if ui.button(label).clicked() {
                            let name = format!("{}-{:05}.png", s.path.as_ref().and_then(|p| p.file_stem()).map_or_else(|| "frame".into(), |n| n.to_string_lossy().into_owned()), s.frame as i64);
                            if let Some(p) = rfd::FileDialog::new().add_filter("PNG", &["png"]).set_file_name(name).save_file() {
                                actions.push(Action::Still(p.to_string_lossy().into_owned(), long));
                            }
                            ui.close();
                        }
                    }
                });
                ui.separator();
                if ui.button("Quit").clicked() {
                    self.confirm_then(Pending::Quit, s);
                }
            });
            ui.menu_button("Edit", |ui| {
                if ui.add_enabled(s.can_undo, egui::Button::new("Undo  Ctrl+Z")).clicked() {
                    actions.push(Action::Undo);
                }
                if ui.add_enabled(s.can_redo, egui::Button::new("Redo  Ctrl+Shift+Z")).clicked() {
                    actions.push(Action::Redo);
                }
                ui.menu_button("History", |ui| {
                    if s.undo_names.is_empty() && s.redo_names.is_empty() {
                        ui.label(egui::RichText::new("Nothing done yet").color(T.dim));
                    }
                    egui::ScrollArea::vertical().max_height(420.0).show(ui, |ui| {
                        // What redo would bring back (dim, the furthest first), then what was done, newest first.
                        for (i, name) in s.redo_names.iter().enumerate().rev() {
                            if ui.button(egui::RichText::new(name).color(T.dim)).on_hover_text("Redo up to here").clicked() {
                                actions.push(Action::History(s.redo_names.len() as i32 - i as i32));
                                ui.close();
                            }
                        }
                        for (i, name) in s.undo_names.iter().enumerate() {
                            let label = if i == 0 { format!("> {name}") } else { name.clone() };
                            if ui.button(label).on_hover_text(if i == 0 { "The last thing done" } else { "Go back to just after this" }).clicked() {
                                actions.push(Action::History(-(i as i32)));
                                ui.close();
                            }
                        }
                    });
                });
                ui.separator();
                let has = !self.timeline.selection(s).is_empty();
                let cmd = |ui: &mut egui::Ui, on: bool, label: &str| ui.add_enabled(on, egui::Button::new(label)).clicked();
                if cmd(ui, has, "Cut  Ctrl+X") {
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::RequestCut);
                    ui.close();
                }
                if cmd(ui, has, "Copy  Ctrl+C") {
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::RequestCopy);
                    ui.close();
                }
                if ui.button("Copy picture").on_hover_text("This frame at the comp's full size, on the clipboard").clicked() {
                    actions.push(Action::CopyFrame);
                    ui.close();
                }
                if ui.button("Paste  Ctrl+V").on_hover_text("Copied clips at the playhead, copied effects onto the selected clip, or a picture from the clipboard").clicked() {
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::RequestPaste);
                    ui.close();
                }
                for (label, edit) in [("Duplicate  Ctrl+D", timeline::MenuEdit::Duplicate), ("Delete  Del", timeline::MenuEdit::Delete), ("Ripple delete  Shift+Del", timeline::MenuEdit::RippleDelete)] {
                    if cmd(ui, has, label) {
                        self.timeline.edit = Some(edit);
                        ui.close();
                    }
                }
                ui.separator();
                if ui.button("Select all  Ctrl+A").clicked() {
                    self.timeline.edit = Some(timeline::MenuEdit::SelectAll);
                    ui.close();
                }
                if cmd(ui, has, "Deselect  Esc") {
                    self.timeline.edit = Some(timeline::MenuEdit::Deselect);
                    ui.close();
                }
                ui.separator();
                if ui.button("Variations…  V").on_hover_text("Six seeds of this frame side by side: keep one as a take of the clip (or the comp's seed)").clicked() {
                    actions.push(Action::Variations);
                }
                if ui.button("Reseed  R").on_hover_text("A new seed for the comp").clicked() {
                    actions.push(Action::Run("comp.set".into(), json!({ "comp": s.comp["id"], "seed": rack::random_seed() })));
                }
                if ui.button("Next take  Shift+R").on_hover_text("Step the clip to its next take (its kept seeds)").clicked() {
                    if let Some(k) = variations::target_clip(s) {
                        actions.push(Action::Run("clip.take".into(), json!({ "clip": k, "step": 1 })));
                    }
                }
            });
            self.perform.menu(ui, actions, self.live.record, self.settings.midi_clock);
            ui.menu_button("Help", |ui| {
                if ui.button("Quick guide  F1").clicked() {
                    self.help = help::Open::Guide;
                    ui.close();
                }
                if ui.button("Keyboard shortcuts").clicked() {
                    self.help = help::Open::Keys;
                    ui.close();
                }
                if ui.button("Change shortcuts…").on_hover_text("Give any shortcut another key").clicked() {
                    self.keys.open = true;
                    ui.close();
                }
                if ui.selectable_label(self.settings.info, "Info view  ?").on_hover_text("Explain the control under the pointer at once (its tooltip shows without waiting)").clicked() {
                    self.settings.info = !self.settings.info;
                    ui.close();
                }
                if ui.button("Walkthrough").clicked() {
                    self.tour = Some(0);
                    ui.close();
                }
                if ui.button("Report a bug…").on_hover_text("Save a screenshot, this frame, the project, recent messages and versions to a folder in Documents (nothing is sent)").clicked() {
                    let r = self.report_bug(&ui.ctx().clone(), report::folder(), true);
                    self.status = match r {
                        Ok(d) => format!("Saved a bug report in {}: attach that folder to a message.", d.display()),
                        Err(e) => format!("Couldn't save the report: {e}"),
                    };
                    ui.close();
                }
                if ui.button("Check for updates…").on_hover_text(format!("This is version {}", update::VERSION)).clicked() {
                    self.updates.check(true);
                    ui.close();
                }
                if ui.button("Settings…").clicked() {
                    self.settings_open = true;
                    ui.close();
                }
                if ui.button("Third-party licences").clicked() {
                    self.help = help::Open::Licences;
                    ui.close();
                }
            });
            ui.separator();
            self.doc_bar(ui, s, actions);
        });
    }

    /// The transport under the monitor: the timecode on the left; jog, start, reverse, stop, play, end and loop in
    /// the middle; the loop region's in and out marks on the right.
    fn transport(&mut self, ui: &mut egui::Ui, s: &Snap, actions: &mut Vec<Action>) {
        use icons::Icon;
        let fps = s.comp["fps"].as_f64().unwrap_or(30.0);
        let frames = s.comp["frames"].as_f64().unwrap_or(1.0);
        let last = (frames - 1.0).max(0.0);
        let row = ui.available_rect_before_wrap();
        let row = egui::Rect::from_min_size(row.min, egui::vec2(row.width(), 26.0));
        ui.allocate_rect(row, egui::Sense::hover());
        let gap = ui.spacing().item_spacing.x;
        let mid_w = 2.0 * 22.0 + 9.0 + 6.0 * 30.0 + 8.0 * gap;
        let mid = egui::Rect::from_center_size(row.center(), egui::vec2(mid_w, 22.0));
        let lr = egui::Layout::left_to_right(egui::Align::Center);
        ui.scope_builder(egui::UiBuilder::new().max_rect(mid).layout(lr), |ui| {
            if icons::button_w(ui, Icon::PrevFrame, false, "Back one frame (Left; Shift: 10)", 22.0).clicked() {
                actions.push(Action::Seek((s.frame - 1.0).max(0.0)));
            }
            if icons::button_w(ui, Icon::NextFrame, false, "Forward one frame (Right; Shift: 10)", 22.0).clicked() {
                actions.push(Action::Seek((s.frame + 1.0).min(last)));
            }
            icons::divider(ui);
            if icons::button_w(ui, Icon::Start, false, "Go to the start (Home)", 30.0).clicked() {
                actions.push(Action::Seek(0.0));
            }
            if icons::button_w(ui, Icon::Reverse, self.shuttle.0 < 0.0, "Play in reverse (J; again: faster)", 30.0).clicked() {
                self.shuttle_key(-1, s, actions);
            }
            if icons::button_w(ui, Icon::Stop, false, "Stop (K)", 30.0).clicked() {
                self.shuttle_key(0, s, actions);
            }
            let (icon, tip) = if s.playing { (Icon::Pause, "Pause (Space)") } else { (Icon::Play, "Play (Space; L plays faster)") };
            if icons::button_w(ui, icon, s.playing, tip, 30.0).clicked() {
                actions.push(Action::TogglePlay);
            }
            if icons::button_w(ui, Icon::End, false, "Go to the end (End)", 30.0).clicked() {
                actions.push(Action::Seek(last));
            }
            let tip = if self.no_loop { "Loop playback: off (playback stops at the end)" } else { "Loop playback: on (round the loop region, or the whole comp)" };
            if icons::button_w(ui, Icon::Loop, !self.no_loop, tip, 30.0).clicked() {
                self.no_loop = !self.no_loop;
                if let Some(p) = self.playing.take() {
                    p.player.stop();
                }
            }
        });
        let left = egui::Rect::from_min_max(row.min, egui::pos2((mid.left() - 8.0).max(row.left()), row.bottom()));
        ui.scope_builder(egui::UiBuilder::new().max_rect(left).layout(lr), |ui| {
            ui.set_clip_rect(left);
            ui.add_space(4.0);
            let secs = s.frame / fps;
            let tc = format!("{:02}:{:02}:{:02}", (secs / 60.0).floor(), (secs % 60.0).floor(), (s.frame % fps.max(1.0)).floor());
            ui.label(egui::RichText::new(tc).monospace().size(15.0).color(T.text)).on_hover_text("Minutes : seconds : frames at the playhead");
            ui.monospace(egui::RichText::new(format!("{} / {}", s.frame as i64, frames as i64)).color(T.dim)).on_hover_text("Frame at the playhead / the comp's length");
            ui.monospace(egui::RichText::new(format!("bar {}", commands::timing::bar_beat(&s.project["tempo"], fps, s.frame))).color(T.dim)).on_hover_text("Bar.beat at the playhead, from the comp's tempo");
        });
        let right = egui::Rect::from_min_max(egui::pos2((mid.right() + 8.0).min(row.right()), row.top()), row.max);
        ui.scope_builder(egui::UiBuilder::new().max_rect(right).layout(egui::Layout::right_to_left(egui::Align::Center)), |ui| {
            ui.set_clip_rect(right);
            ui.add_space(4.0);
            if icons::button(ui, Icon::MarkOut, false, "Loop end at the playhead (O)").clicked() {
                self.timeline.set_loop(s, "out");
            }
            if icons::button(ui, Icon::MarkIn, false, "Loop start at the playhead (I)").clicked() {
                self.timeline.set_loop(s, "in");
            }
            if ui.add(egui::Button::selectable(s.metronome, "Click")).on_hover_text("Metronome: a click on each beat while playing (higher on a bar's first beat), at the project's tempo and offset. It is never in an export.").clicked() {
                actions.push(Action::Metronome(!s.metronome));
            }
            if let Some((a, b)) = s.loop_range {
                if ui.small_button("clear").on_hover_text("Remove the loop region: play and export the whole comp").clicked() {
                    self.timeline.set_loop(s, "clear");
                }
                ui.monospace(egui::RichText::new(format!("{a:.0}–{b:.0}")).color(T.playhead)).on_hover_text("The loop region (frames)");
            }
            if s.playing {
                ui.monospace(egui::RichText::new(format!("{:.1} fps", self.rate.2)).color(T.dim)).on_hover_text("Frames shown per second");
            }
        });
    }

    /// The rest of the menu bar: the project's name, Back from a nested comp, and the comp switcher.
    fn doc_bar(&mut self, ui: &mut egui::Ui, s: &Snap, actions: &mut Vec<Action>) {
        let name = s.path.as_ref().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "Untitled".into());
        ui.label(egui::RichText::new(format!("{name}{}", if s.dirty { " •" } else { "" })).color(T.dim));
        ui.separator();
        if let Some((back, _)) = self.comp_stack.last() {
            let name = s.project["comps"].as_array().and_then(|cs| cs.iter().find(|c| c["id"] == back.as_str())).and_then(|c| c["name"].as_str()).unwrap_or("the comp").to_string();
            if ui.button(format!("< Back to {name}")).on_hover_text("Back to the comp this one was opened from").clicked() {
                actions.push(Action::CompBack);
            }
        }
        comp_switcher(ui, s, actions);
        if ui.small_button("Resample range").on_hover_text("Render the loop (or the comp) into a new video source of the selected clip (Ctrl+J consolidates the clip; S resamples this frame)").clicked() {
            actions.push(Action::ResampleRange(None, None, None));
        }
    }
}

/// A file the control API drops on the window.
#[derive(Debug)]
struct Dropped(PathBuf);

impl egui::DroppedFile for Dropped {
    fn path(&self) -> &std::path::Path {
        &self.0
    }
    fn bytes(&self) -> Result<Vec<u8>, String> {
        std::fs::read(&self.0).map_err(|e| e.to_string())
    }
}

impl eframe::App for App {
    fn raw_input_hook(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        if !self.drop_next.is_empty() {
            raw.dropped_files = self.drop_next.drain(..).map(|p| std::sync::Arc::new(Dropped(p)) as egui::DroppedFileHandle).collect();
            ctx.request_repaint();
        }
        if let Some((evs, mods, reply)) = self.inject.pop_front() {
            raw.events.push(egui::Event::ModifiersChanged(mods));
            raw.events.extend(evs);
            self.injected.push(reply);
            ctx.request_repaint();
        }
        // Changed shortcuts: their keys become the defaults the app looks for.
        if self.keys.apply(raw, ctx.egui_wants_keyboard_input()) {
            ctx.request_repaint();
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let s = self.snap();
        let mut actions = vec![];
        let pending: Vec<serde_json::Value> = self.recover.iter().map(|r| json!({ "name": r.name(), "path": r.path, "time": r.time })).collect();
        self.host.serve(&ctx, &self.ctl, &mut actions, &self.perform, &pending, &self.timeline.geometry);
        self.drive_player(&s);
        self.drive_shuttle(&ctx, &s);
        self.tick_morph(&ctx);
        // While playing, the player's frames go to the monitor and set the playhead.
        if let Some(p) = &mut self.playing {
            if let Some((f, img)) = p.player.take() {
                self.monitor.show_frame(&ctx, img, s.rev, f as f64);
                self.ctl.doc().set_playhead(f as f64, true);
                let now = std::time::Instant::now();
                let dt = now.duration_since(self.rate.0).as_secs_f64();
                self.rate.1 += 1.0;
                if dt >= 0.5 {
                    self.rate = (now, 0.0, self.rate.1 / dt);
                }
            }
            if let Some(e) = p.player.error() {
                self.status = e;
            }
            if p.player.finished() {
                self.ctl.doc().set_playing(false);
            }
            ctx.request_repaint();
        }
        // MIDI and OSC: learn, mappings and live triggers, then gates closing and knob turns settling.
        if let Some(i) = &self.inputs {
            while let Ok(e) = i.rx.try_recv() {
                actions.push(Action::Control(e));
            }
        }
        if self.live.tick(&mut self.ctl.doc()) {
            ctx.request_repaint_after(std::time::Duration::from_millis(30));
        }
        if self.pick.is_some() && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape)) {
            actions.push(Action::Pick(None));
        }
        if self.live.learn.is_some() && ctx.input(|i| i.key_pressed(Key::Escape)) {
            actions.push(Action::Learn(None));
        }
        self.shortcuts(&ctx, &s, &mut actions);
        // A tempo detection that finished sets the tempo (one undo step).
        if let Some(r) = self.detect.as_ref().and_then(|d| d.poll()) {
            self.detect = None;
            self.thumbs.forget_tempos();
            match r {
                Ok((args, msg)) => {
                    actions.push(Action::Run("tempo.set".into(), args));
                    actions.push(Action::Status(msg));
                }
                Err(e) => self.status = format!("Tempo detection failed: {e}"),
            }
        }
        self.timeline.detecting = self.detect.is_some();
        // Files dropped on the window go to the bin.
        // Files dropped on the window: on a picture track at the pointer (Alt inserts), else into the bin.
        let dropped: Vec<PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).collect());
        if !dropped.is_empty() {
            match self.timeline.drop_spot.clone() {
                Some(spot) => self.drop_files(&s, dropped, spot),
                None => actions.push(Action::Import(dropped)),
            }
        }

        egui::Panel::top("menus").show(ui, |ui| self.menus(ui, &s, &mut actions));
        // A project that opens with files missing lists them (once per project).
        if self.missing_checked.as_ref() != Some(&s.path) {
            self.missing_checked = Some(s.path.clone());
            let n = missing::missing(&s).len();
            if n > 0 {
                self.missing_open = true;
                self.status = format!("{n} media file{} missing: relink them in the Missing media window.", if n == 1 { " is" } else { "s are" });
            }
        }
        missing::show(&ctx, &s, &self.lib, &mut self.missing_open, &mut actions);
        // Flatten asks first: the track's clips, transitions and insert go for the frozen video.
        if let Some(tid) = self.flatten_ask.clone() {
            let name = s.comp["tracks"].as_array().and_then(|ts| ts.iter().find(|t| t["id"] == tid.as_str())).and_then(|t| t["name"].as_str()).unwrap_or("this track").to_string();
            egui::Window::new("Flatten?").collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(&ctx, |ui| {
                ui.label(format!("Flatten {name}: its frozen video becomes its one clip, and its clips, transitions and insert go (they're baked in). Undo brings them back."));
                ui.horizontal(|ui| {
                    if ui.button("Flatten").clicked() {
                        actions.push(Action::Flatten(tid.clone()));
                        self.flatten_ask = None;
                    }
                    if ui.button("Cancel").clicked() {
                        self.flatten_ask = None;
                    }
                });
            });
        }
        egui::Panel::bottom("status").show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(&self.status).color(T.dim));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    self.exports.summary(ui);
                    if let Some((dev, level)) = self.perform.level() {
                        ui.add(egui::ProgressBar::new(level as f32).desired_width(60.0)).on_hover_text(format!("{dev}: the live input's level"));
                        ui.label(egui::RichText::new("live in").small().color(T.dim));
                        ctx.request_repaint_after(std::time::Duration::from_millis(50));
                    }
                });
            });
        });
        // The monitor alone hides the other panels (and the node editor).
        let alone = self.monitor_only;
        if alone {
            self.stage_nodes = false;
        }
        if !alone {
        egui::Panel::bottom("timeline").resizable(true).default_size(260.0).min_size(120.0).show(ui, |ui| self.timeline.show(ui, &s, &mut self.thumbs, &mut actions));
        let rack = egui::Panel::left("rack").resizable(true).default_size(320.0).min_size(220.0).show(ui, |ui| self.rack.show(ui, &s, &mut actions));
        // A bin item dropped on the rack: a source of the selected clip.
        if egui::DragAndDrop::has_payload_of_type::<drops::BinItem>(&ctx) && ctx.input(|i| i.pointer.any_released() && i.pointer.hover_pos().is_some_and(|p| rack.response.rect.contains(p))) {
            if let Some(item) = egui::DragAndDrop::take_payload::<drops::BinItem>(&ctx) {
                actions.push(Action::DropSource((*item).clone()));
            }
        }
        egui::Panel::right("bin").resizable(true).default_size(240.0).min_size(160.0).show(ui, |ui| {
            self.bin_geometry = self.bin.show(ui, &s, &mut self.thumbs, &mut actions);
            ui.separator();
            self.exports.show(ui);
        });
        }
        egui::CentralPanel::default().show(ui, |ui| {
            ui.horizontal(|ui| {
                if alone && ui.button("Show everything").on_hover_text("Bring the rack, the bin and the timeline back (`)").clicked() {
                    actions.push(Action::MonitorOnly(Some(false)));
                }
                if ui.selectable_label(!self.stage_nodes, "Monitor").clicked() {
                    self.stage_nodes = false;
                }
                if ui.selectable_label(self.stage_nodes && !self.stage_split, "Nodes").on_hover_text("The selected clip's node graph (or the final chain's, on the rack's Comp tab)").clicked() {
                    self.stage_nodes = true;
                    self.stage_split = false;
                }
                if ui.selectable_label(self.stage_nodes && self.stage_split, "Both").on_hover_text("The monitor and the node editor side by side").clicked() {
                    self.stage_nodes = true;
                    self.stage_split = true;
                }
            });
            // The transport, under the monitor (not under the node editor alone).
            if !self.stage_nodes || self.stage_split {
                egui::Panel::bottom("transport").resizable(false).show_separator_line(false).frame(egui::Frame::new().fill(T.bg).inner_margin(egui::Margin::symmetric(0, 3))).show(ui, |ui| self.transport(ui, &s, &mut actions));
            }
            if self.stage_nodes && self.stage_split {
                let owner = if self.rack.on_comp(&s) {
                    Some((format!("final:{}", s.comp["id"].as_str().unwrap_or("")), s.comp.get("finalGraph").filter(|g| !g.is_null()).cloned()))
                } else {
                    s.selected_clip().map(|(_, k)| (k["id"].as_str().unwrap_or("").to_string(), k.get("graph").filter(|g| !g.is_null()).cloned()))
                };
                let full = ui.available_rect_before_wrap();
                let half = full.width() / 2.0;
                let left = egui::Rect::from_min_size(full.min, egui::vec2(half - 3.0, full.height()));
                let right = egui::Rect::from_min_max(egui::pos2(full.left() + half + 3.0, full.top()), full.max);
                ui.scope_builder(egui::UiBuilder::new().max_rect(left), |ui| {
                    if !s.playing {
                        let live = perform::is_live(&s, &self.perform);
                        self.monitor.request(&ctx, &self.ctl, &s, left.size(), live);
                    }
                    self.monitor.show(ui, &s, self.pick.as_ref(), &mut actions);
                });
                ui.scope_builder(egui::UiBuilder::new().max_rect(right), |ui| {
                    self.nodes.show(ui, &s, owner, &mut self.rack, &mut actions);
                });
                return;
            }
            if self.stage_nodes {
                // The graph: the selected clip's, or the comp's final graph on the Comp tab.
                let owner = if self.rack.on_comp(&s) {
                    Some((format!("final:{}", s.comp["id"].as_str().unwrap_or("")), s.comp.get("finalGraph").filter(|g| !g.is_null()).cloned()))
                } else {
                    s.selected_clip().map(|(_, k)| (k["id"].as_str().unwrap_or("").to_string(), k.get("graph").filter(|g| !g.is_null()).cloned()))
                };
                self.nodes.show(ui, &s, owner, &mut self.rack, &mut actions);
                return;
            }
            self.nodes.hovered = false;
            let size = ui.available_size();
            if !s.playing {
                let live = perform::is_live(&s, &self.perform);
                self.monitor.request(&ctx, &self.ctl, &s, size, live);
            }
            self.monitor.show(ui, &s, self.pick.as_ref(), &mut actions);
        });

        if let Some(mut v) = self.variations.take() {
            if v.show(&ctx, &s, &self.ctl, &mut actions) {
                self.variations = Some(v);
            }
        }
        self.poll_freezes();
        self.poll_resamples();
        self.poll_moshes();
        // Recent projects follow the document; the window title shows its name and unsaved changes.
        self.recent.follow(s.path.as_deref());
        let title = format!("{}{}", if s.dirty { "• " } else { "" }, s.path.as_ref().and_then(|p| p.file_stem()).map_or_else(|| "Untitled".into(), |n| n.to_string_lossy().into_owned()));
        if title != self.title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.title = title;
        }
        if let Some(m) = self.perform.poll(&self.ctl) {
            self.status = m;
        }
        // Spout gets each new picture the monitor shows.
        self.monitor.keep = self.perform.spout.is_some();
        if let Some(img) = self.monitor.take_fresh() {
            self.perform.send(img);
        }
        let bg = s.comp["background"].as_str().unwrap_or("").to_string();
        self.perform.output_window(&ctx, self.monitor.texture(), &bg);
        if let Some(d) = &mut self.export_dialog {
            match d.show(&ctx, &s) {
                exports::Choice::Open => {}
                exports::Choice::Cancel => self.export_dialog = None,
                exports::Choice::Add(jobs) => {
                    for job in jobs {
                        // The next export starts in this one's folder.
                        if let Some(dir) = PathBuf::from(&job.out).parent().filter(|d| !d.as_os_str().is_empty()) {
                            self.settings.export_dir = dir.to_string_lossy().into_owned();
                        }
                        let long = s.project["comps"].as_array().into_iter().flatten().find(|c| c["id"] == job.comp.as_str()).and_then(|c| c["longSide"].as_f64()).unwrap_or(1024.0);
                        exports::remember(&job, long, &mut self.settings);
                        match project_of(&s.project) {
                            Ok(p) => self.exports.add(job, p, self.lib.clone(), &ctx),
                            Err(e) => self.status = e,
                        }
                    }
                    self.export_dialog = None;
                }
            }
        }
        if let Some(p) = self.confirm.clone() {
            let mut close = None;
            egui::Window::new("Unsaved changes").collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(&ctx, |ui| {
                ui.label("The project has changes that aren't saved.");
                ui.horizontal(|ui| {
                    if ui.button("Save").clicked() {
                        close = Some(self.save(false));
                    }
                    if ui.button("Don't save").clicked() {
                        close = Some(true);
                    }
                    if ui.button("Cancel").clicked() {
                        self.confirm = None;
                    }
                });
            });
            if close == Some(true) {
                self.confirm = None;
                self.go(p);
            }
        }

        if ctx.input(|i| i.key_pressed(Key::F1)) {
            self.help = if self.help == help::Open::Guide { help::Open::None } else { help::Open::Guide };
        }
        if !ctx.egui_wants_keyboard_input() && ctx.input(|i| i.key_pressed(Key::Questionmark) || (i.key_pressed(Key::Slash) && i.modifiers.shift)) {
            self.settings.info = !self.settings.info;
            self.status = if self.settings.info { "Info view on: point at a control to see what it does (? turns it off).".into() } else { "Info view off.".into() };
        }
        help::show(&ctx, &mut self.help);
        self.keys.window(&ctx);
        // Updates: the window, the check the app makes by itself, and the install once a download is checked.
        match self.updates.window(&ctx, &mut self.settings.updates) {
            Some(update::Ask::Install) => {
                let s = self.snap();
                self.confirm_then(Pending::Update, &s);
            }
            Some(update::Ask::Skip(v)) => self.settings.skip_version = v,
            None => {}
        }
        if self.updates.tick(self.settings.updates, &self.settings.skip_version) {
            if let Err(e) = self.install_update() {
                self.status = e.clone();
                self.updates.state = update::State::Failed(e);
            }
        }
        // Settings: the window, the info view's instant tooltips, and keeping the view preferences.
        if settings::window(&ctx, &mut self.settings_open, &mut self.settings) {
            media::proxy::set_ffmpeg(Some(self.settings.ffmpeg.clone()));
        }
        audio::clock::set_output(&self.settings.audio_out);
        autosave::set_interval(self.settings.autosave_seconds);
        // The interface's scale (Settings, or Ctrl + / Ctrl -) and the window's size are remembered. The size is kept
        // in pixels at 100% (points × scale), and only while the window is neither maximised nor minimised.
        self.settings.scale = ctx.zoom_factor();
        let (inner, maximized, minimized) = ctx.input(|i| (i.viewport().inner_rect, i.viewport().maximized.unwrap_or(false), i.viewport().minimized.unwrap_or(false)));
        if !minimized {
            self.settings.maximized = maximized;
            if let Some(r) = inner.filter(|r| !maximized && r.width() > 100.0 && r.height() > 100.0) {
                let z = ctx.zoom_factor();
                self.settings.window = [(r.width() * z).round(), (r.height() * z).round()];
            }
        }
        let info = self.settings.info;
        ctx.global_style_mut(|st| {
            st.interaction.tooltip_delay = if info { 0.0 } else { 0.5 };
            st.interaction.show_tooltips_only_when_still = !info;
        });
        let now = settings::Settings {
            strips: !self.timeline.no_strips,
            waves: !self.timeline.no_waves,
            lanes_under: !self.timeline.lanes_bottom,
            follow: !self.timeline.no_follow,
            row_h: self.timeline.row_h,
            preview: self.monitor.cap,
            handles: self.monitor.gizmo,
            guides: self.monitor.guides.clone(),
            favourites: self.rack.favs.clone(),
            shortcuts: self.keys.over.clone(),
            ..self.settings.clone()
        };
        if now != self.saved_settings {
            now.save();
            self.saved_settings = now.clone();
        }
        self.settings = now;
        if help::tour(&ctx, &mut self.tour, &mut actions) {
            self.settings.toured = true;
        }
        // Scrubbing: a snippet of the sound under the playhead.
        if self.timeline.scrubbing() && !s.playing {
            let f = self.ctl.doc().frame();
            self.scrub.at(&s.project, s.comp["id"].as_str().unwrap_or(""), f);
        }
        // Recent messages, for bug reports.
        if !self.status.is_empty() && self.status_log.last() != Some(&self.status) {
            self.status_log.push(self.status.clone());
            if self.status_log.len() > 200 {
                self.status_log.remove(0);
            }
        }
        // A still finished: say where it went.
        if let Some((out, rx)) = &self.still {
            if let Ok(r) = rx.try_recv() {
                self.status = match r {
                    Ok((w, h)) => format!("Saved this frame, {w}×{h}, to {out}."),
                    Err(e) => format!("The still failed: {e}"),
                };
                self.still = None;
            }
        }
        if let Some(rx) = &self.collecting {
            if let Ok(r) = rx.try_recv() {
                self.status = match r {
                    Ok(c) => {
                        let missing = if c.missing.is_empty() { String::new() } else { format!(" {} missing file{} could not be copied: {}.", c.missing.len(), if c.missing.len() == 1 { "" } else { "s" }, c.missing.join(", ")) };
                        format!("Collected into {}: {} file{}, {}.{missing} The project open is still the original.", c.file.display(), c.copied, if c.copied == 1 { "" } else { "s" }, versions::size(c.bytes))
                    }
                    Err(e) => format!("Collecting failed: {e}"),
                };
                self.collecting = None;
            }
        }
        if let Some(rx) = &self.copying {
            if let Ok(r) = rx.try_recv() {
                self.status = match r {
                    Ok((w, h)) => format!("Copied this frame, {w}×{h}: paste it anywhere."),
                    Err(e) => format!("Copying the frame failed: {e}"),
                };
                self.copying = None;
            }
        }
        // The offer to recover unsaved work left by a session that crashed or was killed.
        if let Some(r) = self.recover.first() {
            let mut answer = None;
            egui::Window::new("Recover unsaved work").collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(&ctx, |ui| {
                ui.label(format!("The app closed with unsaved changes to {} ({}). Recover them?", r.name(), r.when()));
                if self.recover.len() > 1 {
                    ui.label(egui::RichText::new(format!("{} more after this one.", self.recover.len() - 1)).color(T.dim));
                }
                ui.horizontal(|ui| {
                    if ui.button("Recover").clicked() {
                        answer = Some(true);
                    }
                    if ui.button("Discard").clicked() {
                        answer = Some(false);
                    }
                });
            });
            if let Some(a) = answer {
                actions.push(Action::Recover(a));
            }
        }

        self.apply(actions, &s);
        self.grow_comp();
        // Injected input handled this frame: answer with the layout it drew. More waiting: wake the next frame.
        for reply in self.injected.drain(..) {
            let _ = reply.send(Ok(json!({ "timeline": self.timeline.geometry, "monitor": self.monitor.view(), "alone": self.monitor_only, "metronome": self.settings.metronome, "midiClock": self.settings.midi_clock, "bin": self.bin_geometry, "binPicked": self.bin.picked, "keys": self.keys.listed() })));
        }
        if !self.inject.is_empty() {
            wake(&ctx);
        }
        // The document's playhead runs round the same loop as the player between its frames (synced after this
        // frame's actions, so a loop set by the API holds before the next play).
        {
            let mut d = self.ctl.doc();
            if d.loop_range != self.timeline.loop_range {
                d.loop_range = self.timeline.loop_range;
            }
        }
        // Every 30 s: a snapshot of unsaved work.
        self.autosave.follow(&self.ctl.doc());
        let saved = self.autosave.tick(&self.ctl.doc());
        if let Err(e) = saved {
            self.status = e;
        }
        // Closing the window asks about unsaved changes first.
        if ctx.input(|i| i.viewport().close_requested()) && !self.quitting {
            if self.snap().dirty {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.confirm = Some(Pending::Quit);
            }
        }
        if self.quitting {
            self.stop_playing();
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        if self.exports.busy() {
            ctx.request_repaint_after(std::time::Duration::from_millis(200));
        }
        // The control API may have changed the document: look again soon.
        ctx.request_repaint_after(std::time::Duration::from_millis(250));
    }

    fn on_exit(&mut self) {
        // A clean quit (unsaved changes were saved or let go): this session's snapshots go.
        self.autosave.quit();
        self.stop_playing();
        self.exports.cancel_all();
    }
}

/// Panics are written to `%LOCALAPPDATA%\moshpit-native\crashes\crash-<unix ms>.txt` (message, thread, place
/// and a backtrace): the window has no console, so a panic used to close the app leaving no trace of why.
fn log_panics() {
    let base = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    let dir = base.join("moshpit-native").join("crashes");
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
        let thread = std::thread::current().name().unwrap_or("unnamed").to_string();
        let trace = std::backtrace::Backtrace::force_capture();
        let text = format!("{info}\nthread: {thread}\nversion: {}\n\n{trace}\n", env!("CARGO_PKG_VERSION"));
        let _ = std::fs::create_dir_all(&dir);
        let _ = std::fs::write(dir.join(format!("crash-{ms}.txt")), text);
        previous(info);
    }));
}

fn main() -> eframe::Result {
    log_panics();
    let path = std::env::args().nth(1).map(PathBuf::from);
    // One window: a second launch (double-clicking a project, say) hands its file to the running app and stops.
    // Only a native app answers app.focus (the Electron app shares the connection file but not that method).
    if std::env::var_os("MOSHPIT_MULTI").is_none() {
        let mut probe = control::mcp::Client::with_timeout(std::time::Duration::from_secs(5));
        let abs = path.as_ref().map(|p| std::fs::canonicalize(p).unwrap_or_else(|_| p.clone()).to_string_lossy().trim_start_matches(r"\\?\").to_string());
        if probe.call("app.focus", &json!({ "path": abs })).is_ok() {
            return Ok(());
        }
    }
    let lib = Arc::new(Library::new());
    let (doc, status) = match &path {
        Some(p) => match control::open_project(p) {
            Ok(v) => (Doc::new(v, Some(p.clone())), format!("Opened {}.", p.display())),
            Err(e) => (Doc::new(commands::new_project(vec![]), None), e),
        },
        None => (Doc::new(commands::new_project(vec![]), None), "Drop images, videos or songs on the window, or File > Import media.".into()),
    };
    perform::relink(&doc.project);
    let recover = autosave::list();
    #[cfg(feature = "motion")]
    session::files::install_motion();
    #[cfg(feature = "motion")]
    motion::warm_fonts();
    // The engine's fonts (labels and type), so the first frame with text doesn't wait for them.
    std::thread::spawn(engine::fonts::warm);
    // Face mesh, face boxes and the AI cut-out (a few hundred ms to load, so not on the way to the window).
    std::thread::spawn(|| {
        if let Err(e) = vision::install() {
            eprintln!("vision: {e}");
        }
    });
    let (host, inbox) = host::pair();
    let ctl = Arc::new(Control::new(doc, Box::new(Native { lib: lib.clone() })).with_host(Box::new(host)));
    let server = match Server::start(ctl.clone()) {
        Ok(s) => Some(s),
        Err(e) => {
            eprintln!("control API: {e}");
            None
        }
    };
    let options = eframe::NativeOptions {
        renderer: eframe::Renderer::Wgpu,
        // The size it had last time (and maximised if it was); its place is the system's to choose, so a window
        // last on a screen that has gone still opens where it can be seen.
        viewport: {
            let last = settings::Settings::load();
            egui::ViewportBuilder::default().with_inner_size(last.window).with_maximized(last.maximized).with_min_inner_size([900.0, 560.0]).with_title("app").with_drag_and_drop(true)
        },
        ..Default::default()
    };
    eframe::run_native(
        "app",
        options,
        Box::new(move |cc| {
            theme::apply(&cc.egui_ctx);
            let prefs = settings::Settings::load();
            media::proxy::set_ffmpeg(Some(prefs.ffmpeg.clone()));
            cc.egui_ctx.set_zoom_factor(prefs.scale);
            audio::clock::set_output(&prefs.audio_out);
            autosave::set_interval(prefs.autosave_seconds);
            // The rack shows each effect's render time.
            engine::timing::enable(true);
            Ok(Box::new(App {
                ctl: ctl.clone(),
                lib: lib.clone(),
                thumbs: thumbs::Thumbs::new(lib.clone(), cc.egui_ctx.clone()),
                missing_open: false,
                missing_checked: None,
                drop_next: vec![],
                flatten_ask: None,
                comp_stack: vec![],
                stage_split: false,
                settings: prefs.clone(),
                saved_settings: prefs.clone(),
                settings_open: false,
                tour: (!prefs.toured).then_some(0),
                status_log: vec![],
                scrub: scrub::Scrub::new(lib.clone()),
                grown_rev: 0,
                bin_geometry: Value::Null,
                _server: server,
                host: inbox,
                monitor: {
                    let mut m = monitor::Monitor::new(ctl.clone(), &cc.egui_ctx);
                    m.cap = prefs.preview;
                    m.gizmo = prefs.handles;
                    m.guides = prefs.guides.clone();
                    m
                },
                playing: None,
                timeline: {
                    let mut v = timeline::View::default();
                    v.no_strips = !prefs.strips;
                    v.no_waves = !prefs.waves;
                    v.lanes_bottom = !prefs.lanes_under;
                    v.no_follow = !prefs.follow;
                    v.row_h = prefs.row_h;
                    v
                },
                rack: {
                    let mut r = rack::View::default();
                    r.favs = prefs.favourites.clone();
                    r
                },
                exports: exports::Queue::default(),
                export_dialog: None,
                status,
                confirm: None,
                quitting: false,
                rate: (std::time::Instant::now(), 0.0, 0.0),
                live: live::Live::default(),
                perform: perform::Perform::default(),
                ctx: cc.egui_ctx.clone(),
                variations: None,
                nodes: nodes::View::default(),
                stage_nodes: false,
                freezing: vec![],
                moshing: vec![],
                recent: recent::Recent::load(),
                help: help::Open::None,
                still: None,
                copying: None,
                collecting: None,
                keys: keys::Keys::with(prefs.shortcuts.clone()),
                monitor_only: false,
                title: String::new(),
                detect: None,
                autosave: autosave::Autosave::default(),
                updates: update::Updates::new(&cc.egui_ctx),
                recover,
                pick: None,
                shuttle: (0.0, 0.0, std::time::Instant::now()),
                no_loop: false,
                ab: None,
                morph: None,
                morph_ms: 0.0,
                dice: shuffle::Dice::new(),
                inject: Default::default(),
                injected: vec![],
                resampling: vec![],
                resample_mode: resample::Mode::Add,
                bin_sel: None,
                bin: bin::View::default(),
                inputs: Some(live::Inputs::start({
                    let ctx = cc.egui_ctx.clone();
                    Arc::new(move || ctx.request_repaint())
                })),
            }))
        }),
    )
}

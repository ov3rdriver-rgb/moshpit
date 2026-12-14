//! Settings kept between sessions (the Electron app's remembered view preferences and Settings dialog): the
//! timeline's strips, waves, lanes, follow and track height, the monitor's preview size and handles, the info
//! view, the ffmpeg used for files FilmCraft can't decode, and the last export's folder, format, size, sound and encoder. Kept in `%LOCALAPPDATA%\moshpit-native\settings.json`
//! (`MOSHPIT_SETTINGS_FILE`); off when `MOSHPIT_CONTROL_FILE` is set without it, so test runs never touch them.

use eframe::egui::{self, RichText};
use serde_json::{Value, json};
use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Settings {
    pub strips: bool,
    pub waves: bool,
    pub lanes_under: bool,
    pub follow: bool,
    pub row_h: f32,
    pub preview: Option<f64>,
    pub handles: bool,
    pub info: bool,
    pub ffmpeg: String,
    /// The walkthrough was offered (shown or skipped).
    pub toured: bool,
    /// The folder the last export went to (the Export dialog starts there).
    pub export_dir: String,
    /// The last export's format (its label), size as a share of the comp's long side, sound and encoder: the Export
    /// dialog starts from them.
    pub export_format: String,
    pub export_scale: f64,
    pub export_audio: String,
    pub export_encoder: String,
    pub export_effort: String,
    /// The interface's scale (1 is the system's; Ctrl + and Ctrl - change it too).
    pub scale: f32,
    /// The window's size when it was last open (not maximised), and whether it was maximised.
    pub window: [f32; 2],
    pub maximized: bool,
    /// Seconds between autosaves.
    pub autosave_seconds: f64,
    /// The sound output playback uses (empty: the system's default).
    pub audio_out: String,
    /// The monitor's guide (empty: none).
    pub guides: String,
    /// The effects pinned to the top of the Add effect menu, by kind.
    pub favourites: Vec<String>,
    /// The metronome clicks during playback.
    pub metronome: bool,
    /// Incoming MIDI clock sets the tempo and starts and stops playback.
    pub midi_clock: bool,
    /// Changed keyboard shortcuts: id → key ("" for none).
    pub shortcuts: std::collections::BTreeMap<String, String>,
    /// The app checks for updates by itself (at launch and once a day).
    pub updates: bool,
    /// An update the user said not to offer again.
    pub skip_version: String,
}

fn file() -> Option<PathBuf> {
    if let Ok(f) = std::env::var("MOSHPIT_SETTINGS_FILE") {
        return Some(PathBuf::from(f));
    }
    if std::env::var("MOSHPIT_CONTROL_FILE").is_ok() {
        return None;
    }
    let base = std::env::var("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(|_| std::env::temp_dir());
    Some(base.join("moshpit-native").join("settings.json"))
}

impl Settings {
    /// The defaults: every view on, lanes under tracks, fitted rows and preview.
    pub fn defaults() -> Settings {
        Settings { strips: true, waves: true, lanes_under: true, follow: true, row_h: 0.0, preview: None, handles: false, info: false, ffmpeg: String::new(), toured: false, export_dir: String::new(), export_format: String::new(), export_scale: 1.0, export_audio: String::new(), export_encoder: String::new(), export_effort: String::new(), scale: 1.0, window: [1440.0, 900.0], maximized: false, autosave_seconds: 30.0, audio_out: String::new(), guides: String::new(), favourites: vec![], metronome: false, midi_clock: false, shortcuts: Default::default(), updates: true, skip_version: String::new() }
    }

    pub fn load() -> Settings {
        let mut s = Settings::defaults();
        let Some(v) = file().and_then(|f| std::fs::read_to_string(f).ok()).and_then(|t| serde_json::from_str::<Value>(&t).ok()) else {
            // No file: with settings off (a test run), the walkthrough is never offered.
            s.toured = file().is_none();
            return s;
        };
        let b = |k: &str, d: bool| v[k].as_bool().unwrap_or(d);
        s.strips = b("strips", true);
        s.waves = b("waves", true);
        s.lanes_under = b("lanesUnder", true);
        s.follow = b("follow", true);
        s.row_h = v["rowHeight"].as_f64().unwrap_or(0.0) as f32;
        s.preview = v["preview"].as_f64();
        s.handles = b("handles", false);
        s.info = b("info", false);
        s.ffmpeg = v["ffmpeg"].as_str().unwrap_or("").to_string();
        s.toured = b("toured", false);
        s.export_dir = v["exportDir"].as_str().unwrap_or("").to_string();
        let text = |k: &str| v[k].as_str().unwrap_or("").to_string();
        s.export_format = text("exportFormat");
        s.export_scale = v["exportScale"].as_f64().filter(|x| *x > 0.0 && x.is_finite()).unwrap_or(1.0);
        s.export_audio = text("exportAudio");
        s.export_encoder = text("exportEncoder");
        s.export_effort = text("exportEffort");
        s.scale = v["scale"].as_f64().filter(|x| (0.5..=3.0).contains(x)).unwrap_or(1.0) as f32;
        if let (Some(w), Some(h)) = (v["window"][0].as_f64(), v["window"][1].as_f64()) {
            if w >= 900.0 && h >= 560.0 && w <= 16000.0 && h <= 16000.0 {
                s.window = [w as f32, h as f32];
            }
        }
        s.maximized = b("maximized", false);
        s.autosave_seconds = v["autosaveSeconds"].as_f64().filter(|x| (5.0..=3600.0).contains(x)).unwrap_or(30.0);
        s.audio_out = text("audioOut");
        s.guides = text("guides");
        s.metronome = b("metronome", false);
        s.midi_clock = b("midiClock", false);
        s.updates = b("updates", true);
        s.skip_version = text("skipVersion");
        s.shortcuts = v["shortcuts"].as_object().into_iter().flatten().filter_map(|(k, x)| Some((k.clone(), x.as_str()?.to_string()))).collect();
        s.favourites = v["favourites"].as_array().into_iter().flatten().filter_map(|x| x.as_str().map(str::to_string)).collect();
        s
    }

    pub fn save(&self) {
        let Some(f) = file() else { return };
        let v = json!({
            "strips": self.strips, "waves": self.waves, "lanesUnder": self.lanes_under, "follow": self.follow,
            "rowHeight": self.row_h, "preview": self.preview, "handles": self.handles, "info": self.info,
            "ffmpeg": self.ffmpeg, "toured": self.toured, "exportDir": self.export_dir,
            "exportFormat": self.export_format, "exportScale": self.export_scale, "exportAudio": self.export_audio, "exportEncoder": self.export_encoder, "exportEffort": self.export_effort,
            "scale": self.scale, "window": self.window, "maximized": self.maximized, "autosaveSeconds": self.autosave_seconds, "audioOut": self.audio_out,
            "guides": self.guides, "favourites": self.favourites, "metronome": self.metronome, "midiClock": self.midi_clock, "shortcuts": self.shortcuts,
            "updates": self.updates, "skipVersion": self.skip_version,
        });
        if let Some(d) = f.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        let _ = std::fs::write(f, serde_json::to_string_pretty(&v).unwrap_or_default());
    }
}

/// The interface scale one step (10%) up or down from `scale`, on a multiple of 10%, within 70% to 200%.
pub fn scale_step(scale: f32, dir: i32) -> f32 {
    let tenths = (scale * 10.0).round() as i32 + dir;
    tenths.clamp(7, 20) as f32 / 10.0
}

/// The sound outputs, listed once (asking the system for them takes a moment).
static OUTPUTS: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();

/// The Settings window: the ffmpeg path (and where the preferences live). Returns true when the ffmpeg changed.
pub fn window(ctx: &egui::Context, open: &mut bool, s: &mut Settings) -> bool {
    if !*open {
        return false;
    }
    let mut changed = false;
    let mut keep = true;
    egui::Window::new("Settings").open(&mut keep).collapsible(false).default_width(460.0).show(ctx, |ui| {
        egui::Grid::new("settings").num_columns(2).show(ui, |ui| {
            ui.label("Interface size").on_hover_text("How big the whole interface draws (Ctrl + and Ctrl - change it too; Ctrl+0 is 100%)");
            ui.horizontal(|ui| {
                // Steps, not a slider: a slider would move from under the pointer as the interface resized.
                let pct = (s.scale * 100.0).round();
                if ui.add_enabled(pct > 70.0, egui::Button::new("−").small()).clicked() {
                    ui.ctx().set_zoom_factor(scale_step(s.scale, -1));
                }
                ui.label(format!("{pct:.0}%"));
                if ui.add_enabled(pct < 200.0, egui::Button::new("+").small()).clicked() {
                    ui.ctx().set_zoom_factor(scale_step(s.scale, 1));
                }
                if ui.add_enabled(pct != 100.0, egui::Button::new("100%").small()).clicked() {
                    ui.ctx().set_zoom_factor(1.0);
                }
            });
            ui.end_row();
            ui.label("Sound output").on_hover_text("Where playback is heard (the next time it starts)");
            let outs = OUTPUTS.get_or_init(audio::clock::outputs);
            egui::ComboBox::from_id_salt("audio-out").selected_text(if s.audio_out.is_empty() { "the system's default" } else { s.audio_out.as_str() }).width(260.0).show_ui(ui, |ui| {
                ui.selectable_value(&mut s.audio_out, String::new(), "the system's default");
                for o in outs {
                    ui.selectable_value(&mut s.audio_out, o.clone(), o);
                }
            });
            ui.end_row();
            ui.label("Autosave every").on_hover_text("How often unsaved work is written to a snapshot that is offered back after a crash");
            ui.add(egui::Slider::new(&mut s.autosave_seconds, 10.0..=600.0).step_by(5.0).suffix(" s").logarithmic(true));
            ui.end_row();
            ui.label("Updates").on_hover_text("Help > Check for updates… asks at any time");
            ui.checkbox(&mut s.updates, "Check by itself").on_hover_text("At launch and once a day. It sends this version, the system and the processor, nothing else.");
            ui.end_row();
        });
        ui.separator();
        ui.label(RichText::new("ffmpeg (optional): opens files FilmCraft can't decode (old codecs, AVI, WMV) through a ProRes proxy. Never bundled; any ffmpeg that writes ProRes or DNxHD works.").small());
        ui.horizontal(|ui| {
            let r = ui.add(egui::TextEdit::singleline(&mut s.ffmpeg).hint_text("ffmpeg on the PATH").desired_width(300.0));
            if r.lost_focus() {
                changed = true;
            }
            if ui.button("Choose…").clicked() {
                if let Some(p) = rfd::FileDialog::new().pick_file() {
                    s.ffmpeg = p.to_string_lossy().into_owned();
                    changed = true;
                }
            }
        });
        let found = media::proxy::ffmpeg().map(|(c, _)| format!("Using {c}")).unwrap_or_else(|| "No usable ffmpeg found.".into());
        ui.label(RichText::new(found).small());
        ui.separator();
        ui.label(RichText::new(match file() {
            Some(f) => format!("View preferences (strips, waves, lanes, follow, track height, preview size, handles, info view) are remembered in {}.", f.display()),
            None => "Preferences aren't kept in this session (a test run).".into(),
        }).small());
        if ui.button("Show the walkthrough again").clicked() {
            s.toured = false;
            changed = true;
        }
    });
    if !keep {
        *open = false;
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_come_back_as_saved_and_bad_ones_fall_back() {
        let f = std::env::temp_dir().join(format!("settings-{}.json", std::process::id()));
        // One test owns the variable (tests run in threads).
        unsafe { std::env::set_var("MOSHPIT_SETTINGS_FILE", &f) };
        let mut s = Settings::defaults();
        (s.scale, s.window, s.maximized, s.autosave_seconds) = (1.3, [1700.0, 1000.0], true, 120.0);
        s.audio_out = "Speakers".into();
        (s.guides, s.favourites) = ("thirds".into(), vec!["rgb".into(), "pixelsort".into()]);
        (s.metronome, s.midi_clock) = (true, true);
        (s.updates, s.skip_version) = (false, "0.0.2".into());
        s.shortcuts = [("split".to_string(), "C".to_string()), ("marker".to_string(), String::new())].into();
        (s.export_format, s.export_scale, s.export_effort) = ("ProRes".into(), 0.5, "best".into());
        s.save();
        assert_eq!(Settings::load(), s);
        // Out of range or the wrong kind: the defaults, and the rest still read.
        std::fs::write(&f, r#"{"scale": 40, "window": [10, 10], "autosaveSeconds": 0, "exportScale": -1, "audioOut": 5, "follow": false}"#).unwrap();
        let got = Settings::load();
        let d = Settings::defaults();
        assert_eq!((got.scale, got.window, got.autosave_seconds, got.export_scale, got.audio_out.as_str()), (d.scale, d.window, d.autosave_seconds, d.export_scale, ""));
        assert!(!got.follow);
        let _ = std::fs::remove_file(&f);
        unsafe { std::env::remove_var("MOSHPIT_SETTINGS_FILE") };
    }

    #[test]
    fn the_interface_scale_steps_by_tenths_within_its_range() {
        assert_eq!(scale_step(1.0, 1), 1.1);
        assert_eq!(scale_step(1.0, -1), 0.9);
        // From an odd scale (Ctrl + / Ctrl - leave any) to the next tenth.
        assert_eq!(scale_step(1.26, 1), 1.4);
        assert_eq!(scale_step(0.7, -1), 0.7);
        assert_eq!(scale_step(2.0, 1), 2.0);
    }
}
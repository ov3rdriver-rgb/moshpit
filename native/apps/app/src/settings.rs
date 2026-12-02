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
        Settings { strips: true, waves: true, lanes_under: true, follow: true, row_h: 0.0, preview: None, handles: false, info: false, ffmpeg: String::new(), toured: false, export_dir: String::new(), export_format: String::new(), export_scale: 1.0, export_audio: String::new(), export_encoder: String::new() }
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
        s
    }

    pub fn save(&self) {
        let Some(f) = file() else { return };
        let v = json!({
            "strips": self.strips, "waves": self.waves, "lanesUnder": self.lanes_under, "follow": self.follow,
            "rowHeight": self.row_h, "preview": self.preview, "handles": self.handles, "info": self.info,
            "ffmpeg": self.ffmpeg, "toured": self.toured, "exportDir": self.export_dir,
            "exportFormat": self.export_format, "exportScale": self.export_scale, "exportAudio": self.export_audio, "exportEncoder": self.export_encoder,
        });
        if let Some(d) = f.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        let _ = std::fs::write(f, serde_json::to_string_pretty(&v).unwrap_or_default());
    }
}

/// The Settings window: the ffmpeg path (and where the preferences live). Returns true when the ffmpeg changed.
pub fn window(ctx: &egui::Context, open: &mut bool, s: &mut Settings) -> bool {
    if !*open {
        return false;
    }
    let mut changed = false;
    let mut keep = true;
    egui::Window::new("Settings").open(&mut keep).collapsible(false).default_width(460.0).show(ctx, |ui| {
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

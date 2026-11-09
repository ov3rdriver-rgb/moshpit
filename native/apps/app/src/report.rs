//! Help > Report a bug (the Electron app's): a folder in Documents with what's needed to look into one: a screenshot
//! of the window, the frame on the monitor, the project, the recent status messages (errors included) and the
//! versions. Nothing is sent anywhere; the folder opens so it can be attached to a message.

use crate::App;
use eframe::egui;
use serde_json::json;
use std::path::PathBuf;

/// Where reports go: Documents (or the temp folder), in a folder named for the time.
pub fn folder() -> PathBuf {
    let docs = std::env::var_os("USERPROFILE").map(|h| PathBuf::from(h).join("Documents")).filter(|d| d.is_dir()).unwrap_or_else(std::env::temp_dir);
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    docs.join(format!("moshpit-native-bug-{stamp}"))
}

impl App {
    /// Write a report into `dir` (made if needed); `open` shows it in Explorer. Returns the folder.
    pub(crate) fn report_bug(&mut self, ctx: &egui::Context, dir: PathBuf, open: bool) -> Result<PathBuf, String> {
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let d = self.ctl.doc();
        let project = d.project.clone();
        let comp = d.comp().clone();
        let frame = d.frame();
        drop(d);
        control::save_project(&project, &dir.join("project.mosh"))?;
        if let Some(f) = self.monitor.last_frame() {
            engine::io::save_png(dir.join("frame.png"), f)?;
        }
        let log = self.status_log.iter().map(|l| format!("{l}\n")).collect::<String>();
        std::fs::write(dir.join("messages.txt"), log).map_err(|e| e.to_string())?;
        let versions = json!({
            "app": env!("CARGO_PKG_VERSION"), "os": std::env::consts::OS, "arch": std::env::consts::ARCH,
            "comp": comp["name"], "frame": frame, "cores": std::thread::available_parallelism().map_or(0, |n| n.get()),
            "ffmpeg": media::proxy::ffmpeg().map(|(c, _)| c),
            "models": vision::models_dir().map(|d| d.to_string_lossy().into_owned()),
        });
        std::fs::write(dir.join("versions.json"), serde_json::to_string_pretty(&versions).unwrap_or_default()).map_err(|e| e.to_string())?;
        let out = dir.join("window.png");
        ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::ScreenshotCallback::new(move |image| {
            let [w, h] = image.size;
            let data: Vec<u8> = image.pixels.iter().flat_map(|c| c.to_array()).collect();
            let _ = engine::io::save_png(&out, &engine::Frame::from_data(w, h, data));
        })));
        if open {
            let _ = std::process::Command::new(if cfg!(windows) { "explorer" } else { "xdg-open" }).arg(&dir).spawn();
        }
        Ok(dir)
    }
}

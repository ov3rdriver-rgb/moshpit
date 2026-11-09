//! Drag and drop onto the timeline: bin items (media or comps) dragged from the bin, and files dropped from the
//! desktop, land on the picture track under the pointer at the frame under it (Alt inserts, pushing later clips
//! right), as the Electron timeline takes them. A bin item dropped on the rack becomes a source of its clip.

use crate::{App, Snap};
use serde_json::json;
use std::path::PathBuf;

/// What's dragged out of the bin.
#[derive(Clone, Debug)]
pub enum BinItem {
    Media(String),
    Comp(String),
}

/// Where a drop lands: a picture track and a frame, inserting or not.
#[derive(Clone, Debug)]
pub struct Spot {
    pub track: String,
    pub frame: f64,
    pub insert: bool,
}

/// An image on the clipboard, saved as a PNG in the resamples folder (pasted media lives there and is copied
/// beside the project on save, as the Electron app stores pasted image data). None when the clipboard has none.
pub fn clipboard_image() -> Result<Option<PathBuf>, String> {
    let mut cb = arboard::Clipboard::new().map_err(|e| e.to_string())?;
    let Ok(img) = cb.get_image() else { return Ok(None) };
    let f = engine::Frame::from_data(img.width, img.height, img.bytes.into_owned());
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let path = crate::resample::dir()?.join(format!("paste-{stamp:x}.png"));
    engine::io::save_png(&path, &f)?;
    Ok(Some(path))
}

impl App {
    /// Ctrl+V with no clips copied: a clipboard image into the bin (and onto the timeline at the playhead).
    pub(crate) fn paste_image(&mut self, s: &Snap) -> Result<(), String> {
        let path = clipboard_image()?.ok_or("Nothing to paste: copy clips, or an image.")?;
        let mut item = session::files::probe(&self.lib, &path.to_string_lossy())?;
        item["origin"] = json!("paste");
        item["name"] = json!("Pasted image");
        let key = format!("paste:{}", path.display());
        let media = self.ctl.doc().run_merged("media.add", &json!({ "item": item }), &key)?;
        let snap = Snap { project: self.ctl.doc().project.clone(), ..s.clone() };
        let r = self.place_at(media.as_str().unwrap_or(""), &snap, Some(&key), None, s.frame.round(), false);
        self.ctl.doc().end_merge();
        r.map(|_| self.status = "Pasted the image into the bin and onto the timeline.".into())
    }

    /// Put a bin item on a track at a frame.
    pub(crate) fn drop_item(&mut self, s: &Snap, item: BinItem, spot: Spot) -> Result<(), String> {
        match item {
            BinItem::Media(m) => self.place_at(&m, s, None, Some(json!(spot.track)), spot.frame.max(0.0).round(), spot.insert),
            BinItem::Comp(c) => {
                let mut d = self.ctl.doc();
                let k = d.run("clip.add", &json!({ "track": spot.track, "start": spot.frame.max(0.0).round(), "sources": [{ "comp": c }] }))?;
                d.selected = k.as_str().map(str::to_string);
                Ok(())
            }
        }
    }

    /// Files dropped on the timeline: imported, then placed one after another from the frame.
    pub(crate) fn drop_files(&mut self, s: &Snap, paths: Vec<PathBuf>, spot: Spot) {
        let mut at = spot.frame.max(0.0).round();
        let fps = s.comp["fps"].as_f64().unwrap_or(30.0);
        let mut done = 0;
        let mut errors = vec![];
        for p in paths {
            let item = match session::files::probe(&self.lib, &p.to_string_lossy()) {
                Ok(i) => i,
                Err(e) => {
                    errors.push(e);
                    continue;
                }
            };
            let key = format!("dropfile:{}:{}", p.display(), s.rev);
            let media = match self.ctl.doc().run_merged("media.add", &json!({ "item": item }), &key) {
                Ok(m) => m.as_str().unwrap_or("").to_string(),
                Err(e) => {
                    errors.push(e);
                    continue;
                }
            };
            // The bin item now exists: place it from a fresh view of the project.
            let snap = Snap { project: self.ctl.doc().project.clone(), ..s.clone() };
            let r = self.place_at(&media, &snap, Some(&key), Some(json!(spot.track)), at, spot.insert);
            self.ctl.doc().end_merge();
            match r {
                Ok(()) => {
                    done += 1;
                    let secs = item["video"]["duration"].as_f64().or_else(|| item["audio"]["duration"].as_f64()).unwrap_or(0.0);
                    at += if secs > 0.0 { (secs * fps).round() } else { 0.0 };
                }
                Err(e) => errors.push(e),
            }
        }
        self.status = if errors.is_empty() { format!("Dropped {done} file{} on the timeline.", if done == 1 { "" } else { "s" }) } else { errors.join(" · ") };
    }
}

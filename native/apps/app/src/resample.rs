//! Resample, as the Electron app does it (controller.ts resample, exporter.ts resampleRange / consolidateSelected):
//! feed the comp's own render back into a clip's sources. **S** renders this frame to a PNG; **Resample range**
//! renders the loop region (or the whole comp) to ProRes 4444 with alpha in the export queue; **Consolidate**
//! (Ctrl+J) renders the clip's span (or the loop) and makes it the clip's only source. The media item and the
//! `resample.apply` are one undo step. The mode (add to the sources, replace them all, replace source 1) is the
//! rack's setting. Files go to `%LOCALAPPDATA%\moshpit-native\resamples` and are copied beside the project on save.

use crate::{App, Snap, wake};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::mpsc::Receiver;

/// What Resample does with the render in the clip (the Electron rack's "Resample" select).
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum Mode {
    #[default]
    Add,
    Replace,
    First,
}

impl Mode {
    pub const ALL: [Mode; 3] = [Mode::Add, Mode::Replace, Mode::First];
    pub fn id(self) -> &'static str {
        match self {
            Mode::Add => "add",
            Mode::Replace => "replace",
            Mode::First => "first",
        }
    }
    pub fn parse(s: &str) -> Option<Mode> {
        Mode::ALL.into_iter().find(|m| m.id() == s)
    }
    pub fn label(self) -> &'static str {
        match self {
            Mode::Add => "adds to sources",
            Mode::Replace => "replaces all sources",
            Mode::First => "replaces source 1",
        }
    }
}

/// A resample on its way.
pub struct Job {
    comp: String,
    clip: String,
    mode: Mode,
    seed: f64,
    out: String,
    /// The frames rendered (a range), or None for one frame.
    range: Option<(f64, f64)>,
    /// One frame renders on a thread; a range in the export queue.
    rx: Option<Receiver<Result<(), String>>>,
}

pub fn dir() -> Result<PathBuf, String> {
    let d = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir).join("moshpit-native").join("resamples");
    std::fs::create_dir_all(&d).map_err(|e| e.to_string())?;
    Ok(d)
}

fn stamp() -> u128 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos())
}

impl App {
    /// Resample this frame into a clip (default: the selected clip, else the top clip under the playhead).
    pub(crate) fn resample_frame(&mut self, s: &Snap, mode: Option<Mode>, clip: Option<String>) -> Result<(), String> {
        let clip = clip.or_else(|| crate::variations::target_clip(s)).ok_or("Select a clip to resample into.")?;
        let comp = s.comp["id"].as_str().unwrap_or("").to_string();
        let seed = s.comp["seed"].as_f64().unwrap_or(0.0);
        let long = s.comp["longSide"].as_f64().unwrap_or(1024.0).min(control::MAX_EXPORT);
        let out = dir()?.join(format!("resample-{seed}-{:x}.png", stamp())).to_string_lossy().into_owned();
        let project = crate::project_of(&s.project)?;
        let (tx, rx) = std::sync::mpsc::channel();
        let (ctl, o, ctx, c, frame) = (self.ctl.clone(), out.clone(), self.ctx.clone(), comp.clone(), s.frame);
        std::thread::spawn(move || {
            let r = ctl.render(&project, &c, frame, long).and_then(|img| engine::io::save_png(&o, &img));
            let _ = tx.send(r);
            wake(&ctx);
        });
        self.status = "Resampling…".into();
        self.resampling.push(Job { comp, clip, mode: mode.unwrap_or(self.resample_mode), seed, out, range: None, rx: Some(rx) });
        Ok(())
    }

    /// Resample a range (default: the loop region, else the whole comp) into the target clip, through the export
    /// queue. `clip` names the clip (else the target clip).
    pub(crate) fn resample_range(&mut self, s: &Snap, range: Option<(f64, f64)>, mode: Option<Mode>, clip: Option<String>) -> Result<(), String> {
        let frames = s.comp["frames"].as_f64().unwrap_or(1.0);
        if frames <= 1.0 {
            return Err("Resampling a range needs a comp longer than one frame.".into());
        }
        let clip = clip.or_else(|| crate::variations::target_clip(s)).ok_or("Select a clip to resample into.")?;
        let (from, to) = range.unwrap_or_else(|| s.play_range());
        let (from, to) = (from.max(0.0).floor(), to.min(frames).ceil());
        if to <= from {
            return Err("Nothing to resample: the range is empty.".into());
        }
        let comp = s.comp["id"].as_str().unwrap_or("").to_string();
        let seed = s.comp["seed"].as_f64().unwrap_or(0.0);
        let out = dir()?.join(format!("resample-{seed}-{from}-{to}-{:x}.mov", stamp())).to_string_lossy().into_owned();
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
            only_track: None,
            gpu: true,
            fps: None,
        };
        self.exports.add(job, crate::project_of(&s.project)?, self.lib.clone(), &self.ctx);
        self.status = format!("Resampling {} frames into a new source…", to - from);
        self.resampling.push(Job { comp, clip, mode: mode.unwrap_or(self.resample_mode), seed, out, range: Some((from, to)), rx: None });
        Ok(())
    }

    /// Consolidate (Ctrl+J, Ableton's): the clip's span (the loop, if one is set) rendered into a new video that
    /// becomes the clip's only source, so the look is baked and the chain can start again.
    pub(crate) fn consolidate(&mut self, s: &Snap, clip: Option<String>) -> Result<(), String> {
        let clip = clip.or_else(|| crate::variations::target_clip(s)).ok_or("Select a clip to consolidate.")?;
        let k = s.comp["tracks"].as_array().into_iter().flatten().find_map(|t| t["clips"].as_array()?.iter().find(|k| k["id"] == clip.as_str())).ok_or("Select a picture clip to consolidate.")?;
        let start = k["start"].as_f64().unwrap_or(0.0);
        let range = s.loop_range.filter(|(a, b)| b > a).unwrap_or((start, start + k["length"].as_f64().unwrap_or(1.0)));
        self.resample_range(s, Some(range), Some(Mode::Replace), Some(clip))
    }

    /// Resamples whose render finished: the media item and the resample into the clip, one undo step.
    pub(crate) fn poll_resamples(&mut self) {
        let mut i = 0;
        while i < self.resampling.len() {
            let j = &self.resampling[i];
            let outcome = match &j.rx {
                Some(rx) => match rx.try_recv() {
                    Ok(r) => Some(r),
                    Err(std::sync::mpsc::TryRecvError::Empty) => None,
                    Err(_) => Some(Err("the render stopped".into())),
                },
                None => self.exports.outcome(&j.out),
            };
            let Some(r) = outcome else {
                i += 1;
                continue;
            };
            let j = self.resampling.remove(i);
            let done = r.and_then(|_| {
                let mut item = session::files::probe(&self.lib, &j.out)?;
                item["origin"] = json!("resample");
                match j.range {
                    Some((from, to)) => {
                        item["name"] = json!(format!("resample-{}-{from}-{to}", j.seed));
                        item["resample"] = json!({ "comp": j.comp, "from": from, "to": to, "seed": j.seed });
                    }
                    None => item["name"] = json!(format!("resample-{}", j.seed)),
                }
                let key = format!("resample:{}", j.out);
                let mut d = self.ctl.doc();
                let media = d.run_merged("media.add", &json!({ "item": item }), &key)?;
                let r = d.run_merged("resample.apply", &json!({ "clip": j.clip, "media": media, "mode": j.mode.id() }), &key);
                d.end_merge();
                r.map(|_| ())
            });
            self.status = match done {
                Ok(()) => match j.mode {
                    Mode::Add => "Added the render as a source.".into(),
                    Mode::First => "The render replaced source 1.".into(),
                    Mode::Replace => "The render is now the clip's only source.".into(),
                },
                Err(e) => format!("Resample failed: {e}"),
            };
        }
    }
}

/// The rack's Resample select (shown for mosh clips, as Electron's).
pub fn mode_select(ui: &mut eframe::egui::Ui, mode: &mut Mode) {
    eframe::egui::ComboBox::from_id_salt("resample-mode").selected_text(mode.label()).show_ui(ui, |ui| {
        for m in Mode::ALL {
            ui.selectable_value(mode, m, m.label());
        }
    });
}

/// A media item's resample record, for the bin: "frames 0-48 of seed 4417".
pub fn describe(m: &Value) -> Option<String> {
    let r = m.get("resample")?;
    let n = |k: &str| r[k].as_f64().unwrap_or(0.0);
    Some(format!("frames {}–{} at seed {}", n("from"), n("to"), n("seed")))
}

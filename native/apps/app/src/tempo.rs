//! The comp's tempo (the Electron app's TempoControls and detectTempo): BPM, tap tempo, detection from an audio
//! clip's analysis, the seconds to the first downbeat and the beats per bar, for the beat grid, snapping, beat and
//! bar seed modes, triggers and curve presets.

use crate::{Action, Snap};
// Tap tempo is the command layer's port of timing.ts tapTempo (times in ms).
use eframe::egui;
use media::Library;
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};

/// The comp-time offset of the first downbeat from a clip's analysis: the clip's first beat folded into one beat
/// period, and a beat just before zero (analysis jitter) taken as zero.
pub fn comp_offset(bpm: f64, analysed_offset: f64, clip_start_seconds: f64, clip_in: f64) -> f64 {
    fold_offset(60.0 / bpm, analysed_offset, clip_start_seconds, clip_in)
}

/// The same folded into one bar (eats beats): the first downbeat's place, so the bar lines match the song's.
pub fn bar_offset(bpm: f64, beats: f64, downbeat: f64, clip_start_seconds: f64, clip_in: f64) -> f64 {
    fold_offset(60.0 / bpm * beats.max(1.0), downbeat, clip_start_seconds, clip_in)
}

fn fold_offset(period: f64, analysed_offset: f64, clip_start_seconds: f64, clip_in: f64) -> f64 {
    let first = clip_start_seconds + (analysed_offset - clip_in);
    let mut o = first.rem_euclid(period);
    if period - o < 0.05 {
        o = 0.0;
    }
    (o * 1000.0).round() / 1000.0
}

/// A detection on its way: the analysis runs off the UI thread (decoding a long file takes a moment the first
/// time; after that it's read from the cache).
pub struct Detect {
    rx: Receiver<Result<(Value, String), String>>,
}

/// Start detecting the tempo from the selected audio clip, or the first unmuted one.
pub fn detect(s: &Snap, lib: &Arc<Library>, ctx: &egui::Context) -> Result<Detect, String> {
    let fps = s.comp["fps"].as_f64().unwrap_or(30.0);
    let clips: Vec<&Value> = s.comp["audio"].as_array().into_iter().flatten().filter(|t| t["mute"] != true).flat_map(|t| t["clips"].as_array().into_iter().flatten()).collect();
    let clip = clips.iter().find(|k| s.selected.as_deref().is_some_and(|sel| k["id"] == sel)).or(clips.first()).copied().ok_or("Add some audio first: tempo is detected from an audio clip.")?;
    let m = clip["media"].as_str().and_then(|id| s.media(id)).ok_or("That audio clip's media is gone.")?;
    detect_media(m, clip["start"].as_f64().unwrap_or(0.0) / fps, clip["in"].as_f64().unwrap_or(0.0), lib, ctx)
}

/// Start detecting the tempo of a media item (from the bin): the offset as if a clip of it started at `start`
/// seconds from `clip_in` seconds into it.
pub fn detect_media(m: &Value, start: f64, clip_in: f64, lib: &Arc<Library>, ctx: &egui::Context) -> Result<Detect, String> {
    let path = m["path"].as_str().ok_or("That audio has no file.")?.to_string();
    let hash = m["hash"].as_str().unwrap_or("").to_string();
    let name = m["name"].as_str().unwrap_or("the audio").to_string();
    let (tx, rx) = channel();
    let (lib, ctx) = (lib.clone(), ctx.clone());
    std::thread::spawn(move || {
        let r = audio::cache::analysis_for(&lib, &path, &hash).map(|a| {
            let bpm = a.tempo.bpm;
            // The first detected downbeat sets bar 1 (analyses before downbeats: the first beat).
            let offset = match a.downbeats.first() {
                Some(d) => bar_offset(bpm, 4.0, *d, start, clip_in),
                None => comp_offset(bpm, a.tempo.offset, start, clip_in),
            };
            let mut msg = format!("Tempo {bpm} BPM, bar 1 on the downbeat");
            if let Some(k) = &a.key {
                msg += &format!(", key {}", k.name);
            }
            msg += &format!(" from {name}");
            if a.tempo.confidence < 0.3 {
                msg += " (tempo low confidence: check it by ear, or tap)";
            }
            if a.key.as_ref().is_some_and(|k| k.confidence < 0.05) {
                msg += " (key uncertain)";
            }
            (json!({ "bpm": bpm, "offset": offset }), msg)
        });
        let _ = tx.send(r);
        ctx.request_repaint();
    });
    Ok(Detect { rx })
}

impl Detect {
    /// The tempo.set arguments and a status line, once the analysis is done.
    pub fn poll(&self) -> Option<Result<(Value, String), String>> {
        match self.rx.try_recv() {
            Ok(r) => Some(r),
            Err(std::sync::mpsc::TryRecvError::Empty) => None,
            Err(_) => Some(Err("Tempo detection stopped.".into())),
        }
    }
}

/// The tempo controls, in the timeline's toolbar. `taps` keeps the tap times (seconds) between frames.
pub fn controls(ui: &mut egui::Ui, s: &Snap, taps: &mut Vec<f64>, detecting: bool, actions: &mut Vec<Action>) {
    let t = &s.project["tempo"];
    let mut bpm = t["bpm"].as_f64().unwrap_or(120.0);
    let r = ui.add(egui::DragValue::new(&mut bpm).range(20.0..=400.0).speed(0.1).max_decimals(2).suffix(" bpm")).on_hover_text("Tempo in beats per minute, for the beat grid, snapping, beat and bar seeds, triggers and curve presets (drag or type)");
    if r.changed() {
        actions.push(Action::Merged("tempo.set".into(), json!({ "bpm": bpm }), "tempo bpm".into()));
    }
    if r.drag_stopped() || r.lost_focus() {
        actions.push(Action::EndMerge);
    }
    // Half or double time, as DJ apps have (a detected tempo can be either reading of the same song).
    for (label, k, tip) in [("÷2", 0.5, "Half the tempo (half time)"), ("×2", 2.0, "Double the tempo (double time)")] {
        if ui.small_button(label).on_hover_text(tip).clicked() {
            actions.push(Action::Run("tempo.set".into(), json!({ "bpm": (bpm * k).clamp(20.0, 400.0) })));
        }
    }
    if ui.button("Tap").on_hover_text("Tap the beat (three taps or more)").clicked() {
        let now = ui.input(|i| i.time);
        taps.retain(|x| now - x < 3.0);
        taps.push(now);
        let ms: Vec<f64> = taps.iter().map(|t| t * 1000.0).collect();
        if let Some(b) = commands::timing::tap_tempo(&ms) {
            actions.push(Action::Merged("tempo.set".into(), json!({ "bpm": b.clamp(20.0, 400.0) }), "tempo tap".into()));
        }
    }
    let detect = egui::Button::new(if detecting { "Detecting…" } else { "Detect" });
    if ui.add_enabled(!detecting, detect).on_hover_text("Set BPM and offset from the selected audio clip (or the first one), and show its key").clicked() {
        actions.push(Action::DetectTempo);
    }
    let mut offset = t["offset"].as_f64().unwrap_or(0.0);
    let r = ui.add(egui::DragValue::new(&mut offset).range(0.0..=f64::MAX).speed(0.005).max_decimals(3).prefix("offset ").suffix(" s")).on_hover_text("Seconds from the start to the first downbeat");
    if r.changed() {
        actions.push(Action::Merged("tempo.set".into(), json!({ "offset": offset }), "tempo offset".into()));
    }
    if r.drag_stopped() || r.lost_focus() {
        actions.push(Action::EndMerge);
    }
    let per_bar = t["beatsPerBar"].as_f64().unwrap_or(4.0) as i64;
    egui::ComboBox::from_id_salt("beats per bar").selected_text(format!("{per_bar}/4")).width(48.0).show_ui(ui, |ui| {
        for b in 2..=8 {
            if ui.selectable_label(b == per_bar, format!("{b}/4")).clicked() && b != per_bar {
                actions.push(Action::Run("tempo.set".into(), json!({ "beatsPerBar": b })));
            }
        }
    })
    .response
    .on_hover_text("Time signature: beats per bar");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_offset_folds_into_one_beat() {
        // 120 BPM (0.5 s a beat): a clip at 1.2 s whose first beat is 0.1 s in lands at 1.3 s, i.e. 0.3 s.
        assert_eq!(comp_offset(120.0, 0.1, 1.2, 0.0), 0.3);
        // Trimmed past its first beat: 0.1 - 0.3 = -0.2 → 0.3.
        assert_eq!(comp_offset(120.0, 0.1, 0.0, 0.3), 0.3);
        // Just before a beat: zero.
        assert_eq!(comp_offset(120.0, 0.48, 0.0, 0.0), 0.0);
    // A downbeat 2.3 s in at 120 BPM (bars of 2 s): bar 1 at 0.3 s.
    assert_eq!(bar_offset(120.0, 4.0, 2.3, 0.0, 0.0), 0.3);
    }
}

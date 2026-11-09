//! Editor edits from the keyboard (the Electron app's edits.ts, as on DaVinci Resolve's Edit page): F9 insert,
//! F10 overwrite, F11 replace, F12 place on top and Shift+F12 append, from the bin item clicked last; Ctrl+L links
//! or unlinks a clip's picture and sound; Ctrl+T toggles a dissolve on the selected clips' cuts.

use crate::{Action, App, Snap};
use serde_json::{Value, json};

/// The F9–F12 edits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edit {
    Insert,
    Overwrite,
    Replace,
    OnTop,
    Append,
}

/// The track edits land on: the selected track (or the selected clip's), else the top one.
fn current_track(s: &Snap) -> Option<Value> {
    s.selected_track().cloned().or_else(|| s.comp["tracks"].as_array()?.first().cloned())
}

fn picture_clips(s: &Snap) -> impl Iterator<Item = &Value> {
    s.comp["tracks"].as_array().into_iter().flatten().flat_map(|t| t["clips"].as_array().into_iter().flatten())
}

fn sound_clips(s: &Snap) -> impl Iterator<Item = &Value> {
    s.comp["audio"].as_array().into_iter().flatten().flat_map(|t| t["clips"].as_array().into_iter().flatten())
}

fn span(k: &Value) -> (f64, f64) {
    let a = k["start"].as_f64().unwrap_or(0.0);
    (a, a + k["length"].as_f64().unwrap_or(0.0))
}

/// The sound a picture clip could link to (or the picture a sound could): the same media, overlapping, the
/// nearest start first.
pub fn link_partner(s: &Snap, id: &str) -> Option<String> {
    let pic = picture_clips(s).find(|k| k["id"] == id);
    let snd = sound_clips(s).find(|k| k["id"] == id);
    let me = pic.or(snd)?;
    let media = match pic {
        Some(k) => k["sources"].as_array()?.iter().find_map(|x| x["media"].as_str())?.to_string(),
        None => me["media"].as_str()?.to_string(),
    };
    let (a, b) = span(me);
    let overlaps = |k: &Value| {
        let (c, d) = span(k);
        c < b && a < d
    };
    let unlinked = |k: &&Value| k.get("link").is_none_or(Value::is_null);
    let mut pool: Vec<&Value> = if pic.is_some() {
        sound_clips(s).filter(unlinked).filter(|k| k["media"] == media.as_str() && overlaps(k)).collect()
    } else {
        picture_clips(s).filter(unlinked).filter(|k| k["sources"].as_array().is_some_and(|xs| xs.iter().any(|x| x["media"] == media.as_str())) && overlaps(k)).collect()
    };
    pool.sort_by(|x, y| (span(x).0 - a).abs().total_cmp(&(span(y).0 - a).abs()));
    pool.first().and_then(|k| k["id"].as_str()).map(str::to_string)
}

impl App {
    /// Ctrl+L: link or unlink a clip's picture and sound (as in Premiere).
    pub(crate) fn toggle_link(&mut self, s: &Snap, id: &str) -> Result<(), String> {
        let clip = picture_clips(s).chain(sound_clips(s)).find(|k| k["id"] == id).ok_or("Select a clip first.")?;
        if clip.get("link").is_some_and(|l| !l.is_null()) {
            self.ctl.doc().run("clip.unlink", &json!({ "clip": id }))?;
            self.status = "Unlinked: picture and sound now edit on their own.".into();
            return Ok(());
        }
        let other = link_partner(s, id).ok_or("Nothing to link to: a picture links to its own sound where they overlap.")?;
        let is_picture = clip.get("sources").is_some();
        let (picture, audio) = if is_picture { (id.to_string(), other) } else { (other, id.to_string()) };
        self.ctl.doc().run("clip.link", &json!({ "clip": picture, "audio": audio }))?;
        self.status = "Linked: picture and sound move, trim, split and delete together.".into();
        Ok(())
    }

    /// Ctrl+T: a dissolve on the selected clips' cuts (as in Resolve); when every one already has a transition,
    /// they're removed. A cut needs a clip starting where the clip ends, on its track.
    pub(crate) fn toggle_transition(&mut self, s: &Snap) -> Result<(), String> {
        let sel = self.timeline.selection(s);
        if sel.is_empty() {
            return Err("Select a clip first.".into());
        }
        let mut can = vec![];
        for t in s.comp["tracks"].as_array().into_iter().flatten() {
            let clips = t["clips"].as_array().cloned().unwrap_or_default();
            for k in clips.iter().filter(|k| sel.iter().any(|x| k["id"] == x.as_str())) {
                let end = span(k).1;
                if clips.iter().any(|o| o["id"] != k["id"] && (o["start"].as_f64().unwrap_or(-1.0) - end).abs() < 0.5) {
                    can.push(k.clone());
                }
            }
        }
        if can.is_empty() {
            return Err("A transition needs a clip starting right where this one ends.".into());
        }
        let add = can.iter().any(|k| k.get("transition").is_none_or(Value::is_null));
        let key = format!("transition:{}", s.rev);
        let mut d = self.ctl.doc();
        for k in &can {
            if !add || k.get("transition").is_none_or(Value::is_null) {
                d.run_merged("clip.transition", &json!({ "clip": k["id"], "type": if add { "dissolve" } else { "none" } }), &key)?;
            }
        }
        d.end_merge();
        self.status = if add { "Dissolve into the next clip: change it in the rack under Transition.".into() } else { "Transition removed.".into() };
        Ok(())
    }

    /// Split at the playhead (Ctrl+K; Timeline.tsx splitAtPlayhead): a selected automation or sound clip alone;
    /// else the selected picture clip and every clip under the playhead on auto-selected tracks (picture and
    /// sound), one undo step; with nothing selected and no auto-select, the top clip.
    pub(crate) fn split_at_playhead(&mut self, s: &Snap) -> Result<(), String> {
        let f = s.frame;
        let inside = |k: &Value| {
            let (a, b) = span(k);
            f > a && f < b
        };
        if let Some(k) = s.selected_auto().filter(|k| inside(k)) {
            let id = self.ctl.doc().run("auto.splitClip", &json!({ "clip": k["id"], "frame": f }))?;
            self.ctl.doc().selected = id.as_str().map(str::to_string);
            return Ok(());
        }
        if let Some((_, k)) = s.selected_audio().filter(|(_, k)| inside(k)) {
            let id = self.ctl.doc().run("audio.splitClip", &json!({ "clip": k["id"], "frame": f }))?;
            self.ctl.doc().selected = id.as_str().map(str::to_string);
            return Ok(());
        }
        let selected = s.selected_clip().map(|(_, k)| k).filter(|k| inside(k));
        let live = |t: &&Value| t["autoSelect"] == true && t["locked"] != true && t.get("frozen").is_none_or(Value::is_null);
        let mut pics: Vec<Value> = selected.map(|k| k["id"].clone()).into_iter().collect();
        for t in s.comp["tracks"].as_array().into_iter().flatten().filter(live) {
            for k in t["clips"].as_array().into_iter().flatten().filter(|k| inside(k)) {
                if !pics.contains(&k["id"]) {
                    pics.push(k["id"].clone());
                }
            }
        }
        let snds: Vec<Value> = s.comp["audio"].as_array().into_iter().flatten().filter(|t| t["autoSelect"] == true).flat_map(|t| t["clips"].as_array().into_iter().flatten().filter(|k| inside(k)).map(|k| k["id"].clone())).collect();
        if pics.is_empty() && snds.is_empty() {
            let top = s.comp["tracks"].as_array().into_iter().flatten().find_map(|t| t["clips"].as_array()?.iter().find(|k| inside(k)).cloned());
            pics.push(top.ok_or("Put the playhead inside a clip to split it.")?["id"].clone());
        }
        let key = format!("split:{f}:{}", s.rev);
        let mut d = self.ctl.doc();
        let mut first = None;
        for id in &pics {
            // A linked partner splits with its clip: skip it if it went already.
            match d.run_merged("clip.split", &json!({ "clip": id, "frame": f }), &key) {
                Ok(v) => {
                    first.get_or_insert(v);
                }
                Err(e) if pics.len() == 1 => {
                    d.end_merge();
                    return Err(e);
                }
                Err(_) => {}
            }
        }
        for id in &snds {
            let _ = d.run_merged("audio.splitClip", &json!({ "clip": id, "frame": f }), &key);
        }
        d.end_merge();
        if selected.is_some()
            && let Some(n) = first.and_then(|v| v.as_str().map(str::to_string))
        {
            d.selected = Some(n);
        }
        Ok(())
    }

    /// "+ Mosh": a mosh clip over the tracks below (Classic mosh on a new track above the current one), at the
    /// loop or from the playhead to the end (Timeline.tsx addMoshClip).
    pub(crate) fn add_mosh(&mut self, s: &Snap) -> Result<(), String> {
        let idx = s.selected_track().and_then(|t| s.comp["tracks"].as_array()?.iter().position(|x| x["id"] == t["id"])).unwrap_or(0);
        let frames = s.comp["frames"].as_f64().unwrap_or(1.0);
        let (start, length) = match s.loop_range.filter(|(a, b)| b > a) {
            Some((a, b)) => (a, b - a),
            None => (s.frame.round(), (frames - s.frame.round()).max(1.0)),
        };
        let key = format!("mosh:{}", s.rev);
        let mut d = self.ctl.doc();
        let track = d.run_merged("track.add", &json!({ "comp": s.comp["id"], "index": idx, "name": "Mosh" }), &key)?;
        let clip = d.run_merged("clip.add", &json!({ "track": track, "start": start, "length": length, "sources": [{ "below": true }], "recipe": "Classic mosh" }), &key);
        d.end_merge();
        d.selected = clip?.as_str().map(str::to_string);
        self.status = "A mosh clip over the tracks below: its chain runs on what they show.".into();
        Ok(())
    }

    /// Close gap at the playhead, on the current track (the toolbar's Close gap).
    pub(crate) fn close_gap(&mut self, s: &Snap) -> Result<(), String> {
        let t = current_track(s).ok_or("Add a track first.")?;
        self.ctl.doc().run("gap.close", &json!({ "track": t["id"], "frame": s.frame.round() }))?;
        Ok(())
    }

    /// F9–F12 with the bin item clicked last.
    pub(crate) fn bin_edit(&mut self, s: &Snap, edit: Edit) -> Result<(), String> {
        let media = self.bin_sel.clone().filter(|m| s.media(m).is_some()).ok_or("Click an item in the bin first, then use F9–F12.")?;
        let track = current_track(s).ok_or("Add a track first.")?;
        let tid = track["id"].clone();
        let at = s.frame.round();
        match edit {
            Edit::Insert | Edit::Overwrite => self.place_at(&media, s, None, Some(tid), at, edit == Edit::Insert),
            Edit::Replace => {
                let k = track["clips"].as_array().into_iter().flatten().find(|k| {
                    let (a, b) = span(k);
                    s.frame >= a && s.frame < b
                });
                let k = k.ok_or("Put the playhead over a clip on the current track to replace it.")?;
                self.ctl.doc().run("clip.replace", &json!({ "clip": k["id"], "source": { "media": media } }))?;
                Ok(())
            }
            Edit::OnTop => {
                // On a new track above the current one, one undo step.
                let index = s.comp["tracks"].as_array().and_then(|ts| ts.iter().position(|t| t["id"] == tid)).unwrap_or(0);
                let key = format!("ontop:{}", s.rev);
                let new = self.ctl.doc().run_merged("track.add", &json!({ "comp": s.comp["id"], "index": index }), &key)?;
                let r = self.place_at(&media, s, Some(&key), Some(new), at, false);
                self.ctl.doc().end_merge();
                r
            }
            Edit::Append => {
                let end = track["clips"].as_array().into_iter().flatten().map(|k| span(k).1).fold(0.0, f64::max);
                self.place_at(&media, s, None, Some(tid), end, false)?;
                self.ctl.doc().set_playhead(end, false);
                Ok(())
            }
        }
    }
}

/// The F-keys pressed this frame.
pub fn keys(i: &eframe::egui::InputState, actions: &mut Vec<Action>) {
    use eframe::egui::Key;
    let edit = if i.key_pressed(Key::F9) {
        Some(Edit::Insert)
    } else if i.key_pressed(Key::F10) {
        Some(Edit::Overwrite)
    } else if i.key_pressed(Key::F11) {
        Some(Edit::Replace)
    } else if i.key_pressed(Key::F12) {
        Some(if i.modifiers.shift { Edit::Append } else { Edit::OnTop })
    } else {
        None
    };
    if let Some(e) = edit {
        actions.push(Action::BinEdit(e));
    }
}

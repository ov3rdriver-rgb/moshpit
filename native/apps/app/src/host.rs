//! The app's own control-API methods, answered on the UI thread: `app.screenshot {out}` writes the window as a
//! PNG, `app.select {clip}` selects a clip (null clears), `app.view {mixer?, nodes?}` shows the mixer or the lanes, the node editor or the monitor, `app.control {event}` handles a MIDI or OSC message as if it arrived (live::Event::from_json), `app.learn {target}` starts MIDI / OSC learn (null stops), `app.live {camera?, output?, spout?}` adds a camera to the bin, opens / closes the output window or starts / stops Spout output, and answers the Live state before the change (`{output, spout: {name, frames, dropped, width, height, error} | null, senders}`), `app.variations {}` opens the variations grid, `app.freeze {track, flatten?}` freezes, thaws or refreezes a track as its F does (the render runs in the export queue) or flattens it, `app.input {events, shift?, alt?, command?}` feeds keys, copy / paste and pointer presses and moves to the next frame (see `event`), with those modifiers held, and answers the timeline's layout (`{timeline: {laneLeft, ppf, scroll, ruler, clips: {id: [x0, y0, x1, y1]}, tool, selection}}`), `app.still {out, size?}` renders this frame as a PNG with alpha (File > Export this frame; on a thread, the status line says when), `app.mosh {clip, next?}` codec moshes a clip as its right-click menu does (the render runs on a thread; the status line follows it), `app.comp {open?, new?, duplicate?, nest?}` opens a comp, makes a new one or a duplicate of this one (and opens it), or nests one on the timeline at the playhead, `app.pick {effect, key, u, v, color?}` picks an effect's colour (or its anchor, x and y) from the monitor at (u, v) as the rack's Pick and a click do, `app.generator {type}` adds a solid, gradient or text generator as the bin's buttons do, `app.import {paths}` imports files into the bin as the Import dialog does (the status line says what failed), `app.loop {in, out}` sets the loop region (frames, out exclusive; `{}` clears it), `app.recover {recover?}` answers the snapshots waiting to be recovered (`[{name, path, time}]`, newest first) and, with `recover`, recovers the newest (true) or discards it (false). Scripts and e2e tests use them to see and steer the UI.

use crate::Action;
use control::Control;
use eframe::egui;
use serde_json::{Value, json};
use std::sync::Mutex;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

pub type Reply = Sender<Result<Value, String>>;

struct Req {
    method: String,
    params: Value,
    reply: Reply,
}

pub struct Host {
    tx: Mutex<Sender<Req>>,
}

pub struct Inbox {
    rx: Receiver<Req>,
}

pub fn pair() -> (Host, Inbox) {
    let (tx, rx) = channel();
    (Host { tx: Mutex::new(tx) }, Inbox { rx })
}

const METHODS: [&str; 31] = ["app.update", "app.keys", "app.file", "app.history", "app.motion", "app.look", "app.screenshot", "app.focus", "app.report", "app.relink", "app.resample", "app.media", "app.do", "app.project", "app.preset", "app.still", "app.generator", "app.pick", "app.input", "app.comp", "app.mosh", "app.import", "app.loop", "app.recover", "app.select", "app.view", "app.control", "app.learn", "app.live", "app.variations", "app.freeze"];

impl control::Host for Host {
    fn call(&self, method: &str, params: &Value) -> Option<Result<Value, String>> {
        if !METHODS.contains(&method) {
            return None;
        }
        let (reply, wait) = channel();
        let req = Req { method: method.into(), params: params.clone(), reply };
        if self.tx.lock().ok()?.send(req).is_err() {
            return Some(Err("The window is closed.".into()));
        }
        Some(wait.recv_timeout(Duration::from_secs(20)).unwrap_or_else(|_| Err(format!("{method} timed out."))))
    }
    fn methods(&self) -> Vec<String> {
        METHODS.iter().map(|m| m.to_string()).collect()
    }
}

/// Modifiers held: `{shift, alt, command}`.
fn modifiers(v: &Value) -> egui::Modifiers {
    egui::Modifiers { shift: v["shift"] == true, alt: v["alt"] == true, ctrl: v["command"] == true, command: v["command"] == true, mac_cmd: false }
}

/// One input event for app.input: `{key, shift?, alt?, command?}` (pressed and released), `{copy: true}`,
/// `{paste: text}`, `{text}` (typed), `{wheel: [dx, dy]}` (points), or the pointer (`button: "secondary"` for the right one): `{move: [x, y]}`, `{down: [x, y]}`, `{up: [x, y]}` (points, primary button).
fn event(v: &Value) -> Result<Vec<egui::Event>, String> {
    let m = modifiers(v);
    let pos = |k: &str| v[k].as_array().and_then(|a| Some(egui::pos2(a.first()?.as_f64()? as f32, a.get(1)?.as_f64()? as f32)));
    if let Some(name) = v["key"].as_str() {
        let key = egui::Key::from_name(name).ok_or_else(|| format!("app.input: no key {name}."))?;
        return Ok([true, false].into_iter().map(|pressed| egui::Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: m }).collect());
    }
    if v["copy"] == true {
        return Ok(vec![egui::Event::Copy]);
    }
    if v["cut"] == true {
        return Ok(vec![egui::Event::Cut]);
    }
    if let Some(p) = pos("wheel") {
        return Ok(vec![egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: p.to_vec2(), phase: egui::TouchPhase::Move, source: egui::MouseWheelSource::Unknown, modifiers: m }]);
    }
    if let Some(t) = v["text"].as_str() {
        return Ok(vec![egui::Event::Text(t.to_string())]);
    }
    if let Some(t) = v["paste"].as_str() {
        return Ok(vec![egui::Event::Paste(t.to_string())]);
    }
    if let Some(p) = pos("move") {
        return Ok(vec![egui::Event::PointerMoved(p)]);
    }
    for (k, pressed) in [("down", true), ("up", false)] {
        if let Some(p) = pos(k) {
            let button = if v["button"] == "secondary" { egui::PointerButton::Secondary } else { egui::PointerButton::Primary };
            return Ok(vec![egui::Event::PointerMoved(p), egui::Event::PointerButton { pos: p, button, pressed, modifiers: m }]);
        }
    }
    Err(format!("app.input: not an event: {v}"))
}

impl Inbox {
    /// Answer what the API asked since the last frame.
    pub fn serve(&mut self, ctx: &egui::Context, ctl: &Control, actions: &mut Vec<Action>, perform: &crate::perform::Perform, recover: &[Value], geometry: &Value) {
        while let Ok(r) = self.rx.try_recv() {
            match r.method.as_str() {
                "app.select" => {
                    // {clip}: the selection (a clip or track id); {bin}: the bin item F9–F12 use.
                    if let Some(b) = r.params.get("bin") {
                        actions.push(Action::BinSelect(b.as_str().map(str::to_string)));
                    } else {
                        ctl.doc().selected = r.params.get("clip").and_then(Value::as_str).map(str::to_string);
                    }
                    let _ = r.reply.send(Ok(Value::Null));
                }
                "app.preset" => {
                    // {save: path} writes the selected clip's v1 preset; {load: path, clip?} loads one into a clip.
                    let d = ctl.doc();
                    let clip = r.params["clip"].as_str().map(str::to_string).or_else(|| d.selected.clone());
                    let comp = d.comp().clone();
                    drop(d);
                    let found = clip.as_deref().and_then(|c| comp["tracks"].as_array()?.iter().find_map(|t| t["clips"].as_array()?.iter().find(|k| k["id"] == c)).cloned());
                    let out = if let Some(path) = r.params["save"].as_str() {
                        match &found {
                            Some(k) => {
                                crate::presets::of_clip(&comp, k).and_then(|p| std::fs::write(path, serde_json::to_string_pretty(&p).unwrap_or_default()).map_err(|e| e.to_string())).map(|_| Value::Null)
                            }
                            None => Err("app.preset save needs a selected (or named) clip.".into()),
                        }
                    } else if let Some(path) = r.params["load"].as_str() {
                        match clip {
                            Some(c) => {
                                actions.extend(crate::presets::load_file(&c, std::path::Path::new(path)));
                                Ok(Value::Null)
                            }
                            None => Err("app.preset load needs a selected (or named) clip.".into()),
                        }
                    } else if let Some(name) = r.params["keep"].as_str() {
                        // The library: {keep: name} keeps the clip's preset, {use: name} loads one, {library: true} lists.
                        match (&found, crate::presets::library_dir()) {
                            (Some(k), Some(dir)) => crate::presets::keep_in(&dir, name, &comp, k).map(|p| json!({ "path": p })),
                            (None, _) => Err("app.preset keep needs a selected (or named) clip.".into()),
                            (_, None) => Err("The preset library is off (set MOSHPIT_PRESETS_DIR).".into()),
                        }
                    } else if let Some(name) = r.params["use"].as_str() {
                        match (clip, crate::presets::library().into_iter().find(|(n, _)| n == name)) {
                            (Some(c), Some((_, path))) => {
                                actions.extend(crate::presets::load_file(&c, &path));
                                Ok(Value::Null)
                            }
                            (None, _) => Err("app.preset use needs a selected (or named) clip.".into()),
                            (_, None) => Err(format!("No preset named {name} in the library.")),
                        }
                    } else if r.params["library"] == true {
                        Ok(json!(crate::presets::library().into_iter().map(|(n, _)| n).collect::<Vec<_>>()))
                    } else {
                        Err("app.preset takes save or load (a path), keep or use (a library name), or library.".into())
                    };
                    let _ = r.reply.send(out);
                }
                "app.relink" => {
                    // {media, path}: one missing item to a file; {folder}: every missing item found by name in it.
                    let p = &r.params;
                    let a = match (p["media"].as_str(), p["path"].as_str(), p["folder"].as_str()) {
                        (Some(m), Some(f), _) => Some(Action::Relink(Some(m.to_string()), std::path::PathBuf::from(f))),
                        (_, _, Some(dir)) => Some(Action::Relink(None, std::path::PathBuf::from(dir))),
                        _ => None,
                    };
                    match a {
                        Some(a) => {
                            actions.push(a);
                            let _ = r.reply.send(Ok(Value::Null));
                        }
                        None => {
                            let _ = r.reply.send(Err("app.relink takes {media, path} or {folder}.".into()));
                        }
                    }
                }
                "app.report" => {
                    // {out}: write a bug report (as Help > Report a bug) into that folder, without opening it.
                    match r.params["out"].as_str() {
                        Some(o) => {
                            actions.push(Action::Report(std::path::PathBuf::from(o)));
                            let _ = r.reply.send(Ok(Value::Null));
                        }
                        None => {
                            let _ = r.reply.send(Err("app.report needs out (a folder).".into()));
                        }
                    }
                }
                "app.focus" => {
                    // A second launch: this window comes forward, opening its project if it named one.
                    actions.push(Action::Focus(r.params["path"].as_str().map(std::path::PathBuf::from)));
                    let _ = r.reply.send(Ok(Value::Null));
                }
                "app.project" => {
                    // The whole project as the document holds it (state is a summary).
                    let _ = r.reply.send(Ok(ctl.doc().project.clone()));
                }
                "app.do" => {
                    // The timeline's buttons and keys: {action: split | closeGap | addMosh | transition | link
                    // {clip} | group {tracks} | edit {edit: insert|overwrite|replace|ontop|append}}.
                    let p = &r.params;
                    let a = match p["action"].as_str().unwrap_or("") {
                        "split" => Some(Action::Split),
                        "binFolder" => Some(Action::BinFolder(p["folder"].as_str().map(str::to_string))),
                        "closeGap" => Some(Action::CloseGap),
                        "addMosh" => Some(Action::AddMosh),
                        "detectTempo" => Some(Action::DetectTempo),
                        "transition" => Some(Action::ToggleTransition),
                        "link" => p["clip"].as_str().map(|c| Action::ToggleLink(c.to_string())),
                        "group" => p["tracks"].as_array().map(|t| Action::GroupTracks(t.iter().filter_map(Value::as_str).map(str::to_string).collect())),
                        "edit" => match p["edit"].as_str() {
                            Some("insert") => Some(Action::BinEdit(crate::edits::Edit::Insert)),
                            Some("overwrite") => Some(Action::BinEdit(crate::edits::Edit::Overwrite)),
                            Some("replace") => Some(Action::BinEdit(crate::edits::Edit::Replace)),
                            Some("ontop") => Some(Action::BinEdit(crate::edits::Edit::OnTop)),
                            Some("append") => Some(Action::BinEdit(crate::edits::Edit::Append)),
                            _ => None,
                        },
                        _ => None,
                    };
                    match a {
                        Some(a) => {
                            actions.push(a);
                            let _ = r.reply.send(Ok(Value::Null));
                        }
                        None => {
                            let _ = r.reply.send(Err("app.do action is split, closeGap, addMosh, transition, link {clip}, group {tracks} or edit {edit}.".into()));
                        }
                    }
                }
                "app.keys" => {
                    // Help > Change shortcuts: {set: {id: key | "" | null}} gives shortcuts another key ("": none,
                    // null: its own again); the keys themselves are in app.input's answer.
                    if let Some(on) = r.params["open"].as_bool() {
                        actions.push(Action::KeysWindow(on));
                    }
                    match r.params["set"].as_object() {
                        None if r.params["open"].is_boolean() => {
                            let _ = r.reply.send(Ok(Value::Null));
                        }
                        Some(set) => {
                            actions.push(Action::Keys(set.iter().map(|(k, v)| (k.clone(), v.as_str().map(str::to_string))).collect()));
                            let _ = r.reply.send(Ok(Value::Null));
                        }
                        None => {
                            let _ = r.reply.send(Err("app.keys: {set: {id: key}} or {open}.".into()));
                        }
                    }
                }
                "app.file" => {
                    // The File menu's keeping: {version: true} saves the next numbered version, {collect: folder}
                    // copies the project and its files there, {restore: n} goes back to the n-th earlier autosave
                    // (0 the newest), {metronome, clock} switch the click and following MIDI clock, {export: sections?} opens the
                    // Export dialog (true: one file per section). Answers the
                    // project's path and its earlier autosaves' times (newest first) as they were before.
                    let path = ctl.doc().path.clone();
                    let history = crate::autosave::history(path.as_deref());
                    let mut res = Ok(json!({ "path": path, "history": history.iter().map(|h| h.1).collect::<Vec<_>>() }));
                    if r.params["version"] == true {
                        actions.push(Action::SaveVersion);
                    }
                    if let Some(folder) = r.params["collect"].as_str() {
                        actions.push(Action::Collect(folder.into()));
                    }
                    if let Some(n) = r.params["restore"].as_u64() {
                        match history.get(n as usize) {
                            Some(h) => actions.push(Action::Restore(h.0.clone())),
                            None => res = Err(format!("There are {} earlier autosaves.", history.len())),
                        }
                    }
                    if let Some(sections) = r.params["export"].as_bool() {
                        actions.push(Action::ExportDialog(sections));
                    }
                    if let Some(b) = r.params["metronome"].as_bool() {
                        actions.push(Action::Metronome(b));
                    }
                    if let Some(b) = r.params["clock"].as_bool() {
                        actions.push(Action::FollowClock(b));
                    }
                    let _ = r.reply.send(res);
                }
                "app.history" => {
                    // The undo history as Edit > History lists it (newest first); `step` goes back (negative) or
                    // forward that many steps first, and the answer is the history before it.
                    let (undo, redo) = {
                        let d = ctl.doc();
                        (d.history.undo_names.iter().rev().cloned().collect::<Vec<_>>(), d.history.redo_names.iter().rev().cloned().collect::<Vec<_>>())
                    };
                    if let Some(n) = r.params["step"].as_i64() {
                        actions.push(Action::History(n as i32));
                    }
                    let _ = r.reply.send(Ok(json!({ "undo": undo, "redo": redo })));
                }
                "app.control" => {
                    let done = live::Event::from_json(r.params.get("event").unwrap_or(&Value::Null)).map(|e| actions.push(Action::Control(e)));
                    let _ = r.reply.send(done.map(|_| Value::Null));
                }
                "app.live" => {
                    if let Some(c) = r.params.get("camera").and_then(Value::as_str) {
                        actions.push(Action::Perform(crate::perform::Do::AddCamera(c.to_string())));
                    }
                    if let Some(rec) = r.params.get("record").and_then(Value::as_bool) {
                        actions.push(Action::RecordHits(rec));
                    }
                    if let Some(o) = r.params.get("output").and_then(Value::as_bool) {
                        actions.push(Action::Perform(crate::perform::Do::Output(o)));
                    }
                    if let Some(o) = r.params.get("spout").and_then(Value::as_bool) {
                        actions.push(Action::Perform(crate::perform::Do::Spout(o)));
                    }
                    let _ = r.reply.send(Ok(perform.state()));
                }
                "app.freeze" => {
                    match r.params["track"].as_str() {
                        Some(t) if r.params["flatten"] == true => actions.push(Action::Flatten(t.to_string())),
                        Some(t) => actions.push(Action::Freeze(t.to_string())),
                        None => {
                            let _ = r.reply.send(Err("app.freeze needs a track.".into()));
                            continue;
                        }
                    }
                    let _ = r.reply.send(Ok(Value::Null));
                }
                "app.media" => {
                    // The bin's items in full (state lists only id, name and kind): {id?} picks one.
                    let all = ctl.doc().project["media"].as_array().cloned().unwrap_or_default();
                    let r_ = match r.params["id"].as_str() {
                        Some(id) => all.into_iter().find(|m| m["id"] == id).ok_or_else(|| format!("No media {id}.")),
                        None => Ok(Value::Array(all)),
                    };
                    let _ = r.reply.send(r_);
                }
                "app.resample" => {
                    // {clip?, mode?: add|replace|first, range?: true | [in, out], consolidate?: true}: S, Resample
                    // range or Ctrl+J. The media item lands when the render finishes (poll state).
                    let clip = r.params["clip"].as_str().map(str::to_string);
                    let mode = match r.params["mode"].as_str() {
                        None => None,
                        Some(m) => match crate::resample::Mode::parse(m) {
                            Some(m) => Some(m),
                            None => {
                                let _ = r.reply.send(Err(format!("app.resample mode is add, replace or first, not {m}.")));
                                continue;
                            }
                        },
                    };
                    if r.params["consolidate"] == true {
                        actions.push(Action::Consolidate(clip));
                    } else if let Some(a) = r.params["range"].as_array() {
                        let (i, o) = (a.first().and_then(Value::as_f64).unwrap_or(0.0), a.get(1).and_then(Value::as_f64).unwrap_or(0.0));
                        actions.push(Action::ResampleRange(Some((i, o)), mode, clip));
                    } else if r.params["range"] == true {
                        actions.push(Action::ResampleRange(None, mode, clip));
                    } else {
                        actions.push(Action::Resample(mode, clip));
                    }
                    let _ = r.reply.send(Ok(Value::Null));
                }
                "app.import" => {
                    match r.params["paths"].as_array() {
                        Some(a) => actions.push(Action::Import(a.iter().filter_map(Value::as_str).map(std::path::PathBuf::from).collect())),
                        None => {
                            let _ = r.reply.send(Err("app.import needs paths (a list of files).".into()));
                            continue;
                        }
                    }
                    let _ = r.reply.send(Ok(Value::Null));
                }
                "app.loop" => {
                    let res = match (r.params["in"].as_f64(), r.params["out"].as_f64()) {
                        (Some(a), Some(b)) if b > a && a >= 0.0 => {
                            actions.push(Action::Loop(Some((a.round(), b.round()))));
                            Ok(Value::Null)
                        }
                        (None, None) => {
                            actions.push(Action::Loop(None));
                            Ok(Value::Null)
                        }
                        _ => Err("app.loop takes in and out (frames, out after in), or nothing to clear it.".into()),
                    };
                    let _ = r.reply.send(res);
                }
                // {check?: true, download?: true, install?: true}: Help > Check for updates…; answers its state.
                "app.update" => actions.push(Action::Update(r.params.clone(), r.reply)),
                "app.recover" => {
                    if let Some(b) = r.params.get("recover").and_then(Value::as_bool) {
                        actions.push(Action::Recover(b));
                    }
                    let _ = r.reply.send(Ok(json!(recover)));
                }
                "app.input" => {
                    // {drop: [paths]}: files dropped on the window where the pointer is (as the OS drops them).
                    if let Some(paths) = r.params.get("drop").and_then(Value::as_array) {
                        actions.push(Action::InjectDrop(paths.iter().filter_map(Value::as_str).map(std::path::PathBuf::from).collect()));
                        let _ = r.reply.send(Ok(Value::Null));
                        continue;
                    }
                    let res = r.params.get("events").and_then(Value::as_array).map(|evs| evs.iter().map(event).collect::<Result<Vec<_>, String>>()).unwrap_or(Ok(vec![]));
                    // With events, the answer waits for the frame that handled them (and has that frame's layout).
                    match res.map(|evs| evs.into_iter().flatten().collect::<Vec<egui::Event>>()) {
                        Ok(evs) if !evs.is_empty() => actions.push(Action::Input(evs, modifiers(&r.params), r.reply)),
                        Ok(_) => {
                            let _ = r.reply.send(Ok(json!({ "timeline": geometry })));
                        }
                        Err(e) => {
                            let _ = r.reply.send(Err(e));
                        }
                    }
                }
                "app.still" => {
                    let res = match r.params["out"].as_str() {
                        Some(o) => {
                            let long = r.params["size"].as_f64().unwrap_or_else(|| ctl.doc().comp()["longSide"].as_f64().unwrap_or(1024.0));
                            actions.push(Action::Still(o.to_string(), long));
                            Ok(Value::Null)
                        }
                        None => Err("app.still takes out (a .png path) and size (the long side, up to 8192).".into()),
                    };
                    let _ = r.reply.send(res);
                }
                "app.mosh" => {
                    let res = match r.params["clip"].as_str() {
                        Some(c) => {
                            actions.push(Action::CodecMosh(c.to_string(), r.params["next"] == true));
                            Ok(Value::Null)
                        }
                        None => Err("app.mosh takes clip (and next: true to splice the next clip in).".into()),
                    };
                    let _ = r.reply.send(res);
                }
                "app.comp" => {
                    // Open a comp (as the switcher does), make a new one or duplicate this one, or nest one here.
                    let p = &r.params;
                    if let Some(c) = p["open"].as_str() {
                        actions.push(Action::OpenComp(c.to_string()));
                    }
                    if p["new"] == true {
                        actions.push(Action::NewComp(None));
                    }
                    if p["duplicate"] == true {
                        actions.push(Action::NewComp(Some(ctl.doc().comp()["id"].as_str().unwrap_or("").to_string())));
                    }
                    if let Some(c) = p["nest"].as_str() {
                        actions.push(Action::PlaceComp(c.to_string()));
                    }
                    let _ = r.reply.send(Ok(Value::Null));
                }
                "app.pick" => {
                    // As the rack's Pick and a click on the monitor: an effect's colour (or anchor x and y) from (u, v).
                    let p = &r.params;
                    let res = match (p["effect"].as_str(), p["key"].as_str(), p["u"].as_f64(), p["v"].as_f64()) {
                        (Some(fx), Some(key), Some(u), Some(v)) => {
                            let color = p["color"] == true;
                            let args = json!({ "effect": fx, "key": key, "value": null });
                            let mut sets = vec![args.clone()];
                            if !color {
                                sets.push(json!({ "effect": fx, "key": "y", "value": null }));
                            }
                            actions.push(Action::Pick(Some(crate::monitor::Pick { color, label: key.to_string(), name: "param.set".into(), slot: "/value".into(), sets })));
                            actions.push(Action::PickAt(u.clamp(0.0, 1.0), v.clamp(0.0, 1.0)));
                            Ok(Value::Null)
                        }
                        _ => Err("app.pick takes effect, key, u and v (0-1), and color: true for a colour.".into()),
                    };
                    let _ = r.reply.send(res);
                }
                "app.motion" => {
                    // {new?: true, edit?: op, media?}: a new motion comp, and the rack's motion operations on one.
                    #[cfg(feature = "motion")]
                    actions.push(Action::Motion(r.params.clone(), r.reply.clone()));
                    #[cfg(not(feature = "motion"))]
                    let _ = r.reply.send(Err("built without motion graphics".into()));
                }
                "app.generator" => {
                    let res = match r.params["type"].as_str() {
                        Some(k) if engine::generators::generator(k).is_some() => {
                            actions.push(Action::Generator(k.to_string()));
                            Ok(Value::Null)
                        }
                        _ => Err("app.generator takes type: solid, gradient, text, glyph or panel.".into()),
                    };
                    let _ = r.reply.send(res);
                }
                "app.look" => {
                    // {roll?: "effects" | "look" | "both", ab?: true, morph?: ms, palette?: mediaId}: the look's dice,
                    // A/B, morph time and palette (look.set sets knobs). Answers the comp's look.
                    if let Some(ms) = r.params["morph"].as_f64() {
                        actions.push(Action::MorphMs(ms));
                    }
                    match r.params["roll"].as_str() {
                        Some("effects") => actions.push(Action::Roll(true, false)),
                        Some("look") => actions.push(Action::Roll(false, true)),
                        Some("both") => actions.push(Action::Roll(true, true)),
                        _ => {}
                    }
                    if r.params["ab"] == true {
                        actions.push(Action::AbSwap);
                    }
                    if let Some(m) = r.params["palette"].as_str() {
                        actions.push(Action::TakePalette(m.to_string()));
                    }
                    let _ = r.reply.send(Ok(ctl.doc().comp().get("look").cloned().unwrap_or(Value::Null)));
                }
                "app.variations" => {
                    actions.push(Action::Variations);
                    let _ = r.reply.send(Ok(Value::Null));
                }
                "app.learn" => {
                    let t = r.params.get("target").filter(|t| !t.is_null()).cloned();
                    actions.push(Action::Learn(t));
                    let _ = r.reply.send(Ok(Value::Null));
                }
                "app.view" => {
                    if let Some(m) = r.params.get("mixer").and_then(Value::as_bool) {
                        actions.push(Action::Mixer(m));
                    }
                    if let Some(n) = r.params.get("nodes").and_then(Value::as_bool) {
                        actions.push(Action::Nodes(n));
                    }
                    if let Some(h) = r.params.get("handles").and_then(Value::as_bool) {
                        actions.push(Action::Handles(h));
                    }
                    // The monitor: before (effects off), a guide by key, and the monitor alone.
                    if let Some(b) = r.params.get("before").and_then(Value::as_bool) {
                        actions.push(Action::Before(b));
                    }
                    if let Some(g) = r.params.get("guides").and_then(Value::as_str) {
                        actions.push(Action::Guides(g.to_string()));
                    }
                    if let Some(a) = r.params.get("alone").and_then(Value::as_bool) {
                        actions.push(Action::MonitorOnly(Some(a)));
                    }
                    if r.params.get("copy") == Some(&Value::Bool(true)) {
                        actions.push(Action::CopyFrame);
                    }
                    // The effect whose mask is placed on the monitor (null: none).
                    if let Some(m) = r.params.get("mask") {
                        crate::rack::set_mask_edit(ctx, m.as_str());
                    }
                    let _ = r.reply.send(Ok(Value::Null));
                }
                "app.screenshot" => match r.params.get("out").and_then(Value::as_str) {
                    Some(out) => {
                        let (out, reply) = (out.to_string(), r.reply);
                        let cb = egui::ScreenshotCallback::new(move |image| {
                            let [w, h] = image.size;
                            let data: Vec<u8> = image.pixels.iter().flat_map(|c| c.to_array()).collect();
                            let frame = engine::Frame::from_data(w, h, data);
                            let _ = reply.send(engine::io::save_png(&out, &frame).map(|_| json!({ "path": out, "width": w, "height": h })));
                        });
                        ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(cb));
                    }
                    None => {
                        let _ = r.reply.send(Err("app.screenshot needs out (a .png path).".into()));
                    }
                },
                _ => {}
            }
            ctx.request_repaint();
        }
    }
}

//! Performing (perform.ts): live cameras and capture cards as media, a live audio input analysed for the "live"
//! track and its onset triggers, and the output window (the monitor's picture on another screen; Esc in it closes
//! it, double-click toggles full screen) and Spout output (the monitor's pictures as a Spout sender, at the size they
//! render at; platform::spout). While the output is open, keys 1–6 load recipes onto the target clip.

use crate::{Action, Snap};
use control::Control;
use eframe::egui::{self, Color32, Rect, TextureHandle, pos2};
use serde_json::{Value, json};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};

/// What the Live menu asks for.
pub enum Do {
    AddCamera(String),
    StartInput(Option<String>),
    StopInput,
    Output(bool),
    Display(usize),
    Fullscreen(bool),
    Spout(bool),
}

#[derive(Default)]
pub struct Perform {
    cameras: Option<Result<Vec<String>, String>>,
    inputs: Option<Vec<String>>,
    pub mic: Option<audio::input::Input>,
    pub output: bool,
    display: usize,
    fullscreen: bool,
    /// The output viewport asked to close.
    closed: Arc<Mutex<bool>>,
    /// A camera being opened (it can take seconds, or never answer): its name and the result.
    opening: Option<std::sync::mpsc::Receiver<(String, Result<(usize, usize), String>)>>,
    /// The Spout sender, while sending.
    pub spout: Option<platform::spout::Sender>,
}

/// Open a project's cameras again by name, in the background (a camera takes a moment).
pub fn relink(project: &Value) {
    for m in project["media"].as_array().into_iter().flatten().filter(|m| m["origin"] == "live") {
        let label = m["hash"].as_str().and_then(|h| h.strip_prefix("live:")).unwrap_or(m["name"].as_str().unwrap_or("")).to_string();
        if !media::camera::is_open(&label) {
            std::thread::spawn(move || {
                let _ = media::camera::open(&label);
            });
        }
    }
}

/// Whether anything live feeds the picture (a camera in the project, or the audio input running).
pub fn is_live(s: &Snap, p: &Perform) -> bool {
    p.mic.is_some() || s.project["media"].as_array().is_some_and(|ms| ms.iter().any(|m| m["origin"] == "live"))
}

impl Perform {
    pub fn menu(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>, recording: bool, clock: bool) {
        ui.menu_button("Live", |ui| {
            if ui.selectable_label(clock, "Follow MIDI clock").on_hover_text("Take the tempo from MIDI clock coming in on any MIDI input (a DAW, a drum machine), and play and stop with its start and stop").clicked() {
                actions.push(Action::FollowClock(!clock));
                ui.close();
            }
            if ui.selectable_label(recording, "Record hits as markers").on_hover_text("While playing, each live hit (a mic onset, a MIDI note, an OSC message) drops a marker at the playhead, named for it").clicked() {
                actions.push(Action::RecordHits(!recording));
                ui.close();
            }
            ui.menu_button("Add camera", |ui| {
                let list = self.cameras.get_or_insert_with(media::camera::list).clone();
                match list {
                    Ok(names) if !names.is_empty() => {
                        for n in names {
                            if ui.button(&n).on_hover_text("Add it to the bin as live media: place it like any video").clicked() {
                                actions.push(Action::Perform(Do::AddCamera(n)));
                                ui.close();
                            }
                        }
                    }
                    Ok(_) => {
                        ui.label("No cameras found.");
                    }
                    Err(e) => {
                        ui.label(e);
                    }
                }
                if ui.button("Look again").clicked() {
                    self.cameras = None;
                }
            });
            ui.menu_button("Audio input", |ui| {
                let list = self.inputs.get_or_insert_with(audio::input::devices).clone();
                if ui.button("Default input").clicked() {
                    actions.push(Action::Perform(Do::StartInput(None)));
                    ui.close();
                }
                for n in list {
                    let on = self.mic.as_ref().is_some_and(|m| m.device == n);
                    if ui.selectable_label(on, &n).clicked() {
                        actions.push(Action::Perform(Do::StartInput(Some(n))));
                        ui.close();
                    }
                }
                if ui.add_enabled(self.mic.is_some(), egui::Button::new("Stop input")).clicked() {
                    actions.push(Action::Perform(Do::StopInput));
                    ui.close();
                }
                if ui.button("Look again").clicked() {
                    self.inputs = None;
                }
            })
            .response
            .on_hover_text("Analyse a mic or interface live: automation and onset triggers read it as the track \"live\"");
            ui.separator();
            if ui.button(if self.output { "Close output" } else { "Open output" }).on_hover_text("The picture in a window of its own, for a second screen or a projector (Esc in it closes it, double-click: full screen)").clicked() {
                actions.push(Action::Perform(Do::Output(!self.output)));
                ui.close();
            }
            ui.horizontal(|ui| {
                ui.label("Output on screen");
                for i in 0..4 {
                    if ui.selectable_label(self.display == i, format!("{}", i + 1)).clicked() {
                        actions.push(Action::Perform(Do::Display(i)));
                    }
                }
            });
            let mut fs = self.fullscreen;
            if ui.checkbox(&mut fs, "Full screen").clicked() {
                actions.push(Action::Perform(Do::Fullscreen(fs)));
            }
            ui.separator();
            let mut on = self.spout.is_some();
            let tip = match &self.spout {
                Some(s) => format!("Sending as \"{}\" to Spout receivers (Resolume, TouchDesigner, OBS…): {} frames", s.name(), s.stats().frames.load(std::sync::atomic::Ordering::Relaxed)),
                None => "Send the picture to Spout receivers (Resolume, TouchDesigner, OBS with its Spout plugin…)".into(),
            };
            if ui.checkbox(&mut on, "Spout output").on_hover_text(tip).clicked() {
                actions.push(Action::Perform(Do::Spout(on)));
            }
        });
    }

    /// The status line's live part: "mic: Name" when the input runs.
    pub fn level(&self) -> Option<(String, f64)> {
        let m = self.mic.as_ref()?;
        Some((m.device.clone(), m.features.lock().unwrap().level))
    }

    /// Run a Live menu choice. Returns a status message.
    pub fn apply(&mut self, d: Do, onsets: Option<Sender<live::Event>>, ctx: &egui::Context) -> Result<String, String> {
        match d {
            Do::AddCamera(name) => {
                // Off the UI thread: a camera can take seconds to start, or never send a picture.
                let (tx, rx) = std::sync::mpsc::channel();
                let ctx = ctx.clone();
                let n = name.clone();
                std::thread::spawn(move || {
                    let _ = tx.send((n.clone(), media::camera::open(&n)));
                    ctx.request_repaint();
                });
                self.opening = Some(rx);
                Ok(format!("Opening {name}…"))
            }
            Do::StartInput(name) => {
                self.mic = None;
                let tx = Mutex::new(onsets);
                let ctx = ctx.clone();
                let on_onset: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
                    if let Some(tx) = tx.lock().unwrap().as_ref() {
                        let _ = tx.send(live::Event::LiveOnset);
                    }
                    ctx.request_repaint();
                });
                let input = audio::input::Input::start(name.as_deref(), on_onset)?;
                let msg = format!("Listening to {}: automate from the track \"live\", or trigger on its onsets.", input.device);
                self.mic = Some(input);
                Ok(msg)
            }
            Do::StopInput => {
                self.mic = None;
                Ok("Stopped the audio input.".into())
            }
            Do::Output(on) => {
                self.output = on;
                *self.closed.lock().unwrap() = false;
                Ok(if on { "Output open: Esc in it closes it, double-click for full screen. Keys 1–6 load recipes onto the selected clip.".into() } else { "Output closed.".into() })
            }
            Do::Display(i) => {
                self.display = i;
                Ok(format!("The output opens on screen {} (close and open it to move it).", i + 1))
            }
            Do::Fullscreen(on) => {
                self.fullscreen = on;
                ctx.send_viewport_cmd_to(output_id(), egui::ViewportCommand::Fullscreen(on));
                Ok(String::new())
            }
            Do::Spout(false) => {
                self.spout = None;
                Ok("Stopped Spout output.".into())
            }
            Do::Spout(true) => {
                if let Some(s) = &self.spout {
                    return Ok(format!("Already sending to Spout as \"{}\".", s.name()));
                }
                let name = std::env::var("MOSHPIT_SPOUT_NAME").ok().filter(|n| !n.is_empty()).unwrap_or_else(|| platform::spout::DEFAULT_NAME.into());
                let s = platform::spout::Sender::start(&name)?;
                let msg = format!("Sending to Spout as \"{}\": pick it in the receiver.", s.name());
                self.spout = Some(s);
                ctx.request_repaint();
                Ok(msg)
            }
        }
    }

    /// A camera that finished opening goes in the bin. Returns a status message.
    pub fn poll(&mut self, ctl: &Control) -> Option<String> {
        let (name, r) = self.opening.as_ref()?.try_recv().ok()?;
        self.opening = None;
        Some(match r {
            Ok((w, h)) => {
                let item = json!({
                    "id": model::ids::uid("media"), "name": name, "hash": format!("live:{name}"), "width": w, "height": h, "origin": "live",
                    "video": { "fps": 30, "duration": 86400, "frames": 30 * 86400, "hasAudio": false }, "live": { "kind": "camera", "label": name },
                });
                match ctl.doc().run("media.add", &json!({ "item": item })) {
                    Ok(_) => format!("Added {name}: put it on a track from the bin."),
                    Err(e) => e,
                }
            }
            Err(e) => e,
        })
    }

    /// Send a new picture to Spout (while it runs).
    pub fn send(&self, img: engine::Frame) {
        if let Some(s) = &self.spout {
            s.send(img.width, img.height, img.data);
        }
    }

    /// The Live state for `app.live`: the output window and the Spout sender.
    pub fn state(&self) -> Value {
        let spout = self.spout.as_ref().map(|s| {
            let st = s.stats();
            let (w, h) = *st.size.lock().unwrap();
            json!({ "name": s.name(), "frames": st.frames.load(std::sync::atomic::Ordering::Relaxed), "dropped": st.dropped.load(std::sync::atomic::Ordering::Relaxed), "width": w, "height": h, "error": st.error.lock().unwrap().clone() })
        });
        json!({ "output": self.output, "spout": spout, "senders": platform::spout::senders() })
    }

    /// Draw the output window (when open) with the monitor's texture.
    pub fn output_window(&mut self, ctx: &egui::Context, tex: Option<TextureHandle>, background: &str) {
        if !self.output {
            return;
        }
        if std::mem::take(&mut *self.closed.lock().unwrap()) {
            self.output = false;
            return;
        }
        let builder = egui::ViewportBuilder::default().with_title("Output").with_inner_size([960.0, 540.0]).with_monitor(self.display).with_fullscreen(self.fullscreen);
        let closed = self.closed.clone();
        let mut fs = self.fullscreen;
        let bg = background.to_string();
        ctx.show_viewport_immediate(output_id(), builder, |ui, _| {
            let area = ui.max_rect();
            let painter = ui.painter_at(area);
            painter.rect_filled(area, 0.0, Color32::BLACK);
            if let Some(t) = &tex {
                let size = t.size_vec2();
                let scale = (area.width() / size.x).min(area.height() / size.y).max(0.01);
                let rect = Rect::from_center_size(area.center(), size * scale);
                if bg == "white" {
                    painter.rect_filled(rect, 0.0, Color32::WHITE);
                }
                painter.image(t.id(), rect, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
            }
            let resp = ui.interact(area, ui.scope_id().with("output-area"), egui::Sense::click());
            if resp.double_clicked() {
                fs = !fs;
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Fullscreen(fs));
            }
            if ui.input(|i| i.key_pressed(egui::Key::Escape) || i.viewport().close_requested()) {
                *closed.lock().unwrap() = true;
            }
        });
        self.fullscreen = fs;
    }
}

fn output_id() -> egui::ViewportId {
    egui::ViewportId::from_hash_of("output")
}

//! The app's own control-API methods, answered on the UI thread: `app.screenshot {out}` writes the window as a
//! PNG, `app.select {clip}` selects a clip (null clears), `app.view {mixer?, nodes?}` shows the mixer or the lanes, the node editor or the monitor, `app.control {event}` handles a MIDI or OSC message as if it arrived (live::Event::from_json), `app.learn {target}` starts MIDI / OSC learn (null stops), `app.live {camera?, output?, spout?}` adds a camera to the bin, opens / closes the output window or starts / stops Spout output, and answers the Live state before the change (`{output, spout: {name, frames, dropped, width, height, error} | null, senders}`), `app.variations {}` opens the variations grid, `app.freeze {track, flatten?}` freezes, thaws or refreezes a track as its F does (the render runs in the export queue) or flattens it, `app.pick {effect, key, u, v, color?}` picks an effect's colour (or its anchor, x and y) from the monitor at (u, v) as the rack's Pick and a click do, `app.generator {type}` adds a solid, gradient or text generator as the bin's buttons do, `app.import {paths}` imports files into the bin as the Import dialog does (the status line says what failed), `app.loop {in, out}` sets the loop region (frames, out exclusive; `{}` clears it), `app.recover {recover?}` answers the snapshots waiting to be recovered (`[{name, path, time}]`, newest first) and, with `recover`, recovers the newest (true) or discards it (false). Scripts and e2e tests use them to see and steer the UI.

use crate::Action;
use control::Control;
use eframe::egui;
use serde_json::{Value, json};
use std::sync::Mutex;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

type Reply = Sender<Result<Value, String>>;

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

const METHODS: [&str; 13] = ["app.screenshot", "app.generator", "app.pick", "app.import", "app.loop", "app.recover", "app.select", "app.view", "app.control", "app.learn", "app.live", "app.variations", "app.freeze"];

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

impl Inbox {
    /// Answer what the API asked since the last frame.
    pub fn serve(&mut self, ctx: &egui::Context, ctl: &Control, actions: &mut Vec<Action>, perform: &crate::perform::Perform, recover: &[Value]) {
        while let Ok(r) = self.rx.try_recv() {
            match r.method.as_str() {
                "app.select" => {
                    ctl.doc().selected = r.params.get("clip").and_then(Value::as_str).map(str::to_string);
                    let _ = r.reply.send(Ok(Value::Null));
                }
                "app.control" => {
                    let done = live::Event::from_json(r.params.get("event").unwrap_or(&Value::Null)).map(|e| actions.push(Action::Control(e)));
                    let _ = r.reply.send(done.map(|_| Value::Null));
                }
                "app.live" => {
                    if let Some(c) = r.params.get("camera").and_then(Value::as_str) {
                        actions.push(Action::Perform(crate::perform::Do::AddCamera(c.to_string())));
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
                "app.recover" => {
                    if let Some(b) = r.params.get("recover").and_then(Value::as_bool) {
                        actions.push(Action::Recover(b));
                    }
                    let _ = r.reply.send(Ok(json!(recover)));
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
                "app.generator" => {
                    let res = match r.params["type"].as_str() {
                        Some(k) if engine::generators::generator(k).is_some() => {
                            actions.push(Action::Generator(k.to_string()));
                            Ok(Value::Null)
                        }
                        _ => Err("app.generator takes type: solid, gradient or text.".into()),
                    };
                    let _ = r.reply.send(res);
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

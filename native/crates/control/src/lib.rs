//! The control API (apps/desktop's main/control.ts and renderer/control.ts): scripts, DAW bridges and the MCP server
//! (packages/cli/bin/moshpit-mcp.mjs) drive a native session through a local WebSocket JSON-RPC 2.0 server. It
//! listens on 127.0.0.1 only, needs the token from the connection file (`~/.moshpit/control.json`, or
//! `MOSHPIT_CONTROL_FILE`), and refuses browser pages (any request with an Origin). Everything that changes the
//! project goes through the command layer, so it's validated and undoable as an edit in the UI.

pub mod server;

use commands::History;
use commands::js::{arr, f, is, s, tru};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Instant;

pub use server::{Server, control_file};

/// The largest render the API makes (the app's MAX_EXPORT).
pub const MAX_EXPORT: f64 = 8192.0;

/// Renders a frame of a project (the host supplies media decoding and audio analysis).
pub trait Renderer: Send + Sync {
    fn render(&self, project: &model::Project, comp: &str, frame: f64, long_side: f64) -> Result<engine::Frame, String>;
}

/// The open project and what the API sees of the app around it: the current comp, the playhead, selection, undo.
pub struct Doc {
    pub project: Value,
    saved: Value,
    pub path: Option<PathBuf>,
    pub history: History,
    pub comp: String,
    /// The playhead, and (playing) when it started from there.
    frame: f64,
    playing: Option<Instant>,
    pub selected: Option<String>,
}

impl Doc {
    pub fn new(project: Value, path: Option<PathBuf>) -> Doc {
        let comp = s(&project, "mainComp").to_string();
        Doc { saved: project.clone(), project, path, history: History::new(200), comp, frame: 0.0, playing: None, selected: None }
    }

    fn comp_value(&self) -> &Value {
        arr(&self.project, "comps").iter().find(|c| is(c, "id", &self.comp)).or_else(|| arr(&self.project, "comps").first()).unwrap_or(&Value::Null)
    }

    /// The playhead: while playing it runs at the comp's rate, looping.
    pub fn frame(&self) -> f64 {
        let Some(t) = self.playing else { return self.frame };
        let c = self.comp_value();
        let frames = f(c, "frames").max(1.0);
        ((self.frame + t.elapsed().as_secs_f64() * f(c, "fps")).floor()) % frames
    }

    fn seek(&mut self, frame: f64) {
        let last = f(self.comp_value(), "frames") - 1.0;
        self.playing = None;
        self.frame = frame.round().min(last).max(0.0);
    }

    /// Run a command through the undo history.
    pub fn run(&mut self, name: &str, args: &Value) -> Result<Value, String> {
        let r = self.history.run(&mut self.project, name, args)?;
        if !arr(&self.project, "comps").iter().any(|c| is(c, "id", &self.comp)) {
            self.comp = s(&self.project, "mainComp").to_string();
        }
        Ok(r.unwrap_or(Value::Null))
    }

    /// The clip a clip-wide action means: the selected one, else the top clip under the playhead.
    fn target_clip(&self) -> Option<String> {
        if let Some(c) = &self.selected {
            return Some(c.clone());
        }
        let fr = self.frame();
        arr(self.comp_value(), "tracks").iter().flat_map(|t| arr(t, "clips")).find(|k| fr >= f(k, "start") && fr < f(k, "start") + f(k, "length")).map(|k| s(k, "id").to_string())
    }

    /// A compact view of the project for scripts and assistants (renderer/control.ts `state`).
    pub fn state(&self) -> Value {
        let p = &self.project;
        let fx = |c: &Value| json!(arr(c, "chain").iter().map(effect_view).collect::<Vec<_>>());
        json!({
            "projectPath": self.path.as_ref().map(|p| p.to_string_lossy().into_owned()),
            "dirty": self.project != self.saved,
            "comp": self.comp_value()["id"],
            "frame": self.frame(),
            "playing": self.playing.is_some(),
            "selectedClip": self.selected,
            "tempo": p["tempo"],
            "media": arr(p, "media").iter().map(|m| json!({
                "id": m["id"], "name": m["name"],
                "kind": if tru(m, "audio") && !tru(m, "video") { "audio" } else if tru(m, "video") { "video" } else { "image" },
            })).collect::<Vec<_>>(),
            "comps": arr(p, "comps").iter().map(|c| json!({
                "id": c["id"], "name": c["name"], "fps": c["fps"], "frames": c["frames"], "seed": c["seed"], "longSide": c["longSide"],
                "finalChain": arr(c, "finalChain").iter().map(effect_view).collect::<Vec<_>>(),
                "tracks": arr(c, "tracks").iter().map(|t| json!({
                    "id": t["id"], "name": t["name"], "blend": t["blend"], "opacity": t["opacity"], "mute": t["mute"],
                    "clips": arr(t, "clips").iter().map(|k| json!({
                        "id": k["id"], "kind": k["kind"], "start": k["start"], "length": k["length"], "sources": k["sources"],
                        "graph": tru(k, "graph"), "chain": fx(k),
                    })).collect::<Vec<_>>(),
                })).collect::<Vec<_>>(),
                "audio": arr(c, "audio").iter().map(|t| json!({ "id": t["id"], "name": t["name"], "clips": arr(t, "clips").len() })).collect::<Vec<_>>(),
                "triggers": c.get("triggers").cloned().unwrap_or(json!([])),
            })).collect::<Vec<_>>(),
        })
    }
}

fn effect_view(fx: &Value) -> Value {
    json!({ "id": fx["id"], "type": fx["type"], "on": fx["on"], "params": fx["params"] })
}

/// A project file opened for editing: its media paths made absolute (the in-memory form).
pub fn open_project(path: &Path) -> Result<Value, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let dir = path.parent().map(Path::to_path_buf).unwrap_or_default();
    let abs = |r: &str| {
        let p = Path::new(r);
        if p.is_absolute() { r.to_string() } else { dir.join(p).to_string_lossy().into_owned() }
    };
    let p = model::from_file(&text, &abs, &engine::Schemas).map_err(|e| e.to_string())?;
    serde_json::to_value(&p).map_err(|e| e.to_string())
}

/// Write a project file: media paths relative to it where they're inside its folder.
pub fn save_project(project: &Value, path: &Path) -> Result<(), String> {
    let p: model::Project = serde_json::from_value(project.clone()).map_err(|e| format!("the project doesn't read back: {e}"))?;
    let dir = path.parent().map(Path::to_path_buf).unwrap_or_default();
    let rel = |a: &str| Path::new(a).strip_prefix(&dir).map(|r| r.to_string_lossy().replace('\\', "/")).unwrap_or_else(|_| a.to_string());
    let file = model::to_file(&p, &rel);
    let text = serde_json::to_string_pretty(&file).map_err(|e| e.to_string())?;
    std::fs::write(path, text).map_err(|e| format!("{}: {e}", path.display()))
}

fn random_u32() -> u32 {
    let mut b = [0u8; 4];
    let _ = getrandom::fill(&mut b);
    u32::from_le_bytes(b)
}

/// The API's methods over one document.
pub struct Control {
    pub doc: Mutex<Doc>,
    renderer: Box<dyn Renderer>,
}

const METHODS: [&str; 16] = ["commands", "run", "state", "effects", "recipes", "setParam", "loadRecipe", "trigger", "render", "seek", "play", "pause", "undo", "redo", "open", "save"];

impl Control {
    pub fn new(doc: Doc, renderer: Box<dyn Renderer>) -> Control {
        Control { doc: Mutex::new(doc), renderer }
    }

    /// Answer one method call.
    pub fn call(&self, method: &str, p: &Value) -> Result<Value, String> {
        let mut d = self.doc.lock().unwrap_or_else(|e| e.into_inner());
        match method {
            // Every project command with its description and arguments (which map onto JSON Schema).
            "commands" => Ok(Value::Array(commands::commands().iter().map(command_view).collect())),
            "run" => {
                let name = p.get("name").map(|n| commands::js::tpl(Some(n))).unwrap_or_else(|| "undefined".into());
                d.run(&name, p.get("args").filter(|a| !a.is_null()).unwrap_or(&json!({})))
            }
            "state" => Ok(d.state()),
            "effects" => Ok(json!(engine::effects::effects().iter().map(|e| json!({ "type": e.kind, "label": e.label, "params": e.params.iter().map(|x| x.key).collect::<Vec<_>>() })).collect::<Vec<_>>())),
            "recipes" => Ok(json!(engine::still::recipes().iter().map(|(n, _)| *n).collect::<Vec<_>>())),
            "setParam" => d.run("param.set", &json!({ "effect": p["effect"], "key": p["key"], "value": p["value"] })),
            "loadRecipe" => {
                let clip = match p.get("clip").and_then(Value::as_str) {
                    Some(c) => c.to_string(),
                    None => d.target_clip().ok_or("No clip to load the recipe into: pass clip, or select one.")?,
                };
                d.run("recipe.apply", &json!({ "clip": clip, "recipe": p["recipe"] }))
            }
            "trigger" => match p.get("action").and_then(Value::as_str) {
                // A manual hit: reseed the comp, or toggle an effect.
                None | Some("reseed") => {
                    let comp = d.comp_value()["id"].clone();
                    d.run("comp.set", &json!({ "comp": comp, "seed": random_u32() % 999999 }))
                }
                Some("toggle") => {
                    let on = commands::doc::comp_effects(d.comp_value()).into_iter().find(|fx| fx["id"] == p["effect"]).map(|fx| tru(fx, "on"));
                    let Some(on) = on else { return Err(format!("No effect {} in this comp.", commands::js::tpl(p.get("effect")))) };
                    d.run("effect.set", &json!({ "effect": p["effect"], "on": !on }))
                }
                _ => Err("trigger action is \"reseed\" or \"toggle\".".into()),
            },
            "render" => {
                let c = d.comp_value().clone();
                let frame = match p.get("frame").and_then(Value::as_f64) {
                    Some(fr) => fr.min(f(&c, "frames") - 1.0).max(0.0),
                    None => d.frame(),
                };
                let size = p.get("size").and_then(Value::as_f64).unwrap_or(f(&c, "longSide")).min(MAX_EXPORT);
                let project: model::Project = serde_json::from_value(d.project.clone()).map_err(|e| e.to_string())?;
                drop(d);
                let img = self.renderer.render(&project, s(&c, "id"), frame, size)?;
                let png = engine::io::encode_png(&img);
                // Write the PNG where asked, or return it as base64.
                match p.get("out").and_then(Value::as_str) {
                    Some(out) => {
                        std::fs::write(out, &png).map_err(|e| format!("{out}: {e}"))?;
                        Ok(json!({ "path": out, "width": img.width, "height": img.height }))
                    }
                    None => Ok(json!({ "width": img.width, "height": img.height, "png": base64(&png) })),
                }
            }
            "seek" => {
                let fr = commands::js::js_number(p.get("frame"));
                d.seek(if fr.is_nan() { 0.0 } else { fr });
                Ok(Value::Null)
            }
            "play" => {
                if d.playing.is_none() {
                    d.frame = d.frame();
                    d.playing = Some(Instant::now());
                }
                Ok(Value::Null)
            }
            "pause" => {
                d.frame = d.frame();
                d.playing = None;
                Ok(Value::Null)
            }
            "undo" => {
                let Doc { history, project, .. } = &mut *d;
                Ok(json!(history.undo(project)))
            }
            "redo" => {
                let Doc { history, project, .. } = &mut *d;
                Ok(json!(history.redo(project)))
            }
            "open" => {
                let path = PathBuf::from(commands::js::tpl(p.get("path")));
                let project = open_project(&path)?;
                let missing: Vec<Value> = arr(&project, "media").iter().filter(|m| m.get("path").and_then(Value::as_str).is_some_and(|x| !Path::new(x).exists())).map(|m| m["name"].clone()).collect();
                *d = Doc::new(project, Some(path));
                Ok(json!({ "missing": missing }))
            }
            "save" => {
                // Saving needs a path when the project has none yet (no dialogs from a script).
                if let Some(path) = p.get("path").and_then(Value::as_str) {
                    let mut path = PathBuf::from(path);
                    if !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("mosh")) {
                        path.as_mut_os_string().push(".mosh");
                    }
                    d.path = Some(path);
                }
                let path = d.path.clone().ok_or("The project has no file yet: pass path.")?;
                save_project(&d.project, &path)?;
                d.saved = d.project.clone();
                Ok(json!({ "path": path.to_string_lossy() }))
            }
            _ => Err(format!("Unknown method \"{method}\". Methods: {}.", METHODS.join(", "))),
        }
    }
}

/// A command as the TypeScript registry lists it: `{name, description, args: {name: ArgSpec}}`.
pub fn command_view(c: &commands::Command) -> Value {
    let mut args = serde_json::Map::new();
    for a in &c.args {
        let mut o = json!({});
        let bounds = |o: &mut Value, min: f64, max: f64| {
            if !min.is_nan() {
                o["min"] = commands::js::num(min);
            }
            if !max.is_nan() {
                o["max"] = commands::js::num(max);
            }
        };
        match &a.kind {
            commands::Kind::Str => o["type"] = json!("string"),
            commands::Kind::Bool => o["type"] = json!("boolean"),
            commands::Kind::Num { min, max } => {
                o["type"] = json!("number");
                bounds(&mut o, *min, *max);
            }
            commands::Kind::Int { min, max } => {
                o["type"] = json!("integer");
                bounds(&mut o, *min, *max);
            }
            commands::Kind::Enum(opts) => {
                o["type"] = json!("enum");
                o["options"] = json!(opts);
            }
            commands::Kind::Json(shape) => {
                o["type"] = json!("json");
                o["shape"] = json!(shape);
            }
        }
        o["description"] = json!(a.description);
        o["optional"] = json!(a.optional);
        args.insert(a.name.to_string(), o);
    }
    json!({ "name": c.name, "description": c.description, "args": args })
}

/// Standard base64.
pub fn base64(b: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(b.len().div_ceil(3) * 4);
    for c in b.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            out.push(if i <= c.len() { T[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
        }
    }
    out
}

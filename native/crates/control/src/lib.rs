//! The control API (apps/desktop's main/control.ts and renderer/control.ts): scripts, DAW bridges and the MCP server
//! (packages/cli/bin/moshpit-mcp.mjs) drive a native session through a local WebSocket JSON-RPC 2.0 server. It
//! listens on 127.0.0.1 only, needs the token from the connection file (`~/.moshpit/control.json`, or
//! `MOSHPIT_CONTROL_FILE`), and refuses browser pages (any request with an Origin). Everything that changes the
//! project goes through the command layer, so it's validated and undoable as an edit in the UI.

pub mod mcp;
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
    /// Changes whenever the project does (a fresh number per change, unique across documents).
    pub rev: u64,
    /// The edit the last one can merge into (a slider drag is one undo step).
    merge: Option<String>,
    /// The loop region the playhead runs round while playing (frames, out exclusive); the whole comp when None.
    pub loop_range: Option<(f64, f64)>,
    /// How many times it has been saved (autosave notices saves between two frames).
    pub saves: u64,
}

/// A new revision number.
fn next_rev() -> u64 {
    static REV: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    REV.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

impl Doc {
    pub fn new(project: Value, path: Option<PathBuf>) -> Doc {
        let comp = s(&project, "mainComp").to_string();
        Doc { saved: project.clone(), project, path, history: History::new(200), comp, frame: 0.0, playing: None, selected: None, rev: next_rev(), merge: None, loop_range: None, saves: 0 }
    }

    /// Unsaved work brought back (an autosave): the project as it was, at `path`, not yet saved.
    pub fn recovered(project: Value, path: Option<PathBuf>, comp: &str, frame: f64) -> Doc {
        let mut d = Doc::new(project, path);
        d.saved = Value::Null;
        if arr(&d.project, "comps").iter().any(|c| is(c, "id", comp)) {
            d.comp = comp.to_string();
        }
        d.frame = frame.max(0.0);
        d
    }

    fn comp_value(&self) -> &Value {
        arr(&self.project, "comps").iter().find(|c| is(c, "id", &self.comp)).or_else(|| arr(&self.project, "comps").first()).unwrap_or(&Value::Null)
    }

    /// The playhead: while playing it runs at the comp's rate, round the loop region (or the whole comp).
    pub fn frame(&self) -> f64 {
        let Some(t) = self.playing else { return self.frame };
        let c = self.comp_value();
        let frames = f(c, "frames").max(1.0);
        let v = (self.frame + t.elapsed().as_secs_f64() * f(c, "fps")).floor();
        let (a, b) = self.loop_range.map_or((0.0, frames), |(a, b)| (a.clamp(0.0, frames - 1.0), b.clamp(1.0, frames)));
        if b > a && v >= b && self.frame < b { a + (v - a) % (b - a) } else { v % frames }
    }

    fn seek(&mut self, frame: f64) {
        let last = f(self.comp_value(), "frames") - 1.0;
        self.playing = None;
        self.frame = frame.round().min(last).max(0.0);
    }

    /// Run a command through the undo history.
    pub fn run(&mut self, name: &str, args: &Value) -> Result<Value, String> {
        self.merge = None;
        let r = self.history.run(&mut self.project, name, args)?;
        self.changed();
        Ok(r.unwrap_or(Value::Null))
    }

    /// Apply a command as part of the last undo step (a consequence of it, such as the comp growing to fit a clip
    /// just placed): one undo takes both back.
    pub fn amend(&mut self, name: &str, args: &Value) -> Result<Value, String> {
        if self.history.undo.is_empty() {
            return self.run(name, args);
        }
        let (next, r) = commands::run_command(&self.project, name, args)?;
        self.project = next;
        self.changed();
        Ok(r.unwrap_or(Value::Null))
    }

    /// Run a command that merges into the previous one when it has the same `key` (one undo step for a whole
    /// slider drag).
    pub fn run_merged(&mut self, name: &str, args: &Value, key: &str) -> Result<Value, String> {
        if self.merge.as_deref() == Some(key) && !self.history.undo.is_empty() {
            let (next, r) = commands::run_command(&self.project, name, args)?;
            self.project = next;
            self.history.redo.clear();
            self.history.redo_names.clear();
            self.changed();
            return Ok(r.unwrap_or(Value::Null));
        }
        let r = self.run(name, args)?;
        self.merge = Some(key.to_string());
        Ok(r)
    }

    /// The drag is over: the next edit is a new undo step.
    pub fn end_merge(&mut self) {
        self.merge = None;
    }

    pub fn undo(&mut self) -> bool {
        self.merge = None;
        let Doc { history, project, .. } = self;
        let ok = history.undo(project);
        if ok {
            self.changed();
        }
        ok
    }

    pub fn redo(&mut self) -> bool {
        self.merge = None;
        let Doc { history, project, .. } = self;
        let ok = history.redo(project);
        if ok {
            self.changed();
        }
        ok
    }

    /// Unsaved changes.
    pub fn dirty(&self) -> bool {
        self.project != self.saved
    }

    pub fn playing(&self) -> bool {
        self.playing.is_some()
    }

    /// Move the playhead (the app's player reports where it is; `playing` keeps it running from there).
    pub fn set_playhead(&mut self, frame: f64, playing: bool) {
        self.frame = frame;
        self.playing = playing.then(Instant::now);
    }

    /// Start or stop the headless playhead (the app's player follows this).
    pub fn set_playing(&mut self, on: bool) {
        if on && self.playing.is_none() {
            self.frame = self.frame();
            // Outside the loop region, playback starts at its in (as the app's player does).
            if let Some((a, b)) = self.loop_range.filter(|(a, b)| b > a) {
                if self.frame < a || self.frame >= b {
                    self.frame = a;
                }
            }
            self.playing = Some(Instant::now());
        } else if !on {
            self.frame = self.frame();
            self.playing = None;
        }
    }

    /// The current comp (as JSON).
    pub fn comp(&self) -> &Value {
        self.comp_value()
    }

    /// Save to `path` (or the document's path).
    pub fn save(&mut self, path: Option<PathBuf>) -> Result<PathBuf, String> {
        if let Some(mut path) = path {
            if !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("mosh")) {
                path.as_mut_os_string().push(".mosh");
            }
            self.path = Some(path);
        }
        let path = self.path.clone().ok_or("The project has no file yet: pass path.")?;
        embed_media(&mut self.project, &path)?;
        save_project(&self.project, &path)?;
        self.saved = self.project.clone();
        self.saves += 1;
        Ok(path)
    }

    fn changed(&mut self) {
        self.rev = next_rev();
        if !arr(&self.project, "comps").iter().any(|c| is(c, "id", &self.comp)) {
            self.comp = s(&self.project, "mainComp").to_string();
        }
        let last = (f(self.comp_value(), "frames") - 1.0).max(0.0);
        if self.frame > last {
            self.frame = last;
        }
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
        if p.is_absolute() { r.to_string() } else { normalize(&dir.join(p)).to_string_lossy().into_owned() }
    };
    let p = model::from_file(&text, &abs, &engine::Schemas).map_err(|e| e.to_string())?;
    serde_json::to_value(&p).map_err(|e| e.to_string())
}

/// Portable saves (the Electron app's saveProject): media the app made itself (freezes, resamples: anything not an
/// imported file, a live input or a generator) live in the app's cache, so on save they're copied into
/// `<name>.media/` beside the project and the project points at the copies. A copy already there (same name and
/// size) isn't made again.
pub fn embed_media(project: &mut Value, path: &Path) -> Result<(), String> {
    let dir = path.parent().map(Path::to_path_buf).unwrap_or_default();
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "project".into());
    let media_dir = dir.join(format!("{stem}.media"));
    let Some(media) = project.get_mut("media").and_then(Value::as_array_mut) else { return Ok(()) };
    for m in media.iter_mut() {
        let origin = m["origin"].as_str().unwrap_or("file");
        if origin == "file" || origin == "live" || m.get("generator").is_some_and(|g| !g.is_null()) {
            continue;
        }
        let Some(from) = m["path"].as_str().map(PathBuf::from) else { continue };
        if from.parent().is_some_and(|p| normalize(p) == normalize(&media_dir)) || !from.is_file() {
            continue;
        }
        let name = from.file_name().ok_or("a media path has no file name")?;
        let to = media_dir.join(name);
        let same = std::fs::metadata(&to).ok().zip(std::fs::metadata(&from).ok()).is_some_and(|(a, b)| a.len() == b.len());
        if !same {
            std::fs::create_dir_all(&media_dir).map_err(|e| format!("{}: {e}", media_dir.display()))?;
            std::fs::copy(&from, &to).map_err(|e| format!("copying {} into {}: {e}", from.display(), media_dir.display()))?;
        }
        m["path"] = json!(to.to_string_lossy());
    }
    Ok(())
}

/// Write a project file: media paths relative to it where they're inside its folder.
pub fn save_project(project: &Value, path: &Path) -> Result<(), String> {
    let p: model::Project = serde_json::from_value(project.clone()).map_err(|e| format!("the project doesn't read back: {e}"))?;
    let dir = path.parent().map(Path::to_path_buf).unwrap_or_default();
    let rel = |a: &str| relative(&dir, Path::new(a)).unwrap_or_else(|| a.to_string());
    let file = model::to_file(&p, &rel);
    let text = serde_json::to_string_pretty(&file).map_err(|e| e.to_string())?;
    std::fs::write(path, text).map_err(|e| format!("{}: {e}", path.display()))
}

/// A path with `.` and `..` resolved lexically.
pub fn normalize(p: &Path) -> PathBuf {
    use std::path::Component;
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    out.push("..");
                }
            }
            c => out.push(c.as_os_str()),
        }
    }
    out
}

/// The full path when the file exists (long names, not 8.3 ones), else the path normalised.
fn real(p: &Path) -> PathBuf {
    match std::fs::canonicalize(p) {
        Ok(c) => PathBuf::from(c.to_string_lossy().trim_start_matches(r"\\?\").to_string()),
        Err(_) => normalize(p),
    }
}

/// `abs` relative to `dir` ("media/a.png", "../../Pictures/b.png"), as forward slashes; None on another drive.
pub fn relative(dir: &Path, abs: &Path) -> Option<String> {
    let (d, a) = (real(dir), real(abs));
    let same = |x: &std::ffi::OsStr, y: &std::ffi::OsStr| if cfg!(windows) { x.to_string_lossy().eq_ignore_ascii_case(&y.to_string_lossy()) } else { x == y };
    let (dc, ac): (Vec<_>, Vec<_>) = (d.components().collect(), a.components().collect());
    if dc.is_empty() || ac.is_empty() || !same(dc[0].as_os_str(), ac[0].as_os_str()) {
        return None;
    }
    let common = dc.iter().zip(&ac).take_while(|(x, y)| same(x.as_os_str(), y.as_os_str())).count();
    let mut parts: Vec<String> = std::iter::repeat_n("..".to_string(), dc.len() - common).collect();
    parts.extend(ac[common..].iter().map(|c| c.as_os_str().to_string_lossy().into_owned()));
    Some(parts.join("/"))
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
    host: Option<Box<dyn Host>>,
}

/// Methods a host adds to the API (the app's window: screenshots, selection). Called without the document lock.
pub trait Host: Send + Sync {
    /// None when the method isn't the host's.
    fn call(&self, method: &str, params: &Value) -> Option<Result<Value, String>>;
    fn methods(&self) -> Vec<String>;
}

const METHODS: [&str; 16] = ["commands", "run", "state", "effects", "recipes", "setParam", "loadRecipe", "trigger", "render", "seek", "play", "pause", "undo", "redo", "open", "save"];

impl Control {
    pub fn new(doc: Doc, renderer: Box<dyn Renderer>) -> Control {
        Control { doc: Mutex::new(doc), renderer, host: None }
    }

    pub fn with_host(mut self, host: Box<dyn Host>) -> Control {
        self.host = Some(host);
        self
    }

    /// The document, locked.
    pub fn doc(&self) -> std::sync::MutexGuard<'_, Doc> {
        self.doc.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Render a frame of a project with the host's renderer.
    pub fn render(&self, project: &model::Project, comp: &str, frame: f64, long_side: f64) -> Result<engine::Frame, String> {
        self.renderer.render(project, comp, frame, long_side)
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
                d.set_playing(true);
                Ok(Value::Null)
            }
            "pause" => {
                d.set_playing(false);
                Ok(Value::Null)
            }
            "undo" => Ok(json!(d.undo())),
            "redo" => Ok(json!(d.redo())),
            "open" => {
                let path = PathBuf::from(commands::js::tpl(p.get("path")));
                let project = open_project(&path)?;
                let missing: Vec<Value> = arr(&project, "media").iter().filter(|m| m.get("path").and_then(Value::as_str).is_some_and(|x| !Path::new(x).exists())).map(|m| m["name"].clone()).collect();
                *d = Doc::new(project, Some(path));
                Ok(json!({ "missing": missing }))
            }
            "save" => {
                // Saving needs a path when the project has none yet (no dialogs from a script).
                let path = d.save(p.get("path").and_then(Value::as_str).map(PathBuf::from))?;
                Ok(json!({ "path": path.to_string_lossy() }))
            }
            _ => {
                drop(d);
                // Methods the host adds (the app's: screenshots, selection…).
                if let Some(r) = self.host.as_ref().and_then(|h| h.call(method, p)) {
                    return r;
                }
                let extra = self.host.as_ref().map(|h| h.methods()).unwrap_or_default();
                let all: Vec<&str> = METHODS.iter().copied().chain(extra.iter().map(String::as_str)).collect();
                Err(format!("Unknown method \"{method}\". Methods: {}.", all.join(", ")))
            }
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

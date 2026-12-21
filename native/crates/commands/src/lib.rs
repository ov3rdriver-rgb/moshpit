//! The command layer (L1; a port of packages/project's commands): every edit to a project is a named command
//! with a typed argument schema, run on a copy of the project, which is returned with the command's result. The
//! UI, undo, the CLI and the control API all go through `run_command`.
//!
//! The project is the JSON the TypeScript app holds in memory (key order kept, so saved files and freeze
//! signatures come out as the Electron app's). `tests/oracle.rs` replays every command the TypeScript tests run
//! (recorded by `pnpm --filter @moshpit/project oracle`) and checks the project after, the result or the error.

pub mod doc;
pub mod freeze;
pub mod js;
pub mod timing;

mod audio;
mod autoselect;
mod automation;
pub use automation::{MotionTarget, set_motion_target};
mod controls;
mod core;
pub use audio::{sound_frames, sound_room};
pub use core::{edge_room, media_frames};
mod editing;
mod envelopes;
mod graphs;
mod groups;
mod link;
mod macros;
mod native;
mod triggers;

pub use controls::source_label;
pub use audio::{audible_clips, locate_audio_clip, locate_audio_track};
pub use automation::{AUDIO_FEATURES, PRESETS, TargetDef, draw_steps, target_def, locate_auto_clip, pattern_uses, pattern_value, prune_patterns};
pub use doc::new_project;
pub use groups::group_of;
pub use editing::{TRANSITION_DIRS, TRANSITION_TYPES};
pub use macros::MAX_MACROS;

use js::*;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::OnceLock;

/// An argument's type (maps onto JSON Schema for the control API). Number bounds are NaN when open.
#[derive(Clone, Debug)]
pub enum Kind {
    Str,
    Num { min: f64, max: f64 },
    Int { min: f64, max: f64 },
    Bool,
    Enum(Vec<String>),
    /// Any JSON value; `shape` documents it.
    Json(&'static str),
}

#[derive(Clone, Debug)]
pub struct Arg {
    pub name: &'static str,
    pub kind: Kind,
    pub description: String,
    pub optional: bool,
}

pub type Apply = fn(&mut Value, &Value) -> R<Option<Value>>;

pub struct Command {
    pub name: &'static str,
    pub description: String,
    pub args: Vec<Arg>,
    apply: Apply,
}

/// No bound.
pub const NO: f64 = f64::NAN;

fn arg(name: &'static str, kind: Kind, d: impl Into<String>, optional: bool) -> Arg {
    Arg { name, kind, description: d.into(), optional }
}
pub(crate) fn str_(n: &'static str, d: &str) -> Arg {
    arg(n, Kind::Str, d, false)
}
pub(crate) fn str_opt(n: &'static str, d: &str) -> Arg {
    arg(n, Kind::Str, d, true)
}
pub(crate) fn int_(n: &'static str, d: &str, min: f64) -> Arg {
    arg(n, Kind::Int { min, max: NO }, d, false)
}
pub(crate) fn int_opt(n: &'static str, d: &str, min: f64) -> Arg {
    arg(n, Kind::Int { min, max: NO }, d, true)
}
pub(crate) fn num_(n: &'static str, d: &str, min: f64, max: f64) -> Arg {
    arg(n, Kind::Num { min, max }, d, false)
}
pub(crate) fn num_opt(n: &'static str, d: &str, min: f64, max: f64) -> Arg {
    arg(n, Kind::Num { min, max }, d, true)
}
pub(crate) fn bool_opt(n: &'static str, d: &str) -> Arg {
    arg(n, Kind::Bool, d, true)
}
pub(crate) fn enum_<S: AsRef<str>>(n: &'static str, d: &str, options: &[S]) -> Arg {
    arg(n, Kind::Enum(options.iter().map(|o| o.as_ref().to_string()).collect()), d, false)
}
pub(crate) fn enum_opt<S: AsRef<str>>(n: &'static str, d: &str, options: &[S]) -> Arg {
    arg(n, Kind::Enum(options.iter().map(|o| o.as_ref().to_string()).collect()), d, true)
}
pub(crate) fn json_(n: &'static str, d: &str, shape: &'static str) -> Arg {
    arg(n, Kind::Json(shape), d, false)
}
pub(crate) fn json_opt(n: &'static str, d: &str, shape: &'static str) -> Arg {
    arg(n, Kind::Json(shape), d, true)
}

#[derive(Default)]
pub(crate) struct Reg {
    list: Vec<Command>,
}

impl Reg {
    pub(crate) fn def(&mut self, name: &'static str, description: impl Into<String>, args: Vec<Arg>, apply: Apply) {
        self.list.retain(|c| c.name != name);
        self.list.push(Command { name, description: description.into(), args, apply });
    }
}

type Hook = fn(&Value, &mut Value, &str) -> R<()>;

struct Registry {
    list: Vec<Command>,
    by: HashMap<&'static str, usize>,
    /// The native app's own commands (not in TypeScript's registry): found by name, listed by `native_commands`.
    native: Vec<Command>,
    /// Run after every command, with the project before and the draft after (AFTER).
    after: Vec<Hook>,
}

fn registry() -> &'static Registry {
    static R: OnceLock<Registry> = OnceLock::new();
    R.get_or_init(|| {
        // In the TypeScript module order (COMMANDS' keys and the AFTER hooks come out in it).
        let mut r = Reg::default();
        core::register(&mut r);
        audio::register(&mut r);
        editing::register(&mut r);
        automation::register(&mut r);
        macros::register(&mut r);
        link::register(&mut r);
        groups::register(&mut r);
        triggers::register(&mut r);
        graphs::register(&mut r);
        controls::register(&mut r);
        let by = r.list.iter().enumerate().map(|(i, c)| (c.name, i)).collect();
        let mut n = Reg::default();
        native::register(&mut n);
        Registry { list: r.list, by, native: n.list, after: vec![macros::prune_macros, link::sync_links, envelopes::sync_envelopes, groups::group_twins] }
    })
}

/// Every command, in registration order.
pub fn commands() -> &'static [Command] {
    &registry().list
}

pub fn command(name: &str) -> Option<&'static Command> {
    let r = registry();
    r.by.get(name).map(|i| &r.list[*i]).or_else(|| r.native.iter().find(|c| c.name == name))
}

/// The native app's own commands (the comp's look), beside the ones TypeScript has.
pub fn native_commands() -> &'static [Command] {
    &registry().native
}

/// What one command does inside another (`COMMANDS[name].apply`): no validation and no hooks, but the lock check
/// that wraps the picture-clip edits.
pub(crate) fn apply(p: &mut Value, name: &str, a: Value) -> R<Option<Value>> {
    let c = command(name).ok_or_else(|| format!("Unknown command \"{name}\"."))?;
    editing::check_lock(p, name, &a)?;
    (c.apply)(p, &a)
}

fn validate(d: &Command, a: &Value) -> R<()> {
    for spec in &d.args {
        let k = spec.name;
        let Some(v) = a.get(k) else {
            if !spec.optional {
                return fail(format!("{}: missing argument \"{k}\".", d.name));
            }
            continue;
        };
        let bad = |why: String| fail(format!("{}: \"{k}\" {why}.", d.name));
        match &spec.kind {
            Kind::Str if !v.is_string() => return bad("must be a string".into()),
            Kind::Bool if !v.is_boolean() => return bad("must be true or false".into()),
            Kind::Enum(o) if !v.as_str().is_some_and(|s| o.iter().any(|x| x == s)) => return bad(format!("must be one of {}", o.join(", "))),
            Kind::Num { min, max } | Kind::Int { min, max } => {
                let Some(x) = v.as_f64() else { return bad("must be a number".into()) };
                if matches!(spec.kind, Kind::Int { .. }) && x.fract() != 0.0 {
                    return bad("must be a whole number".into());
                }
                if x < *min {
                    return bad(format!("must be at least {}", tn(*min)));
                }
                if x > *max {
                    return bad(format!("must be at most {}", tn(*max)));
                }
            }
            _ => {}
        }
    }
    if let Some(o) = a.as_object() {
        for k in o.keys() {
            if !d.args.iter().any(|x| x.name == k) {
                return fail(format!("{}: unknown argument \"{k}\".", d.name));
            }
        }
    }
    Ok(())
}

/// Commands a frozen track still takes: its mixer settings, its place in the stack, and freezing itself.
const FROZEN_OK: [&str; 5] = ["track.set", "track.move", "track.remove", "track.freeze", "track.flatten"];

/// The frozen picture track a command would edit (by its clip, clips, effect, track or automation target), if
/// any: such an edit wouldn't show (the frozen video plays instead), so it is refused until the track is unfrozen.
pub fn frozen_track_of<'a>(p: &'a Value, name: &str, a: &Value) -> Option<&'a Value> {
    if FROZEN_OK.contains(&name) {
        return None;
    }
    let tracks: Vec<&Value> = doc::comps(p).iter().flat_map(|c| arr(c, "tracks")).filter(|t| tru(t, "frozen")).collect();
    if tracks.is_empty() {
        return None;
    }
    let mut ids: Vec<&str> = vec![];
    if let Some(c) = so(a, "clip") {
        ids.push(c);
    }
    for c in arr(a, "clips") {
        if let Some(c) = c.as_str() {
            ids.push(c);
        }
    }
    let fx = so(a, "effect").or_else(|| a.get("target").and_then(|t| so(t, "effect")));
    let has_fx = |chain: &Vec<Value>| fx.is_some_and(|fx| chain.iter().any(|f| is(f, "id", fx)));
    tracks.into_iter().find(|t| {
        a.get("track").is_some_and(|x| x == &t["id"])
            || arr(t, "clips").iter().any(|k| ids.contains(&id(k)) || doc::clip_chains(k).into_iter().any(&has_fx))
            || has_fx(arr(t, "chain"))
    })
}

/// Run a command on a project: a new project (the input is untouched) and the command's result.
pub fn run_command(p: &Value, name: &str, args: &Value) -> R<(Value, Option<Value>)> {
    let d = command(name).ok_or_else(|| format!("Unknown command \"{name}\"."))?;
    let empty = Value::Object(Obj::new());
    let args = if args.is_object() { args } else { &empty };
    validate(d, args)?;
    if let Some(t) = frozen_track_of(p, name, args) {
        return fail(format!("{} is frozen.", s(t, "name")));
    }
    // Return tracks have no clips of their own.
    if name.starts_with("clip.") {
        if let Some(tid) = so(args, "track") {
            if let Some(t) = doc::comps(p).iter().flat_map(|c| arr(c, "tracks")).find(|x| is(x, "id", tid)) {
                if tru(t, "return") {
                    return fail(format!("{} is a return track: it has no clips of its own, it shows what is sent to it.", s(t, "name")));
                }
            }
        }
    }
    let mut draft = p.clone();
    editing::check_lock(&draft, name, args)?;
    let result = (d.apply)(&mut draft, args)?;
    for h in &registry().after {
        h(p, &mut draft, name)?;
    }
    Ok((draft, result))
}

/// A step's name for the undo history, from its command: `clip.rippleDelete` reads "Ripple delete clip", an added
/// effect names its kind, a changed setting its key.
pub fn step_name(name: &str, args: &Value) -> String {
    let (ns, verb) = name.split_once('.').unwrap_or(("", name));
    let noun = match ns {
        "auto" => "automation",
        "param" | "base" => "setting",
        "audio" => "sound",
        "fx" => "effect",
        x => x,
    };
    let mut words = String::new();
    for ch in verb.chars() {
        if ch.is_uppercase() {
            words.push(' ');
        }
        words.extend(ch.to_lowercase());
    }
    let words = format!("{}{}", words[..1].to_uppercase(), &words[1..]);
    // "Move clip" of automation is "Move automation clip".
    let part = [" clip", " track"].into_iter().find(|x| words.ends_with(x));
    let mut out = match (verb, part) {
        ("set", _) => format!("Change {noun}"),
        (_, Some(x)) => format!("{} {noun}{x}", &words[..words.len() - x.len()]),
        _ => format!("{words} {noun}"),
    };
    let detail = ["type", "key", "recipe", "name"].iter().find_map(|k| args.get(*k).and_then(Value::as_str));
    if let Some(d) = detail {
        out = format!("{out}: {d}");
    }
    out
}

/// A stack of projects for undo and redo: every command run through it can be undone.
#[derive(Default, Clone)]
pub struct History {
    pub undo: Vec<Value>,
    pub redo: Vec<Value>,
    /// What each step did (the command that made it), beside `undo` and `redo`.
    pub undo_names: Vec<String>,
    pub redo_names: Vec<String>,
    /// The most steps kept.
    pub limit: usize,
}

impl History {
    pub fn new(limit: usize) -> History {
        History { undo: vec![], redo: vec![], undo_names: vec![], redo_names: vec![], limit }
    }
    /// Run a command on `p`; on success `p` becomes the new project and the old one is kept for undo.
    pub fn run(&mut self, p: &mut Value, name: &str, args: &Value) -> R<Option<Value>> {
        let (next, result) = run_command(p, name, args)?;
        self.undo.push(std::mem::replace(p, next));
        self.undo_names.push(step_name(name, args));
        if self.limit > 0 && self.undo.len() > self.limit {
            self.undo.remove(0);
            self.undo_names.remove(0);
        }
        self.redo.clear();
        self.redo_names.clear();
        Ok(result)
    }
    pub fn undo(&mut self, p: &mut Value) -> bool {
        let Some(prev) = self.undo.pop() else { return false };
        self.redo.push(std::mem::replace(p, prev));
        self.redo_names.push(self.undo_names.pop().unwrap_or_default());
        true
    }
    pub fn redo(&mut self, p: &mut Value) -> bool {
        let Some(next) = self.redo.pop() else { return false };
        self.undo.push(std::mem::replace(p, next));
        self.undo_names.push(self.redo_names.pop().unwrap_or_default());
        true
    }
}

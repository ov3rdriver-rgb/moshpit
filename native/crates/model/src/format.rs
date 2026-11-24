//! The .mosh file: versioned JSON, with a migration for every schema change (a port of
//! packages/project/src/format.ts). Old files always open.

use crate::types::{EffectInstance, Obj, Project, SeedMode, Tempo};
use serde_json::{Value, json};
use std::fmt;

pub const PROJECT_VERSION: u32 = 6;

#[derive(Debug, Clone, PartialEq)]
pub struct FormatError(pub String);

impl fmt::Display for FormatError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for FormatError {}

fn err<T>(m: impl Into<String>) -> Result<T, FormatError> {
    Err(FormatError(m.into()))
}

/// What the engine knows about effects, so loading can drop unknown ones and fill params added since a file
/// was saved (`cleanChain`). The engine implements it; `KeepAll` leaves params as they are.
pub trait Resolver {
    fn knows(&self, effect_type: &str) -> bool;
    /// Stored values merged over the schema's defaults, unknown keys dropped, numbers clamped.
    fn effect_params(&self, effect_type: &str, values: &Obj) -> Obj;
    /// An effect replaced by another since a file was written: the new type and its settings (None: as it is).
    fn upgrade(&self, effect_type: &str, values: &Obj) -> Option<(String, Obj)> {
        let _ = (effect_type, values);
        None
    }
    fn base_params(&self, values: &Obj) -> Obj;
}

/// A resolver that knows every effect and changes nothing.
pub struct KeepAll;
impl Resolver for KeepAll {
    fn knows(&self, _: &str) -> bool {
        true
    }
    fn effect_params(&self, _: &str, v: &Obj) -> Obj {
        v.clone()
    }
    fn base_params(&self, v: &Obj) -> Obj {
        v.clone()
    }
}

// ---------- JavaScript object spreads, on JSON objects ----------

fn obj(v: &Value) -> Obj {
    v.as_object().cloned().unwrap_or_default()
}
fn arr(v: Option<&Value>) -> Vec<Value> {
    v.and_then(Value::as_array).cloned().unwrap_or_default()
}
/// `{ ...o, k: v }`: o's keys in order, then k set (in place if o had it).
fn with(mut o: Obj, k: &str, v: Value) -> Obj {
    o.insert(k.into(), v);
    o
}
/// `{ ...defaults, ...o }`: the defaults' keys first, each overwritten (in place) by o's.
fn defaults_then(defaults: Obj, o: &Obj) -> Obj {
    let mut out = defaults;
    for (k, v) in o {
        out.insert(k.clone(), v.clone());
    }
    out
}
fn map_list(p: &Obj, key: &str, f: impl Fn(&Obj) -> Obj) -> Value {
    Value::Array(arr(p.get(key)).iter().map(|v| Value::Object(f(&obj(v)))).collect())
}

/// MIGRATIONS[n] upgrades a version-n file to n+1.
fn migration(from: u32, p: &Obj) -> Option<Obj> {
    Some(match from {
        // v2: comps gain fps and frames (stills are one frame); clip sources become {media, in}.
        1 => with(
            p.clone(),
            "comps",
            map_list(p, "comps", |c| {
                let c2 = with(with(c.clone(), "fps", json!(30)), "frames", json!(1));
                with(
                    c2,
                    "tracks",
                    map_list(c, "tracks", |t| {
                        with(
                            t.clone(),
                            "clips",
                            map_list(t, "clips", |cl| {
                                let s: Vec<Value> = arr(cl.get("sources")).into_iter().map(|m| json!({ "media": m })).collect();
                                with(cl.clone(), "sources", Value::Array(s))
                            }),
                        )
                    }),
                )
            }),
        ),
        // v3: the timeline. Tracks get blend/opacity/mute/solo, clips start and length (the single v2 clip spans
        // the comp), comps a final chain, and the project a tempo, markers and a main comp.
        2 => {
            let mut o = p.clone();
            match arr(p.get("comps")).first().and_then(|c| c.get("id")).cloned() {
                Some(id) => {
                    o.insert("mainComp".into(), id);
                }
                // `mainComp: undefined`: JSON drops it.
                None => {
                    o.shift_remove("mainComp");
                }
            }
            o.insert("tempo".into(), json!({ "bpm": 120, "offset": 0, "beatsPerBar": 4 }));
            o.insert("markers".into(), json!([]));
            let comps = map_list(p, "comps", |c| {
                let frames = c.get("frames").cloned().unwrap_or(Value::Null);
                let c2 = with(c.clone(), "finalChain", json!([]));
                let tracks: Vec<Value> = arr(c.get("tracks"))
                    .iter()
                    .enumerate()
                    .map(|(i, t)| {
                        let t = obj(t);
                        let d = json!({ "name": format!("Track {}", i + 1), "blend": "normal", "opacity": 1, "mute": false, "solo": false });
                        let t2 = defaults_then(obj(&d), &t);
                        let clips = map_list(&t, "clips", |cl| {
                            let mut d = Obj::new();
                            d.insert("start".into(), json!(0));
                            d.insert("length".into(), frames.clone());
                            defaults_then(d, cl)
                        });
                        Value::Object(with(t2, "clips", clips))
                    })
                    .collect();
                with(c2, "tracks", Value::Array(tracks))
            });
            o.insert("comps".into(), comps);
            o
        }
        // v4: clips have a kind. Everything before was a container, so existing clips become mosh clips.
        3 => with(
            p.clone(),
            "comps",
            map_list(p, "comps", |c| {
                with(
                    c.clone(),
                    "tracks",
                    map_list(c, "tracks", |t| {
                        with(t.clone(), "clips", map_list(t, "clips", |cl| defaults_then(obj(&json!({ "kind": "mosh" })), cl)))
                    }),
                )
            }),
        ),
        // v5: comps gain audio tracks (none in older files).
        4 => with(p.clone(), "comps", map_list(p, "comps", |c| defaults_then(obj(&json!({ "audio": [] })), c))),
        // v6: automation tracks per comp, and the project's shared automation patterns.
        5 => with(
            with(p.clone(), "patterns", json!({})),
            "comps",
            map_list(p, "comps", |c| defaults_then(obj(&json!({ "automation": [] })), c)),
        ),
        _ => return None,
    })
}

/// Upgrade a parsed file to the current version (`migrate`). Refuses non-projects and newer files.
pub fn migrate(raw: &Value) -> Result<Value, FormatError> {
    let Some(p) = raw.as_object().filter(|o| o.get("app") == Some(&json!("moshpit"))) else {
        return err("That file is not a Moshpit project.");
    };
    let v = p.get("version").and_then(Value::as_f64).unwrap_or(f64::NAN);
    if !(v.is_finite() && v.fract() == 0.0 && v >= 0.0) {
        return err("That project has no valid version.");
    }
    if v > PROJECT_VERSION as f64 {
        return err(format!("That project was saved by a newer Moshpit (format {v}). Update the app to open it."));
    }
    let mut v = v as u32;
    let mut p = p.clone();
    while v < PROJECT_VERSION {
        let Some(next) = migration(v, &p) else {
            return err(format!("No migration from project format {v}."));
        };
        v += 1;
        p = with(next, "version", json!(v));
    }
    Ok(Value::Object(p))
}

fn clean_chain(chain: Vec<EffectInstance>, r: &dyn Resolver) -> Vec<EffectInstance> {
    chain
        .into_iter()
        .map(|mut f| {
            if let Some((kind, params)) = r.upgrade(&f.kind, &f.params) {
                f.kind = kind;
                f.params = params;
            }
            f
        })
        .filter(|f| r.knows(&f.kind))
        .map(|mut f| {
            f.params = r.effect_params(&f.kind, &f.params);
            f
        })
        .collect()
}

/// A graph's stacks and mixes cleaned like a clip's chain and base (`cleanGraph`).
fn clean_graph(g: &Value, r: &dyn Resolver) -> Value {
    let g = obj(g);
    let nodes: Vec<Value> = arr(g.get("nodes"))
        .into_iter()
        .map(|n| {
            let mut n = obj(&n);
            match n.get("kind").and_then(Value::as_str) {
                Some("stack") => {
                    let chain: Vec<EffectInstance> = serde_json::from_value(n.get("chain").cloned().unwrap_or(json!([]))).unwrap_or_default();
                    n.insert("chain".into(), serde_json::to_value(clean_chain(chain, r)).unwrap());
                }
                Some("mix") => {
                    let b = r.base_params(&obj(n.get("base").unwrap_or(&Value::Null)));
                    n.insert("base".into(), Value::Object(b));
                }
                _ => {}
            }
            Value::Object(n)
        })
        .collect();
    json!({ "nodes": nodes, "edges": g.get("edges").cloned().unwrap_or(json!([])) })
}

/// Parse a project file (`fromFile`). `abs` maps a stored media path to an absolute one.
pub fn from_file(text: &str, abs: &dyn Fn(&str) -> String, r: &dyn Resolver) -> Result<Project, FormatError> {
    let raw: Value = serde_json::from_str(text).map_err(|e| FormatError(format!("That file is not valid JSON: {e}")))?;
    from_value(&raw, abs, r)
}

pub fn from_value(raw: &Value, abs: &dyn Fn(&str) -> String, r: &dyn Resolver) -> Result<Project, FormatError> {
    let mut f = obj(&migrate(raw)?);
    if arr(f.get("comps")).is_empty() {
        return err("That project has no composition.");
    }
    // Shape what the typed model needs; everything else rides along untouched.
    let main = f.get("mainComp").cloned().unwrap_or(Value::Null);
    let tempo = defaults_then(obj(&serde_json::to_value(Tempo::default()).unwrap()), &obj(f.get("tempo").unwrap_or(&Value::Null)));
    f.insert("tempo".into(), Value::Object(tempo));
    f.insert("mainComp".into(), if main.is_string() { main } else { json!("") });
    let mut p: Project = serde_json::from_value(Value::Object(f.clone())).map_err(|e| FormatError(format!("That project can't be read: {e}")))?;
    if !p.comps.iter().any(|c| c.id == p.main_comp) {
        p.main_comp = p.comps[0].id.clone();
    }
    for m in &mut p.media {
        // v2 stored a proxy path; proxies now live in the app's cache.
        if let Some(v) = &mut m.video {
            v.shift_remove("proxy");
        }
        if let Some(path) = &m.path {
            m.path = Some(abs(path));
        }
    }
    for c in &mut p.comps {
        c.final_chain = clean_chain(std::mem::take(&mut c.final_chain), r);
        if let Some(g) = c.extra.get("finalGraph").cloned() {
            c.extra.insert("finalGraph".into(), clean_graph(&g, r));
        }
        for t in &mut c.tracks {
            if let Some(ch) = t.chain.take() {
                t.chain = Some(if ch.is_empty() { ch } else { clean_chain(ch, r) });
            }
            for k in &mut t.clips {
                k.base = r.base_params(&k.base);
                k.chain = clean_chain(std::mem::take(&mut k.chain), r);
                if let Some(g) = k.extra.get("graph").cloned() {
                    k.extra.insert("graph".into(), clean_graph(&g, r));
                }
            }
        }
    }
    if p.controls.as_ref().is_some_and(|c| c.is_empty()) {
        p.controls = None;
    }
    Ok(p)
}

/// The file form (`toFile`). `rel` maps an absolute media path to the path stored in the file.
pub fn to_file(p: &Project, rel: &dyn Fn(&str) -> String) -> Value {
    let mut p = p.clone();
    for m in &mut p.media {
        if let Some(path) = &m.path {
            m.path = Some(rel(path));
        }
    }
    let body = serde_json::to_value(&p).unwrap();
    let mut o = Obj::new();
    o.insert("app".into(), json!("moshpit"));
    o.insert("version".into(), json!(PROJECT_VERSION));
    o.insert("mainComp".into(), body["mainComp"].clone());
    o.insert("patterns".into(), body["patterns"].clone());
    if p.controls.as_ref().is_some_and(|c| !c.is_empty()) {
        o.insert("controls".into(), body["controls"].clone());
    }
    for k in ["media", "comps", "tempo", "markers"] {
        o.insert(k.into(), body[k].clone());
    }
    for k in ["presets", "modulators", "routings"] {
        o.insert(k.into(), json!([]));
    }
    Value::Object(o)
}

/// A new instance's seed mode when a file left it out.
pub fn default_seed_mode() -> SeedMode {
    SeedMode::fixed()
}

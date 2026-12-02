//! The command layer against the TypeScript one: every command the project tests and the extra scenarios run
//! (recorded by `pnpm --filter @moshpit/project oracle` into tests/oracle/*.json) is replayed from the project it
//! started on, with the same ids, and must give the same project (byte for byte, key order included), the same
//! result, or the same error message. `ORACLE_ONLY=<command>` filters; failures print the first difference.

use serde_json::Value;
use std::path::Path;

fn first_diff(a: &Value, b: &Value, path: &str) -> Option<String> {
    match (a, b) {
        (Value::Object(x), Value::Object(y)) => {
            let (kx, ky): (Vec<_>, Vec<_>) = (x.keys().collect(), y.keys().collect());
            for k in x.keys() {
                match y.get(k) {
                    None => return Some(format!("{path}/{k}: only in native ({})", short(&x[k]))),
                    Some(v) => {
                        if let Some(d) = first_diff(&x[k], v, &format!("{path}/{k}")) {
                            return Some(d);
                        }
                    }
                }
            }
            if let Some(k) = y.keys().find(|k| !x.contains_key(*k)) {
                return Some(format!("{path}/{k}: only in TypeScript ({})", short(&y[k])));
            }
            (kx != ky).then(|| format!("{path}: key order {kx:?} vs {ky:?}"))
        }
        (Value::Array(x), Value::Array(y)) => {
            for (i, (p, q)) in x.iter().zip(y).enumerate() {
                if let Some(d) = first_diff(p, q, &format!("{path}/{i}")) {
                    return Some(d);
                }
            }
            (x.len() != y.len()).then(|| format!("{path}: {} items vs {}", x.len(), y.len()))
        }
        _ => (serde_json::to_string(a).unwrap() != serde_json::to_string(b).unwrap()).then(|| format!("{path}: {} vs {}", short(a), short(b))),
    }
}

fn short(v: &Value) -> String {
    let s = serde_json::to_string(v).unwrap();
    if s.len() > 160 { format!("{}…", &s[..s.char_indices().nth(160).map_or(s.len(), |(i, _)| i)]) } else { s }
}

/// The registry matches TypeScript's: the same commands in the same order, descriptions and argument schemas.
#[test]
fn typescript_registry() {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/oracle/registry.json");
    let want: Vec<Value> = serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap();
    let got = commands::commands();
    let names = |v: Vec<&str>| v.join(",");
    assert_eq!(names(got.iter().map(|c| c.name).collect()), names(want.iter().map(|c| c["name"].as_str().unwrap()).collect()));
    let mut bad = vec![];
    for (c, w) in got.iter().zip(&want) {
        if c.description != w["description"].as_str().unwrap() && !REWORDED.contains(&c.name) {
            bad.push(format!("{}: description {:?} vs {}", c.name, c.description, w["description"]));
        }
        let wargs = w["args"].as_object().unwrap();
        let (gk, wk): (Vec<&str>, Vec<&str>) = (c.args.iter().map(|a| a.name).collect(), wargs.keys().map(String::as_str).collect());
        if gk != wk {
            bad.push(format!("{}: args {gk:?} vs {wk:?}", c.name));
            continue;
        }
        for a in &c.args {
            let s = &wargs[a.name];
            let bound = |k: &str| s.get(k).and_then(Value::as_f64).unwrap_or(f64::NAN);
            let same_bound = |x: f64, k: &str| (x.is_nan() && bound(k).is_nan()) || x == bound(k);
            let kind_ok = match &a.kind {
                commands::Kind::Str => s["type"] == "string",
                commands::Kind::Bool => s["type"] == "boolean",
                commands::Kind::Num { min, max } => s["type"] == "number" && same_bound(*min, "min") && same_bound(*max, "max"),
                commands::Kind::Int { min, max } => s["type"] == "integer" && same_bound(*min, "min") && same_bound(*max, "max"),
                commands::Kind::Enum(o) => s["type"] == "enum" && s["options"].as_array().is_some_and(|w| w.iter().map(|x| x.as_str().unwrap()).eq(o.iter().map(String::as_str).filter(|k| !engine::effects::native_only(k)))),
                commands::Kind::Json(shape) => s["type"] == "json" && s["shape"] == *shape,
            };
            if !kind_ok || a.description != s["description"].as_str().unwrap() || a.optional != s.get("optional").and_then(Value::as_bool).unwrap_or(false) {
                bad.push(format!("{}.{}: {:?} {:?} optional {} vs {s}", c.name, a.name, a.kind, a.description, a.optional));
            }
        }
    }
    for b in &bad {
        println!("  {b}");
    }
    assert!(bad.is_empty(), "{} registry differences", bad.len());
}

#[test]
fn typescript_commands() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/oracle");
    let only = std::env::var("ORACLE_ONLY").ok();
    let (mut total, mut failed) = (0, vec![]);
    let mut names = std::collections::BTreeSet::new();
    let mut files: Vec<_> = std::fs::read_dir(&dir).expect("tests/oracle: run pnpm --filter @moshpit/project oracle").flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "json") && !p.ends_with("registry.json")).collect();
    files.sort();
    for file in files {
        let recs: Vec<Value> = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        let label = file.file_stem().unwrap().to_string_lossy().into_owned();
        for (i, r) in recs.iter().enumerate() {
            let name = r["name"].as_str().unwrap();
            if only.as_deref().is_some_and(|o| o != name) {
                continue;
            }
            names.insert(name.to_string());
            total += 1;
            let before = match r.get("from").and_then(Value::as_u64) {
                Some(j) => &recs[j as usize]["after"],
                None => &r["before"],
            };
            model::ids::counting(Some(r["ids"].as_u64().unwrap()));
            let got = commands::run_command(before, name, &r["args"]);
            model::ids::counting(None);
            let what = format!("{label}#{i} {name} {}", short(&r["args"]));
            if LENGTH_CHANGED.contains(&format!("{label}#{i}").as_str()) {
                continue;
            }
            match (got, r.get("error")) {
                (Err(e), Some(want)) => {
                    if want.as_str() != Some(e.as_str()) {
                        failed.push(format!("{what}: error {e:?}, TypeScript {want}"));
                    }
                }
                (Err(e), None) => failed.push(format!("{what}: error {e:?}, TypeScript succeeded")),
                (Ok(_), Some(want)) => failed.push(format!("{what}: succeeded, TypeScript failed with {want}")),
                (Ok((after, result)), None) => {
                    let (mut after, mut want) = (after, r["after"].clone());
                    changed_on_purpose(&mut after);
                    changed_on_purpose(&mut want);
                    if let Some(d) = first_diff(&after, &want, "") {
                        failed.push(format!("{what}: {d}"));
                    } else if result.as_ref() != r.get("result") {
                        failed.push(format!("{what}: result {} vs {}", result.as_ref().map_or("undefined".into(), short), r.get("result").map_or("undefined".into(), short)));
                    }
                }
            }
        }
    }
    let missing: Vec<&str> = commands::commands().iter().map(|c| c.name).filter(|n| !names.contains(*n)).collect();
    println!("{total} commands replayed ({} kinds), {} differ; not covered: {missing:?}", names.len(), failed.len());
    for f in failed.iter().take(40) {
        println!("  {f}");
    }
    assert!(failed.is_empty(), "{} of {total} commands differ from TypeScript", failed.len());
}

/// Commands whose description changed with what they do (DECISIONS.md).
const REWORDED: &[&str] = &["comp.set"];

/// Recorded commands whose result changed on purpose: a comp's length no longer cuts or deletes its clips, nor
/// stretches the ones that ran to the old end (DECISIONS.md, 2026-12-02). These change a comp's length (directly,
/// or growing it to fit a pasted or duplicated clip) where TypeScript reshaped the clips.
const LENGTH_CHANGED: &[&str] = &["project#8", "project#225", "commands#232"];

/// Effects changed on purpose since the native app took over (DECISIONS.md): their settings are left out of the
/// comparison (the Tracking overlay, the Blob tracker that replaced its blob mode, and ASCII, now Glyphs).
fn changed_on_purpose(v: &mut Value) {
    match v {
        Value::Object(o) => {
            if matches!(o.get("type").and_then(Value::as_str), Some("tracker" | "blobs")) && o.contains_key("params") {
                o.insert("type".into(), Value::from("tracker"));
                o.remove("params");
            }
            if o.get("type").and_then(Value::as_str).is_some_and(|t| engine::effects::CHANGED.contains(&t)) && o.contains_key("params") {
                o.remove("params");
            }
            for x in o.values_mut() {
                changed_on_purpose(x);
            }
        }
        Value::Array(a) => a.iter_mut().for_each(changed_on_purpose),
        _ => {}
    }
}

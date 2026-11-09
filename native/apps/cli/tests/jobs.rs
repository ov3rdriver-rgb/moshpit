//! `cli variations`, `cli batch`, `cli render --range` and `--watch`, and `cli mcp` over `cli serve`, end to end.

use engine::io::load_png;
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn dir(name: &str) -> PathBuf {
    let d = root().join("../../target/cli-test/jobs").join(name);
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn run(args: &[&str]) -> (bool, String) {
    let o = Command::new(env!("CARGO_BIN_EXE_cli")).env("MOSHPIT_VISION", "off").args(args).output().unwrap();
    (o.status.success(), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
}

/// The comp fixture with its media made absolute, written into `d`.
fn project(d: &PathBuf) -> PathBuf {
    let mut p: Value = serde_json::from_str(&std::fs::read_to_string(root().join("tests/fixtures/comp.mosh")).unwrap()).unwrap();
    for m in p["media"].as_array_mut().unwrap() {
        let rel = m["path"].as_str().unwrap().to_string();
        m["path"] = json!(root().join("tests/fixtures").join(rel).canonicalize().unwrap().to_string_lossy());
    }
    let path = d.join("p.mosh");
    std::fs::write(&path, serde_json::to_string(&p).unwrap()).unwrap();
    path
}

fn sources() -> PathBuf {
    root().join("../../../packages/engine/test/goldens/sources")
}

#[test]
fn variations_spread_seeds_and_repeat() {
    let d = dir("variations");
    let p = project(&d);
    let seed = serde_json::from_str::<Value>(&std::fs::read_to_string(&p).unwrap()).unwrap()["comps"][0]["seed"].as_f64().unwrap();
    let out = d.join("v");
    let (ok, log) = run(&["variations", p.to_str().unwrap(), "-n", "3", "-o", out.to_str().unwrap(), "--size", "128"]);
    assert!(ok, "{log}");
    let names: Vec<String> = (0..3).map(|i| format!("variation-{}.png", (seed + i as f64 * 7919.0) % 1_000_000.0)).collect();
    let imgs: Vec<_> = names.iter().map(|n| load_png(out.join(n)).unwrap_or_else(|e| panic!("{n}: {e}\n{log}"))).collect();
    assert_eq!(imgs[0].width.max(imgs[0].height), 128);
    assert_ne!(imgs[0].data, imgs[1].data, "different seeds, different pictures");
    // The first is the comp's own seed: the same as rendering the project.
    let plain = d.join("plain.png");
    assert!(run(&["render", p.to_str().unwrap(), "-o", plain.to_str().unwrap(), "--size", "128"]).0);
    assert_eq!(load_png(&plain).unwrap().data, imgs[0].data);
    // A run repeats.
    let again = d.join("again");
    assert!(run(&["variations", p.to_str().unwrap(), "-n", "2", "-o", again.to_str().unwrap(), "--size", "128"]).0);
    assert_eq!(load_png(again.join(&names[1])).unwrap().data, imgs[1].data);
    let (ok, log) = run(&["variations", p.to_str().unwrap(), "-n", "2", "-o", out.to_str().unwrap(), "--comp", "nope"]);
    assert!(!ok && log.contains("No comp"), "{log}");
}

#[test]
fn batch_runs_a_folder_through_a_recipe() {
    let d = dir("batch");
    let out = d.join("out");
    let (ok, log) = run(&["batch", "--recipe", "classic mosh", "--in", sources().to_str().unwrap(), "-o", out.to_str().unwrap(), "--variations", "2", "--size", "96"]);
    assert!(ok, "{log}");
    assert!(log.contains("3 images × 2"), "{log}");
    for stem in ["src0", "src1", "src2"] {
        for i in 1..=2 {
            let f = load_png(out.join(format!("{stem}-{i}.png"))).unwrap();
            assert_eq!(f.width.max(f.height), 96);
        }
    }
    assert!(!out.join("src0-3.png").exists());
    assert_ne!(load_png(out.join("src0-1.png")).unwrap().data, load_png(out.join("src0-2.png")).unwrap().data, "the takes differ");
    let (ok, log) = run(&["batch", "--recipe", "nope", "--in", sources().to_str().unwrap(), "-o", out.to_str().unwrap()]);
    assert!(!ok && log.contains("No recipe") && log.contains("Classic mosh"), "{log}");
    let empty = d.join("empty");
    std::fs::create_dir_all(&empty).unwrap();
    let (ok, log) = run(&["batch", "--recipe", "classic mosh", "--in", empty.to_str().unwrap(), "-o", out.to_str().unwrap()]);
    assert!(!ok && log.contains("No images"), "{log}");
}

#[test]
fn range_and_watch() {
    let d = dir("watch");
    let p = project(&d);
    // --range <in>-<out>: frames, the end exclusive (the fixture comp is one frame long: 0-1).
    let seq = d.join("seq_%03d.png");
    let (ok, log) = run(&["render", p.to_str().unwrap(), "-o", seq.to_str().unwrap(), "--range", "0-1", "--size", "64"]);
    assert!(ok, "{log}");
    assert!(d.join("seq_001.png").exists() && !d.join("seq_002.png").exists());
    assert!(!run(&["render", p.to_str().unwrap(), "-o", seq.to_str().unwrap(), "--range", "zero"]).0);

    // --watch renders, waits, and renders again when the project changes.
    let out = d.join("w.png");
    let mut child = Command::new(env!("CARGO_BIN_EXE_cli"))
        .env("MOSHPIT_VISION", "off")
        .args(["render", p.to_str().unwrap(), "-o", out.to_str().unwrap(), "--size", "64", "--watch"])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let (tx, rx) = mpsc::channel();
    let stdout = child.stdout.take().unwrap();
    std::thread::spawn(move || {
        for l in BufReader::new(stdout).lines().map_while(Result::ok) {
            let _ = tx.send(l);
        }
    });
    let wait_for = |what: &str| {
        let t = Instant::now();
        while t.elapsed() < Duration::from_secs(60) {
            if let Ok(l) = rx.recv_timeout(Duration::from_millis(200))
                && l.contains(what)
            {
                return;
            }
        }
        panic!("no \"{what}\" from --watch");
    };
    wait_for("watching");
    let first = load_png(&out).unwrap();
    let mut json: Value = serde_json::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap();
    json["comps"][0]["seed"] = json!(json["comps"][0]["seed"].as_f64().unwrap() + 1.0);
    std::fs::write(&p, serde_json::to_string(&json).unwrap()).unwrap();
    wait_for("p.mosh changed");
    wait_for("watching");
    let _ = child.kill();
    assert_ne!(load_png(&out).unwrap().data, first.data, "the new seed was rendered");
}

#[test]
fn mcp_drives_a_serve_session() {
    let d = dir("mcp");
    let control = d.join("control.json");
    let imgs: Vec<String> = ["src0.png", "src1.png"].iter().map(|f| sources().join(f).to_string_lossy().into_owned()).collect();
    let mut serve = Command::new(env!("CARGO_BIN_EXE_cli")).env("MOSHPIT_CONTROL_FILE", &control).args(["serve", "--new"]).args(&imgs).stdout(Stdio::null()).spawn().unwrap();
    let t = Instant::now();
    while !control.exists() && t.elapsed() < Duration::from_secs(20) {
        std::thread::sleep(Duration::from_millis(100));
    }
    let mut mcp = Command::new(env!("CARGO_BIN_EXE_cli")).env("MOSHPIT_CONTROL_FILE", &control).arg("mcp").stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let mut stdin = mcp.stdin.take().unwrap();
    let mut lines = BufReader::new(mcp.stdout.take().unwrap()).lines();
    let mut ask = |id: u64, method: &str, params: Value| -> Value {
        writeln!(stdin, "{}", json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params })).unwrap();
        let r: Value = serde_json::from_str(&lines.next().unwrap().unwrap()).unwrap();
        assert_eq!(r["id"], json!(id));
        r
    };
    let init = ask(1, "initialize", json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "test", "version": "1" } }));
    assert_eq!(init["result"]["serverInfo"]["name"], "moshpit");
    let tools = ask(2, "tools/list", json!({}));
    let names: Vec<&str> = tools["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
    for n in ["get_state", "render_frame", "cmd_effect_add", "cmd_clip_split"] {
        assert!(names.contains(&n), "{n} in {names:?}");
    }
    let state = ask(3, "tools/call", json!({ "name": "get_state", "arguments": {} }));
    let st: Value = serde_json::from_str(state["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    let clip = st["comps"][0]["tracks"][0]["clips"][0]["id"].clone();
    let added = ask(4, "tools/call", json!({ "name": "cmd_effect_add", "arguments": { "target": clip, "type": "noise" } }));
    assert!(added["result"]["isError"].is_null(), "{added}");
    let shot = ask(5, "tools/call", json!({ "name": "render_frame", "arguments": { "size": 64 } }));
    assert_eq!(shot["result"]["content"][0]["type"], "image");
    assert_eq!(shot["result"]["content"][0]["mimeType"], "image/png");
    let bad = ask(6, "tools/call", json!({ "name": "set_param", "arguments": { "effect": "fx_missing", "key": "rx", "value": 1 } }));
    assert_eq!(bad["result"]["isError"], true);
    drop(stdin);
    let _ = mcp.wait();
    let _ = serve.kill();
}

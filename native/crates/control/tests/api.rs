//! The control API's methods and JSON-RPC handling, with a stand-in renderer.

use control::{Control, Doc, Renderer, server::answer};
use serde_json::{Value, json};
use std::path::Path;

struct Flat;
impl Renderer for Flat {
    fn render(&self, _: &model::Project, _: &str, _: f64, long_side: f64) -> Result<engine::Frame, String> {
        let s = long_side as usize;
        Ok(engine::Frame::from_data(s, s / 2, vec![200; s * (s / 2) * 4]))
    }
}

fn ctl() -> Control {
    let img = json!({ "id": "img", "name": "a.png", "hash": "h", "width": 400, "height": 300, "origin": "file", "path": "/a.png" });
    Control::new(Doc::new(commands::new_project(vec![img]), None), Box::new(Flat))
}

fn rpc(c: &Control, method: &str, params: Value) -> Value {
    serde_json::from_str(&answer(c, &json!({ "jsonrpc": "2.0", "id": 7, "method": method, "params": params }).to_string()).unwrap()).unwrap()
}

#[test]
fn commands_list_as_the_typescript_registry() {
    let want: Vec<Value> = serde_json::from_str(&std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../commands/tests/oracle/registry.json")).unwrap()).unwrap();
    let mut got = ctl().call("commands", &json!({})).unwrap();
    // Some TypeScript specs leave `optional: false` out.
    let norm = |v: &mut Value| {
        for c in v.as_array_mut().unwrap() {
            for (_, a) in c["args"].as_object_mut().unwrap() {
                if a["optional"] == false {
                    a.as_object_mut().unwrap().shift_remove("optional");
                }
            }
        }
    };
    let mut want = Value::Array(want);
    norm(&mut got);
    // The native-only effects (engine::effects::modes) are offered too; TypeScript doesn't have them.
    for c in got.as_array_mut().unwrap() {
        for (_, a) in c["args"].as_object_mut().unwrap() {
            if let Some(o) = a.get_mut("options").and_then(Value::as_array_mut) {
                o.retain(|k| !k.as_str().is_some_and(engine::effects::native_only));
            }
        }
    }
    norm(&mut want);
    // Reworded with what it does (DECISIONS.md: a comp's length leaves its clips alone).
    for (g, w) in got.as_array_mut().unwrap().iter_mut().zip(want.as_array_mut().unwrap().iter_mut()) {
        if g["name"] == "comp.set" && w["name"] == "comp.set" {
            w["description"] = g["description"].clone();
        }
    }
    assert!(got == want, "{}", serde_json::to_string(&got).unwrap().chars().zip(serde_json::to_string(&want).unwrap().chars()).position(|(a, b)| a != b).map_or("lengths differ".into(), |i| format!("first difference at char {i}")));
}

#[test]
fn methods_edit_render_and_undo() {
    let c = ctl();
    let st = c.call("state", &json!({})).unwrap();
    let clip = st["comps"][0]["tracks"][0]["clips"][0]["id"].clone();
    let fx = c.call("run", &json!({ "name": "effect.add", "args": { "target": clip, "type": "rgb" } })).unwrap();
    c.call("setParam", &json!({ "effect": fx, "key": "rx", "value": 77 })).unwrap();
    let chain = c.call("state", &json!({})).unwrap()["comps"][0]["tracks"][0]["clips"][0]["chain"].clone();
    assert_eq!(chain.as_array().unwrap().iter().find(|f| f["id"] == fx).unwrap()["params"]["rx"], 77);
    assert_eq!(c.call("state", &json!({})).unwrap()["dirty"], true);
    // Without a clip, the recipe goes to the clip under the playhead.
    c.call("loadRecipe", &json!({ "recipe": "VHS melt" })).unwrap();
    let r = c.call("render", &json!({ "size": 64 })).unwrap();
    assert_eq!((r["width"].as_u64(), r["height"].as_u64()), (Some(64), Some(32)));
    assert!(r["png"].as_str().unwrap().starts_with("iVBORw0KGgo"));
    assert_eq!(c.call("undo", &json!({})).unwrap(), true);
    assert_eq!(c.call("undo", &json!({})).unwrap(), true);
    assert_eq!(c.call("undo", &json!({})).unwrap(), true);
    assert_eq!(c.call("undo", &json!({})).unwrap(), false);
    assert_eq!(c.call("redo", &json!({})).unwrap(), true);
    assert_eq!(c.call("save", &json!({})).unwrap_err(), "The project has no file yet: pass path.");
    assert!(c.call("trigger", &json!({ "action": "toggle", "effect": "fx_nope" })).unwrap_err().starts_with("No effect fx_nope"));
}

#[test]
fn json_rpc_framing() {
    let c = ctl();
    let bad: Value = serde_json::from_str(&answer(&c, "{nope").unwrap()).unwrap();
    assert_eq!(bad["error"]["code"], -32700);
    assert_eq!(answer(&c, r#"{"jsonrpc":"2.0","method":"state"}"#), None, "notifications get no reply");
    let r = rpc(&c, "nope", json!({}));
    assert_eq!(r["id"], 7);
    assert!(r["error"]["message"].as_str().unwrap().starts_with("Unknown method \"nope\". Methods: commands, run, state"));
    let r = rpc(&c, "run", json!({ "name": "clip.move", "args": { "clip": "x" } }));
    assert_eq!(r["error"]["message"], "clip.move: missing argument \"start\".");
    let r: Value = serde_json::from_str(&answer(&c, r#"{"jsonrpc":"2.0","id":"a"}"#).unwrap()).unwrap();
    assert_eq!(r["error"]["code"], -32600);
    assert_eq!(rpc(&c, "pause", json!({}))["result"], Value::Null);
}

#[test]
fn base64_pads() {
    assert_eq!(control::base64(b""), "");
    assert_eq!(control::base64(b"f"), "Zg==");
    assert_eq!(control::base64(b"fo"), "Zm8=");
    assert_eq!(control::base64(b"foobar"), "Zm9vYmFy");
}

#[test]
fn media_paths_are_written_relative_to_the_project() {
    use std::path::Path;
    assert_eq!(control::relative(Path::new("C:/p/proj"), Path::new("C:/p/proj/media/a.png")).as_deref(), Some("media/a.png"));
    assert_eq!(control::relative(Path::new("C:/p/proj"), Path::new("C:/p/x/b.png")).as_deref(), Some("../x/b.png"));
    assert_eq!(control::normalize(Path::new("C:/p/proj/../../q/c.png")), Path::new("C:/q/c.png"));
    if cfg!(windows) {
        assert_eq!(control::relative(Path::new("C:/P/Proj"), Path::new("c:/p/proj/a.png")).as_deref(), Some("a.png"));
        assert_eq!(control::relative(Path::new("C:/p"), Path::new("D:/a.png")), None);
    }
}

#[test]
fn a_save_copies_made_media_beside_the_project() {
    let base = std::env::temp_dir().join(format!("moshpit-embed-{}", std::process::id()));
    let (cache, proj) = (base.join("cache"), base.join("songs"));
    std::fs::create_dir_all(&cache).unwrap();
    std::fs::create_dir_all(&proj).unwrap();
    let frozen = cache.join("freeze-Track_1-0-60.mov");
    std::fs::write(&frozen, b"not really a movie").unwrap();
    let video = json!({ "fps": 30, "duration": 2, "frames": 60, "hasAudio": false });
    let made = json!({ "id": "frz", "name": "Track 1 (frozen)", "hash": "f", "width": 64, "height": 64, "origin": "freeze", "path": frozen.to_string_lossy(), "video": video });
    let file = json!({ "id": "img", "name": "a.png", "hash": "h", "width": 400, "height": 300, "origin": "file", "path": cache.join("a.png").to_string_lossy() });
    let mut d = Doc::new(commands::new_project(vec![file, made]), None);
    let out = proj.join("night drive.mosh");
    d.save(Some(out.clone())).unwrap();
    let copy = proj.join("night drive.media").join("freeze-Track_1-0-60.mov");
    assert_eq!(std::fs::read(&copy).unwrap(), b"not really a movie");
    // The document and the file point at the copy (relative in the file); imported files stay where they are.
    let m = |id: &str| d.project["media"].as_array().unwrap().iter().find(|m| m["id"] == id).unwrap().clone();
    assert_eq!(Path::new(m("frz")["path"].as_str().unwrap()), copy);
    assert_eq!(Path::new(m("img")["path"].as_str().unwrap()), cache.join("a.png"));
    let text = std::fs::read_to_string(&out).unwrap();
    assert!(text.contains("night drive.media/freeze-Track_1-0-60.mov"), "{text}");
    // Saved again, nothing changes; reopened, the copy is what it points at.
    d.save(None).unwrap();
    let reopened = control::open_project(&out).unwrap();
    let r = reopened["media"].as_array().unwrap().iter().find(|m| m["id"] == "frz").unwrap().clone();
    assert_eq!(Path::new(r["path"].as_str().unwrap()), copy);
    let _ = std::fs::remove_dir_all(&base);
}
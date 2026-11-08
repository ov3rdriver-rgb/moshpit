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
    norm(&mut want);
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

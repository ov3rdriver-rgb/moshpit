//! The MCP server (stdio), natively: the same tools as packages/cli/bin/moshpit-mcp.mjs, over the control API of
//! a running app or `cli serve` (port and token from the connection file). Every project command is a tool
//! (`cmd_effect_add`, …, generated from the registry the app reports), plus state, render (an image), params,
//! recipes, triggers, seek, undo / redo and project files. MCP's stdio transport: one JSON-RPC message per line on
//! stdin and stdout; nothing else goes to stdout.

use serde_json::{Value, json};
use std::io::{BufRead, Write};
use std::net::TcpStream;
use tungstenite::{Message, WebSocket};

const NOT_RUNNING: &str = "Moshpit is not running (or its control API is off). Open the app, then try again.";
/// The protocol versions this server speaks (the newest first); a client asking for another gets the newest.
const VERSIONS: [&str; 3] = ["2025-06-18", "2025-03-26", "2024-11-05"];

/// A connection to the control API.
pub struct Client {
    ws: Option<WebSocket<TcpStream>>,
    next: u64,
    /// How long a reply may take (None: as long as it takes, for renders).
    timeout: Option<std::time::Duration>,
}

impl Default for Client {
    fn default() -> Self {
        Self::new()
    }
}

impl Client {
    pub fn new() -> Client {
        Client { ws: None, next: 1, timeout: None }
    }

    /// A client that gives up on a reply after `t` (a quick probe, as a second launch makes).
    pub fn with_timeout(t: std::time::Duration) -> Client {
        Client { ws: None, next: 1, timeout: Some(t) }
    }

    fn connect(&mut self) -> Result<&mut WebSocket<TcpStream>, String> {
        if self.ws.is_none() {
            let text = std::fs::read_to_string(crate::control_file()).map_err(|_| NOT_RUNNING.to_string())?;
            let info: Value = serde_json::from_str(&text).map_err(|_| NOT_RUNNING.to_string())?;
            let port = info["port"].as_u64().ok_or(NOT_RUNNING)?;
            let token = info["token"].as_str().ok_or(NOT_RUNNING)?;
            let stream = match self.timeout {
                Some(t) => TcpStream::connect_timeout(&std::net::SocketAddr::from(([127, 0, 0, 1], port as u16)), t),
                None => TcpStream::connect(("127.0.0.1", port as u16)),
            }
            .map_err(|_| NOT_RUNNING.to_string())?;
            let _ = stream.set_read_timeout(self.timeout);
            let (ws, _) = tungstenite::client(format!("ws://127.0.0.1:{port}/?token={token}"), stream).map_err(|_| NOT_RUNNING.to_string())?;
            self.ws = Some(ws);
        }
        Ok(self.ws.as_mut().unwrap())
    }

    /// One method call. A broken connection is dropped, so the next call reconnects (the app may have restarted).
    pub fn call(&mut self, method: &str, params: &Value) -> Result<Value, String> {
        let id = self.next;
        self.next += 1;
        let r = self.exchange(id, method, params);
        if let Err(Broken(_)) = &r {
            self.ws = None;
        }
        r.map_err(|e| e.0)?
    }

    fn exchange(&mut self, id: u64, method: &str, params: &Value) -> Result<Result<Value, String>, Broken> {
        let ws = self.connect().map_err(Broken)?;
        let msg = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
        ws.send(Message::text(msg.to_string())).map_err(|_| Broken("Moshpit closed the connection.".into()))?;
        loop {
            let text = match ws.read() {
                Ok(Message::Text(t)) => t.to_string(),
                Ok(Message::Binary(b)) => String::from_utf8_lossy(&b).into_owned(),
                Ok(Message::Close(_)) | Err(_) => return Err(Broken("Moshpit closed the connection.".into())),
                Ok(_) => continue,
            };
            let Ok(reply) = serde_json::from_str::<Value>(&text) else { continue };
            if reply["id"] != json!(id) {
                continue;
            }
            return Ok(match reply.get("error") {
                Some(e) => Err(e["message"].as_str().unwrap_or("error").to_string()),
                None => Ok(reply.get("result").cloned().unwrap_or(Value::Null)),
            });
        }
    }
}

struct Broken(String);

fn obj(props: Value, required: &[&str]) -> Value {
    json!({ "type": "object", "properties": props, "required": required })
}

/// The tools that aren't project commands: (name, description, schema, control method).
fn fixed() -> Vec<(&'static str, &'static str, Value, &'static str)> {
    vec![
        ("get_state", "The open project: media, comps, tracks, clips (with effect chains and params), triggers, the current frame and selection. Read this first to get ids.", obj(json!({}), &[]), "state"),
        (
            "render_frame",
            "Render a frame of the current comp and return it as a PNG image (or write it to `out`).",
            obj(json!({ "frame": { "type": "integer", "description": "Frame (default: the playhead)" }, "size": { "type": "integer", "description": "Long side in px (default: the comp's)" }, "out": { "type": "string", "description": "Write the PNG here instead of returning it" } }), &[]),
            "render",
        ),
        ("list_effects", "Every effect type with its label and param keys.", obj(json!({}), &[]), "effects"),
        ("list_recipes", "The recipe names.", obj(json!({}), &[]), "recipes"),
        (
            "set_param",
            "Set an effect parameter (undoable).",
            obj(json!({ "effect": { "type": "string", "description": "Effect instance id" }, "key": { "type": "string", "description": "Param key" }, "value": { "description": "Value" } }), &["effect", "key", "value"]),
            "setParam",
        ),
        (
            "load_recipe",
            "Replace a clip's base mix and chain with a recipe (default: the selected clip).",
            obj(json!({ "recipe": { "type": "string", "description": "Recipe name" }, "clip": { "type": "string", "description": "Clip id" } }), &["recipe"]),
            "loadRecipe",
        ),
        (
            "trigger",
            "A manual hit: \"reseed\" the comp, or \"toggle\" an effect on or off.",
            obj(json!({ "action": { "type": "string", "enum": ["reseed", "toggle"], "description": "What to do" }, "effect": { "type": "string", "description": "Effect id (toggle)" } }), &[]),
            "trigger",
        ),
        ("seek", "Move the playhead.", obj(json!({ "frame": { "type": "integer", "description": "Frame" } }), &["frame"]), "seek"),
        ("undo", "Undo the last edit.", obj(json!({}), &[]), "undo"),
        ("redo", "Redo.", obj(json!({}), &[]), "redo"),
        ("open_project", "Open a .mosh project file.", obj(json!({ "path": { "type": "string", "description": "Path to the .mosh file" } }), &["path"]), "open"),
        ("save_project", "Save the project (pass path the first time, or to save elsewhere).", obj(json!({ "path": { "type": "string", "description": "Path to save to" } }), &[]), "save"),
    ]
}

/// An ArgSpec (the command registry's `args`) as JSON Schema.
fn schema_of(spec: &Value) -> Value {
    let d = spec["description"].clone();
    match spec["type"].as_str() {
        Some("string") => json!({ "description": d, "type": "string" }),
        Some("boolean") => json!({ "description": d, "type": "boolean" }),
        Some(t @ ("number" | "integer")) => {
            let mut o = json!({ "description": d, "type": t });
            if let Some(m) = spec.get("min") {
                o["minimum"] = m.clone();
            }
            if let Some(m) = spec.get("max") {
                o["maximum"] = m.clone();
            }
            o
        }
        Some("enum") => json!({ "description": d, "type": "string", "enum": spec["options"] }),
        _ => json!({ "description": format!("{}. Shape: {}", d.as_str().unwrap_or(""), spec["shape"].as_str().unwrap_or("")) }),
    }
}

/// The project commands as tools: (tool, command name, description, schema). Empty when no app is running.
fn command_tools(c: &mut Client) -> Vec<(String, String, String, Value)> {
    let Ok(Value::Array(cmds)) = c.call("commands", &json!({})) else { return vec![] };
    cmds.iter()
        .map(|cmd| {
            let name = cmd["name"].as_str().unwrap_or("").to_string();
            let args = cmd["args"].as_object().cloned().unwrap_or_default();
            let props: serde_json::Map<String, Value> = args.iter().map(|(k, s)| (k.clone(), schema_of(s))).collect();
            let required: Vec<&str> = args.iter().filter(|(_, s)| s["optional"] != json!(true)).map(|(k, _)| k.as_str()).collect();
            let desc = format!("{} (command {name}, undoable)", cmd["description"].as_str().unwrap_or(""));
            (format!("cmd_{}", name.replace('.', "_")), name, desc, obj(Value::Object(props), &required))
        })
        .collect()
}

fn text(t: String) -> Value {
    json!({ "content": [{ "type": "text", "text": t }] })
}

fn failure(t: String) -> Value {
    json!({ "isError": true, "content": [{ "type": "text", "text": t }] })
}

/// A tool call's result (tool errors are results with isError, as MCP asks).
fn call_tool(c: &mut Client, name: &str, args: &Value) -> Value {
    let args = if args.is_object() { args.clone() } else { json!({}) };
    let r = if let Some((_, _, _, method)) = fixed().into_iter().find(|t| t.0 == name) {
        c.call(method, &args).map(|v| (method, v))
    } else if let Some(t) = command_tools(c).into_iter().find(|t| t.0 == name) {
        c.call("run", &json!({ "name": t.1, "args": args })).map(|v| ("run", v))
    } else {
        return failure(format!("Unknown tool {name}."));
    };
    match r {
        Ok(("render", v)) if v.get("png").is_some() => json!({ "content": [
            { "type": "image", "data": v["png"], "mimeType": "image/png" },
            { "type": "text", "text": format!("{}×{}", v["width"], v["height"]) },
        ] }),
        Ok((_, Value::Null)) => text("ok".into()),
        Ok((_, v)) => text(serde_json::to_string_pretty(&v).unwrap_or_default()),
        Err(e) => failure(e),
    }
}

/// The reply to one MCP message (None for notifications).
pub fn answer(c: &mut Client, msg: &Value) -> Option<Value> {
    let id = msg.get("id")?.clone();
    let method = msg["method"].as_str().unwrap_or("");
    let p = &msg["params"];
    let result = match method {
        "initialize" => {
            let asked = p["protocolVersion"].as_str().unwrap_or("");
            let version = VERSIONS.iter().find(|v| **v == asked).unwrap_or(&VERSIONS[0]);
            Ok(json!({ "protocolVersion": version, "capabilities": { "tools": { "listChanged": false } }, "serverInfo": { "name": "moshpit", "version": env!("CARGO_PKG_VERSION") } }))
        }
        "ping" => Ok(json!({})),
        "tools/list" => {
            let mut tools: Vec<Value> = fixed().into_iter().map(|(n, d, s, _)| json!({ "name": n, "description": d, "inputSchema": s })).collect();
            tools.extend(command_tools(c).into_iter().map(|(n, _, d, s)| json!({ "name": n, "description": d, "inputSchema": s })));
            Ok(json!({ "tools": tools }))
        }
        "tools/call" => match p["name"].as_str() {
            Some(n) => Ok(call_tool(c, n, &p["arguments"])),
            None => Err((-32602, "tools/call needs a name".to_string())),
        },
        _ => Err((-32601, format!("Method not found: {method}"))),
    };
    Some(match result {
        Ok(r) => json!({ "jsonrpc": "2.0", "id": id, "result": r }),
        Err((code, m)) => json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": m } }),
    })
}

/// Serve MCP on stdin / stdout until stdin closes.
pub fn serve_stdio() -> std::io::Result<()> {
    let mut client = Client::new();
    let stdin = std::io::stdin();
    let mut out = std::io::stdout().lock();
    for line in stdin.lock().lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let reply = match serde_json::from_str::<Value>(&line) {
            Ok(Value::Array(batch)) => {
                let r: Vec<Value> = batch.iter().filter_map(|m| answer(&mut client, m)).collect();
                (!r.is_empty()).then(|| Value::Array(r))
            }
            Ok(m) => answer(&mut client, &m),
            Err(_) => Some(json!({ "jsonrpc": "2.0", "id": null, "error": { "code": -32700, "message": "Parse error" } })),
        };
        if let Some(r) = reply {
            writeln!(out, "{r}")?;
            out.flush()?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn initialize_and_tools_without_an_app() {
        // SAFETY: tests in this module run in one process; the variable only points at a missing file.
        unsafe { std::env::set_var("MOSHPIT_CONTROL_FILE", std::env::temp_dir().join("moshpit-mcp-test-missing.json")) };
        let mut c = Client::new();
        let init = answer(&mut c, &json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": { "protocolVersion": "2025-03-26" } })).unwrap();
        assert_eq!(init["result"]["protocolVersion"], "2025-03-26");
        assert!(answer(&mut c, &json!({ "jsonrpc": "2.0", "method": "notifications/initialized" })).is_none());
        let list = answer(&mut c, &json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" })).unwrap();
        assert_eq!(list["result"]["tools"].as_array().unwrap().len(), 12, "the fixed tools only, with no app");
        let call = answer(&mut c, &json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": { "name": "get_state", "arguments": {} } })).unwrap();
        assert_eq!(call["result"]["isError"], true);
        assert!(call["result"]["content"][0]["text"].as_str().unwrap().contains("not running"));
        let bad = answer(&mut c, &json!({ "jsonrpc": "2.0", "id": 4, "method": "nope" })).unwrap();
        assert_eq!(bad["error"]["code"], -32601);
    }
}

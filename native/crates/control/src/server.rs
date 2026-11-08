//! The WebSocket JSON-RPC 2.0 server (main/control.ts): 127.0.0.1 only, the token in the URL's query, no browser
//! origins. It writes its port and token to the connection file, which it removes when dropped.

use crate::Control;
use serde_json::{Value, json};
use std::io;
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::Arc;
use tungstenite::handshake::server::{ErrorResponse, Request, Response};
use tungstenite::{Message, http};

/// Where the port and token go (`MOSHPIT_CONTROL_FILE` overrides it, for tests).
pub fn control_file() -> PathBuf {
    if let Ok(f) = std::env::var("MOSHPIT_CONTROL_FILE") {
        return PathBuf::from(f);
    }
    let home = std::env::var("USERPROFILE").or_else(|_| std::env::var("HOME")).unwrap_or_else(|_| ".".into());
    PathBuf::from(home).join(".moshpit").join("control.json")
}

pub struct Server {
    pub port: u16,
    pub token: String,
    file: PathBuf,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.file);
    }
}

fn token() -> String {
    let mut b = [0u8; 24];
    getrandom::fill(&mut b).expect("the OS's random numbers");
    b.iter().map(|x| format!("{x:02x}")).collect()
}

impl Server {
    /// Listen (on `MOSHPIT_CONTROL_PORT`, or any free port), write the connection file, and serve every connection
    /// on its own thread.
    pub fn start(ctl: Arc<Control>) -> io::Result<Server> {
        let port: u16 = std::env::var("MOSHPIT_CONTROL_PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(0);
        let listener = TcpListener::bind(("127.0.0.1", port))?;
        let port = listener.local_addr()?.port();
        let token = token();
        let file = control_file();
        if let Some(dir) = file.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(&file, serde_json::to_string_pretty(&json!({ "port": port, "token": token, "pid": std::process::id() })).unwrap())?;
        let t = token.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let (ctl, t) = (ctl.clone(), t.clone());
                std::thread::spawn(move || serve(stream, &ctl, &t));
            }
        });
        Ok(Server { port, token, file })
    }
}

fn refuse(status: u16, why: &str) -> ErrorResponse {
    let mut r = http::Response::new(Some(why.to_string()));
    *r.status_mut() = http::StatusCode::from_u16(status).unwrap();
    r
}

fn serve(stream: TcpStream, ctl: &Control, token: &str) {
    // No browser origins, and the token must match.
    let check = |req: &Request, resp: Response| -> Result<Response, ErrorResponse> {
        if req.headers().contains_key("origin") {
            return Err(refuse(403, "Browser pages can't use the control API."));
        }
        let given = req.uri().query().unwrap_or("").split('&').find_map(|kv| kv.strip_prefix("token="));
        if given != Some(token) {
            return Err(refuse(401, "Wrong token."));
        }
        Ok(resp)
    };
    let Ok(mut ws) = tungstenite::accept_hdr(stream, check) else { return };
    loop {
        let text = match ws.read() {
            Ok(Message::Text(t)) => t.to_string(),
            Ok(Message::Binary(b)) => String::from_utf8_lossy(&b).into_owned(),
            Ok(Message::Close(_)) | Err(_) => return,
            Ok(_) => continue,
        };
        let Some(reply) = answer(ctl, &text) else { continue };
        if ws.send(Message::text(reply)).is_err() {
            return;
        }
    }
}

/// The reply to one JSON-RPC message (None for a notification: no id).
pub fn answer(ctl: &Control, text: &str) -> Option<String> {
    let Ok(msg) = serde_json::from_str::<Value>(text) else {
        return Some(json!({ "jsonrpc": "2.0", "id": null, "error": { "code": -32700, "message": "Parse error" } }).to_string());
    };
    let id = msg.get("id")?.clone();
    let body = match msg.get("method").and_then(Value::as_str) {
        None => json!({ "error": { "code": -32600, "message": "Invalid request: no method." } }),
        Some(m) => {
            let params = msg.get("params").filter(|p| p.is_object()).cloned().unwrap_or(json!({}));
            match ctl.call(m, &params) {
                Ok(r) => json!({ "result": r }),
                Err(e) => json!({ "error": { "code": -32000, "message": e } }),
            }
        }
    };
    let mut out = json!({ "jsonrpc": "2.0", "id": id });
    for (k, v) in body.as_object().unwrap() {
        out[k] = v.clone();
    }
    Some(out.to_string())
}

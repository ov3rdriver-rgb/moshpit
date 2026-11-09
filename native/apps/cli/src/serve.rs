//! `cli serve`: a headless session with the control API (crates/control), so scripts and the MCP server
//! (packages/cli/bin/moshpit-mcp.mjs) can edit and render a project natively. The desktop app (N4) hosts the same
//! API around its window.

use crate::{Files, load_image};
use anyhow::{Result, anyhow, bail};
use control::{Control, Doc, Renderer, Server};
use media::Library;
use modulate::Timeline;
use serde_json::json;
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use timeline::Session;

struct Native {
    lib: Arc<Library>,
}

impl Renderer for Native {
    fn render(&self, project: &model::Project, comp: &str, frame: f64, long_side: f64) -> Result<engine::Frame, String> {
        let tl = Timeline::of(project)?;
        let files = Files { lib: self.lib.clone(), images: RefCell::new(HashMap::new()), errors: RefCell::new(vec![]) };
        let mut notes = vec![];
        let sampler = audio::cache::sampler(&self.lib, &tl, &mut notes);
        let mut session = Session::new(&tl, &files);
        if let Some(s) = &sampler {
            session = session.with_sampler(s);
        }
        session.render(comp, frame, Some(long_side))
    }
}

/// A media item for an image file (as the app's import probes it).
pub(crate) fn image_item(path: &str) -> Result<serde_json::Value> {
    let img = load_image(path)?;
    let abs = std::fs::canonicalize(path).map(|p| p.to_string_lossy().trim_start_matches(r"\\?\").to_string()).unwrap_or_else(|_| path.to_string());
    let name = std::path::Path::new(path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let bytes = std::fs::read(path)?;
    let hash = format!("{:08x}{:08x}", engine::rng::hash_str(&abs), bytes.iter().fold(0x811c9dc5u32, |h, b| (h ^ *b as u32).wrapping_mul(0x01000193)));
    Ok(json!({ "id": model::ids::uid("media"), "name": name, "hash": hash, "width": img.width, "height": img.height, "origin": "file", "path": abs }))
}

pub fn run(args: Vec<String>) -> Result<()> {
    let (mut input, mut images) = (None, vec![]);
    let mut it = args.into_iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--new" => {
                for img in it.by_ref() {
                    images.push(img);
                }
            }
            s if s.starts_with('-') => bail!("unknown option {s}"),
            s => input = Some(PathBuf::from(s)),
        }
    }
    let doc = match &input {
        Some(p) => Doc::new(control::open_project(p).map_err(|e| anyhow!(e))?, Some(p.clone())),
        None => Doc::new(commands::new_project(images.iter().map(|i| image_item(i)).collect::<Result<Vec<_>>>()?), None),
    };
    let ctl = Arc::new(Control::new(doc, Box::new(Native { lib: Arc::new(Library::new()) })));
    let server = Server::start(ctl).map_err(|e| anyhow!("starting the control API: {e}"))?;
    println!("control API on ws://127.0.0.1:{} (connection file {})", server.port, control::control_file().display());
    loop {
        std::thread::park();
    }
}

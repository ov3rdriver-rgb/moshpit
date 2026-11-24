//! The Motion window: EffectCraft's own editor (`effectcraft-ui-egui`: comp viewer, timeline with property
//! twirl-downs and keyframes, effect controls, Character/Paragraph, expressions) on a motion comp, in a window of
//! its own in this process (DECISIONS.md: motion graphics).
//!
//! The motion comp's document lives in the Moshpit project (its media item's `motion`). The editor works on its
//! own session; each finished edit there (a drag commits when the pointer lifts) is written back with
//! `media.motion`, one undo step in our history, and the timeline and monitor draw it at once (the item's hash
//! follows the document). Our undo, redo or any other change to the document reloads the editor.

use crate::{Action, Snap};
use eframe::egui;
use effectcraft_engine::Session;
use effectcraft_ui_egui::EffectcraftApp;
use media::Library;
use serde_json::Value;
use std::sync::Arc;

#[derive(Default)]
pub struct Motion {
    open: Option<Editor>,
}

struct Editor {
    media: String,
    name: String,
    dir: Option<String>,
    app: EffectcraftApp,
    /// The document as last loaded from (or written to) the Moshpit project, and the media item's hash then.
    shown: Arc<motion::Project>,
    hash: String,
    /// The editor's look (EffectCraft styles the context it draws in; ours is put back after its pass).
    style: Option<Arc<egui::Style>>,
}

fn item<'a>(s: &'a Snap, id: &str) -> Option<&'a Value> {
    s.project["media"].as_array()?.iter().find(|m| m["id"] == id)
}

impl Motion {
    /// The media item being edited, if the window is open.
    pub fn editing(&self) -> Option<&str> {
        self.open.as_ref().map(|e| e.media.as_str())
    }

    /// Open the Motion window on a motion comp (replacing the one open).
    pub fn open(&mut self, media: &str, s: &Snap, lib: &Arc<Library>) -> Result<(), String> {
        let m = item(s, media).ok_or("That motion comp isn't in the project.")?;
        if m["origin"] != "motion" {
            return Err("Only motion comps open in the Motion window.".into());
        }
        let doc = &m["motion"];
        let project = Arc::new(motion::project_of(doc)?);
        let dir = doc["dir"].as_str().map(str::to_string);
        let mut session = Session::default();
        session.project = project.clone();
        session.saved_project = project.clone();
        session.footage = Arc::new(motion::EditorFootage::new(Arc::new(session::files::LibMedia(lib.clone())), dir.as_deref()));
        let (expr, check) = motion::expressions();
        session.expr = expr;
        session.expr_check = check;
        let mut app = EffectcraftApp::new(session);
        // The main composition in the viewer and the timeline.
        if let Some(comp) = motion::main_comp(&project) {
            let _ = app.session.execute("comp.open", serde_json::json!({ "comp": comp.0 }));
        }
        self.open = Some(Editor {
            media: media.to_string(),
            name: m["name"].as_str().unwrap_or("Motion").to_string(),
            dir,
            app,
            shown: project,
            hash: m["hash"].as_str().unwrap_or("").to_string(),
            style: None,
        });
        Ok(())
    }

    /// Run one of EffectCraft's commands in the editor (as a gesture there would); its edit is written back with
    /// the next frame.
    pub fn exec(&mut self, command: &str, args: &Value) -> Result<Value, String> {
        let ed = self.open.as_mut().ok_or("The Motion window isn't open.")?;
        ed.app.session.execute(command, args.clone()).map_err(|e| e.to_string())
    }

    pub fn close(&mut self) {
        self.open = None;
    }

    /// Draw the window (when open) and write its finished edits back as actions.
    pub fn show(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame, s: &Snap, actions: &mut Vec<Action>) {
        let Some(ed) = &mut self.open else { return };
        let Some(m) = item(s, &ed.media) else {
            // Removed (or undone away): nothing left to edit.
            self.open = None;
            return;
        };
        // Changed here (our undo or redo, another edit): the editor follows.
        if m["hash"] != ed.hash.as_str() {
            if let Ok(p) = motion::project_of(&m["motion"]) {
                let p = Arc::new(p);
                ed.app.session.project = p.clone();
                ed.app.session.saved_project = p.clone();
                ed.shown = p;
            }
            ed.hash = m["hash"].as_str().unwrap_or("").to_string();
            ed.name = m["name"].as_str().unwrap_or("Motion").to_string();
        }
        let (mut close, mut down) = (false, false);
        let builder = egui::ViewportBuilder::default().with_title(format!("Motion: {}", ed.name)).with_inner_size([1440.0, 900.0]);
        ctx.show_viewport_immediate(egui::ViewportId::from_hash_of("motion-window"), builder, |ctx, _class| {
            if ctx.input(|i| i.viewport().close_requested()) {
                close = true;
                return;
            }
            let ours = ctx.style().clone();
            if let Some(st) = &ed.style {
                ctx.set_style(st.clone());
            }
            eframe::App::logic(&mut ed.app, ctx, frame);
            egui::CentralPanel::default().frame(egui::Frame::NONE).show(ctx, |ui| eframe::App::ui(&mut ed.app, ui, frame));
            ed.style = Some(ctx.style().clone());
            ctx.set_style(ours);
            down = ctx.input(|i| i.pointer.any_down());
        });
        if close {
            self.open = None;
            return;
        }
        // A finished edit there: one undo step here.
        if !Arc::ptr_eq(&ed.app.session.project, &ed.shown) && !down {
            let doc = motion::doc_of(&ed.app.session.project, ed.dir.as_deref());
            match session::files::motion_update(&ed.media, &doc) {
                Ok(args) => {
                    ed.hash = session::files::motion_hash(&doc);
                    actions.push(Action::Run("media.motion".into(), args));
                }
                Err(e) => eprintln!("motion comp: {e}"),
            }
            ed.shown = ed.app.session.project.clone();
        }
    }
}

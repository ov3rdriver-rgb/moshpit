//! Audio scrub (the Electron player's scrub snippets): while the playhead is dragged, a short piece of the comp's
//! sound at the playhead plays (about 80 ms), so cuts can be found by ear. Mixed and played on a worker thread;
//! only the newest request plays, at most every 60 ms.

use media::Library;
use std::sync::Arc;
use std::sync::mpsc::{Sender, channel};
use std::time::{Duration, Instant};

/// How much sound one snippet plays.
const SNIPPET: f64 = 0.08;

pub struct Scrub {
    tx: Sender<(model::Project, String, f64)>,
    last: Option<(f64, Instant)>,
}

impl Scrub {
    pub fn new(lib: Arc<Library>) -> Scrub {
        let (tx, rx) = channel::<(model::Project, String, f64)>();
        std::thread::spawn(move || {
            while let Ok(mut job) = rx.recv() {
                // Only the newest position matters.
                while let Ok(newer) = rx.try_recv() {
                    job = newer;
                }
                let (project, comp, frame) = job;
                let Ok(tl) = modulate::Timeline::of(&project) else { continue };
                let Some(c) = tl.comp(&comp) else { continue };
                if c.audio.iter().all(|t| t.clips.is_empty()) {
                    continue;
                }
                let pcm = media::mix::mixdown(&lib, &tl, c, frame, frame + SNIPPET * c.fps);
                if let Some(out) = audio::clock::Output::start(Arc::new(pcm), 0, false, None) {
                    std::thread::sleep(Duration::from_secs_f64(SNIPPET + 0.03));
                    drop(out);
                }
            }
        });
        Scrub { tx, last: None }
    }

    /// The playhead is being dragged to `frame`: play a snippet there (when it moved, at most every 60 ms).
    pub fn at(&mut self, project: &serde_json::Value, comp: &str, frame: f64) {
        if self.last.is_some_and(|(f, t)| f == frame || t.elapsed() < Duration::from_millis(60)) {
            return;
        }
        self.last = Some((frame, Instant::now()));
        if let Ok(p) = crate::project_of(project) {
            let _ = self.tx.send((p, comp.to_string(), frame));
        }
    }
}

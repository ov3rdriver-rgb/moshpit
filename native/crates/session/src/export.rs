//! An export: a comp's frames rendered on every core, in order, into a file (media::export), with progress and
//! cancelling, for the app's export queue.

use crate::files::Files;
use media::Library;
use media::export::{Effort, Encoder, Exporter, Format};
use modulate::Timeline;
use std::sync::Arc;

#[derive(Clone, Debug)]
pub struct Job {
    pub out: String,
    pub format: Format,
    pub comp: String,
    /// Frames [from, to).
    pub from: f64,
    pub to: f64,
    /// Long side (None: the comp's).
    pub size: Option<f64>,
    pub audio: bool,
    pub encoder: Encoder,
    pub effort: Effort,
    /// Render only this track's picture (a freeze).
    pub only_track: Option<String>,
}

/// Render and write a job. `progress(done, total)` returns false to cancel. Returns the encoder used.
pub fn run(project: &model::Project, job: &Job, lib: Arc<Library>, progress: &mut dyn FnMut(usize, usize) -> bool) -> Result<String, String> {
    let tl = Timeline::of(project)?;
    let comp = tl.comp(&job.comp).ok_or_else(|| format!("No comp {}.", job.comp))?;
    let files = Files::new(lib.clone());
    let mut notes = vec![];
    let sampler = audio::cache::sampler(&lib, &tl, &mut notes);
    let (from, to) = (job.from.max(0.0), job.to.min(comp.frames.max(1.0)));
    if to <= from {
        return Err("Nothing to export: the range is empty.".into());
    }
    let (w, h) = timeline::Session::new(&tl, &files).comp_size(comp, job.size.unwrap_or(comp.long_side), 0);
    let sound = (job.audio && job.format.has_audio() && comp.audio.iter().any(|t| !t.clips.is_empty())).then(|| media::mix::mixdown(&lib, &tl, comp, from, to));
    let mut ex = Exporter::create_full(job.format, &job.out, w, h, comp.fps, sound, job.effort, job.encoder)?;
    let encoder = ex.encoder();
    let n = (to - from) as usize;
    let frames: Vec<f64> = (0..n).map(|i| from + i as f64).collect();
    let mut sink = |i: usize, frame: engine::Frame| -> Result<(), String> {
        ex.write(&frame)?;
        if !progress(i + 1, n) {
            return Err("Cancelled.".into());
        }
        Ok(())
    };
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
    let make = || Files::new(lib.clone());
    let r = timeline::parallel::render_frames_of(&tl, &comp.id, job.only_track.as_deref(), &frames, job.size, threads, 2 << 30, sampler.as_ref().map(|s| s as &(dyn modulate::FeatureSampler + Sync)), &make, &mut sink);
    if let Err(e) = r {
        drop(ex);
        if job.format != Format::PngSeq {
            let _ = std::fs::remove_file(&job.out);
        }
        return Err(e);
    }
    ex.finish()?;
    Ok(encoder)
}

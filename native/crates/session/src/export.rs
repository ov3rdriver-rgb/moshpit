//! An export: a comp's frames rendered on every core, in order, into a file (media::export), with progress and
//! cancelling, for the app's export queue.

use crate::files::Files;
use media::Library;
use media::export::{Effort, Encoder, Exporter, Format};
use modulate::Timeline;
use std::sync::Arc;

/// The sound of an export (the Electron export's Soundtrack): the comp's audio tracks mixed, the first video's
/// own sound (the one under the range's start), or none. With no audio tracks, Tracks falls back to the video's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Soundtrack {
    #[default]
    Tracks,
    Video,
    None,
}

impl Soundtrack {
    pub fn parse(s: &str) -> Option<Soundtrack> {
        match s {
            "tracks" => Some(Soundtrack::Tracks),
            "video" => Some(Soundtrack::Video),
            "none" => Some(Soundtrack::None),
            _ => None,
        }
    }
}

/// The sound of the first video (with sound) under frame `from`, for the frames up to `to`.
fn video_sound(lib: &Library, tl: &Timeline, comp: &modulate::Comp, from: f64, to: f64) -> Option<[Vec<f32>; 2]> {
    for t in &comp.tracks {
        for c in t.clips.iter().filter(|c| from >= c.start && from < c.start + c.length) {
            for s in &c.sources {
                let Some(m) = s.media.as_ref().and_then(|id| tl.media.iter().find(|m| &m.id == id)) else { continue };
                if let (true, Some(path)) = (m.video.as_ref().is_some_and(|v| v.has_audio), m.path.as_ref()) {
                    let at = s.in_.unwrap_or(0.0) + (from - c.start) / comp.fps;
                    return lib.audio(path, at, (to - from) / comp.fps).ok();
                }
            }
        }
    }
    None
}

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
    pub audio: Soundtrack,
    pub encoder: Encoder,
    pub effort: Effort,
    /// Render only this track's picture (a freeze).
    pub only_track: Option<String>,
    /// Place video and draw base mixes and track blends on the GPU (`files::shared_gpu`; the app's exports). Off:
    /// all on the CPU, the same pixels as a single-frame render.
    pub gpu: bool,
    /// The file's frame rate (None: the comp's). The comp plays at its own speed: frames are repeated or left out
    /// to fit, and the sound is unchanged.
    pub fps: Option<f64>,
}

/// How many times comp frame `j` of `n` goes into a file at `out` fps from a comp at `fps`: output frame i shows
/// comp frame floor(i × fps / out).
pub fn copies(j: usize, n: usize, fps: f64, out: f64) -> usize {
    let r = out / fps;
    let total = (n as f64 * r).round().max(1.0) as usize;
    let upto = |j: usize| ((j as f64 * r - 1e-9).ceil().max(0.0) as usize).min(total);
    if j + 1 >= n { total - upto(j) } else { upto(j + 1) - upto(j) }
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
    let tracks = comp.audio.iter().any(|t| !t.clips.is_empty());
    if job.format.sound_only() {
        // Sound only: the comp's audio tracks mixed, or (with none, or asked for) the video's own sound.
        let sound = if tracks && job.audio != Soundtrack::Video { Some(media::mix::mixdown(&lib, &tl, comp, from, to)) } else { video_sound(&lib, &tl, comp, from, to) };
        let sound = sound.ok_or("Nothing to export: this range has no sound.")?;
        if !progress(0, 1) {
            return Err("Cancelled.".into());
        }
        media::export::write_wav(&job.out, &sound)?;
        progress(1, 1);
        return Ok("24-bit PCM".into());
    }
    let out_fps = job.fps.filter(|f| f.is_finite() && *f > 0.0 && (*f - comp.fps).abs() > 1e-6);
    let sound = match (job.format.has_audio(), job.audio) {
        (false, _) | (_, Soundtrack::None) => None,
        (true, Soundtrack::Tracks) if tracks => Some(media::mix::mixdown(&lib, &tl, comp, from, to)),
        (true, _) => video_sound(&lib, &tl, comp, from, to),
    };
    let mut ex = Exporter::create_full(job.format, &job.out, w, h, out_fps.unwrap_or(comp.fps), sound, job.effort, job.encoder)?;
    let encoder = ex.encoder();
    let n = (to - from) as usize;
    let frames: Vec<f64> = (0..n).map(|i| from + i as f64).collect();
    let mut sink = |i: usize, frame: engine::Frame| -> Result<(), String> {
        for _ in 0..out_fps.map_or(1, |o| copies(i, n, comp.fps, o)) {
            ex.write(&frame)?;
        }
        if !progress(i + 1, n) {
            return Err("Cancelled.".into());
        }
        Ok(())
    };
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
    // Video pictures placed on the GPU when there is one (MOSHPIT_GPU=off: the CPU).
    let make = || Files::new(lib.clone()).with_gpu(if job.gpu { crate::files::shared_gpu() } else { None });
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

#[cfg(test)]
mod tests {
    use super::copies;

    #[test]
    fn a_frame_rate_repeats_or_leaves_out_frames() {
        let total = |n, fps, out| (0..n).map(|j| copies(j, n, fps, out)).sum::<usize>();
        // 30 → 60: every frame twice; 60 → 30: every other frame; the same rate: once each.
        assert!((0..30).all(|j| copies(j, 30, 30.0, 60.0) == 2));
        assert_eq!((0..6).map(|j| copies(j, 6, 60.0, 30.0)).collect::<Vec<_>>(), [1, 0, 1, 0, 1, 0]);
        assert!((0..10).all(|j| copies(j, 10, 25.0, 25.0) == 1));
        // The file lasts as long as the comp, to a frame.
        assert_eq!(total(30, 30.0, 24.0), 24);
        assert_eq!(total(48, 24.0, 30.0), 60);
        assert_eq!(total(100, 30.0, 23.976), 80);
        assert_eq!(total(1, 30.0, 12.0), 1);
    }
}

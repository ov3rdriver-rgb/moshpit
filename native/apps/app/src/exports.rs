//! The export queue: jobs (a snapshot of the project, a file, a format, a range) run one after another on a worker
//! thread through session::export, with progress and cancelling. The project can be edited meanwhile.

use crate::Snap;
use crate::theme::{self, T};
use eframe::egui::{self, RichText};
use media::Library;
use media::export::{Effort, Encoder, Format};
use session::export::Job;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex};

#[derive(Clone)]
enum Status {
    Queued,
    Running,
    Done(String, f64),
    Failed(String),
}

struct State {
    done: usize,
    total: usize,
    status: Status,
    /// When it started running (for the time left).
    started: Option<std::time::Instant>,
}

impl State {
    /// "12 s left", from the pace so far (once a few frames are done).
    fn eta(&self) -> String {
        match self.started {
            Some(t) if self.done >= 2 && self.total > self.done => {
                let left = t.elapsed().as_secs_f64() / self.done as f64 * (self.total - self.done) as f64;
                if left >= 90.0 { format!(" · {:.0} min left", left / 60.0) } else { format!(" · {left:.0} s left") }
            }
            _ => String::new(),
        }
    }
}

struct Entry {
    job: Job,
    state: Arc<Mutex<State>>,
    cancel: Arc<AtomicBool>,
}

type Work = (Job, model::Project, Arc<Library>, Arc<Mutex<State>>, Arc<AtomicBool>, egui::Context);

#[derive(Default)]
pub struct Queue {
    jobs: Vec<Entry>,
    tx: Option<Sender<Work>>,
}

impl Queue {
    pub fn add(&mut self, job: Job, project: model::Project, lib: Arc<Library>, ctx: &egui::Context) {
        let tx = self.tx.get_or_insert_with(|| {
            let (tx, rx) = channel::<Work>();
            std::thread::spawn(move || {
                while let Ok((job, project, lib, state, cancel, ctx)) = rx.recv() {
                    if cancel.load(Ordering::Relaxed) {
                        continue;
                    }
                    {
                        let mut s = state.lock().unwrap();
                        s.status = Status::Running;
                        s.started = Some(std::time::Instant::now());
                    }
                    let t = std::time::Instant::now();
                    let r = session::export::run(&project, &job, lib, &mut |done, total| {
                        let mut s = state.lock().unwrap();
                        (s.done, s.total) = (done, total);
                        ctx.request_repaint();
                        !cancel.load(Ordering::Relaxed)
                    });
                    let cancelled = cancel.load(Ordering::Relaxed);
                    state.lock().unwrap().status = match r {
                        Ok(enc) => Status::Done(enc, t.elapsed().as_secs_f64()),
                        Err(e) => Status::Failed(e),
                    };
                    // Done (or failed) while the window is behind others: its taskbar button flashes.
                    if !cancelled {
                        ctx.send_viewport_cmd(egui::ViewportCommand::RequestUserAttention(egui::UserAttentionType::Informational));
                    }
                    ctx.request_repaint();
                }
            });
            tx
        });
        let state = Arc::new(Mutex::new(State { done: 0, total: (job.to - job.from).max(0.0) as usize, status: Status::Queued, started: None }));
        let cancel = Arc::new(AtomicBool::new(false));
        let _ = tx.send((job.clone(), project, lib, state.clone(), cancel.clone(), ctx.clone()));
        self.jobs.push(Entry { job, state, cancel });
    }

    /// How the job writing `out` ended: None while queued or running (or unknown), else Ok or the error.
    pub fn outcome(&self, out: &str) -> Option<Result<(), String>> {
        let e = self.jobs.iter().rev().find(|e| e.job.out == out)?;
        match &e.state.lock().unwrap().status {
            Status::Done(..) => Some(Ok(())),
            Status::Failed(m) => Some(Err(m.clone())),
            Status::Queued if e.cancel.load(Ordering::Relaxed) => Some(Err("Cancelled.".into())),
            _ => None,
        }
    }

    pub fn busy(&self) -> bool {
        self.jobs.iter().any(|e| matches!(e.state.lock().unwrap().status, Status::Queued | Status::Running))
    }

    pub fn cancel_all(&self) {
        for e in &self.jobs {
            e.cancel.store(true, Ordering::Relaxed);
        }
    }

    /// One line for the status bar.
    pub fn summary(&self, ui: &mut egui::Ui) {
        for e in &self.jobs {
            let s = e.state.lock().unwrap();
            if let Status::Running = s.status {
                ui.label(RichText::new(format!("exporting {}  {}/{}{}", name(&e.job), s.done, s.total, s.eta())).color(T.dim));
                return;
            }
        }
    }

    pub fn show(&mut self, ui: &mut egui::Ui) {
        theme::heading(ui, "Exports");
        if self.jobs.is_empty() {
            ui.label(RichText::new("File > Export… (Ctrl+E)").color(T.dim));
            return;
        }
        let mut remove = None;
        // The jobs scroll in the room under the bin (a long queue was cut off at the window's bottom).
        egui::ScrollArea::vertical().id_salt("exports").auto_shrink([false, true]).show(ui, |ui| {
        for (i, e) in self.jobs.iter().enumerate() {
            let s = e.state.lock().unwrap();
            ui.horizontal(|ui| {
                ui.label(name(&e.job));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| match &s.status {
                    Status::Queued | Status::Running => {
                        if ui.small_button("x").on_hover_text("Cancel").clicked() {
                            e.cancel.store(true, Ordering::Relaxed);
                        }
                    }
                    _ => {
                        if ui.small_button("x").on_hover_text("Clear").clicked() {
                            remove = Some(i);
                        }
                    }
                });
            });
            match &s.status {
                Status::Queued => {
                    ui.label(RichText::new("queued").small().color(T.dim));
                }
                Status::Running => {
                    let p = if s.total > 0 { s.done as f32 / s.total as f32 } else { 0.0 };
                    ui.add(egui::ProgressBar::new(p).text(format!("{}/{}{}", s.done, s.total, s.eta())));
                }
                Status::Done(enc, secs) => {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(format!("done in {secs:.1} s · {enc}")).small().color(T.dim));
                        if ui.small_button("show").on_hover_text("Show the file in Explorer").clicked() {
                            reveal(&media::export::png_path(&e.job.out, e.job.from as usize));
                        }
                    });
                }
                Status::Failed(m) => {
                    ui.label(RichText::new(m).small().color(T.warn));
                }
            }
        }
        });
        if let Some(i) = remove {
            self.jobs.remove(i);
        }
    }
}

/// Show a file in Explorer, selected (or its folder when it is gone).
pub fn reveal(path: &std::path::Path) {
    #[cfg(windows)]
    {
        let mut c = std::process::Command::new("explorer");
        if path.exists() {
            c.arg(format!("/select,{}", path.display()));
        } else if let Some(d) = path.parent() {
            c.arg(d);
        }
        let _ = c.spawn();
    }
    #[cfg(not(windows))]
    {
        let _ = std::process::Command::new(if cfg!(target_os = "macos") { "open" } else { "xdg-open" }).arg(path.parent().unwrap_or(path)).spawn();
    }
}

fn name(j: &Job) -> String {
    PathBuf::from(&j.out).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| j.out.clone())
}

pub enum Choice {
    Open,
    Cancel,
    Add(Job),
}

pub struct Dialog {
    out: String,
    format: Format,
    from: f64,
    to: f64,
    size: f64,
    audio: session::export::Soundtrack,
    encoder: Encoder,
    effort: Effort,
    comp: String,
}

fn ext(f: Format) -> &'static str {
    f.ext()
}

const SOUNDS: [(session::export::Soundtrack, &str); 3] = [(session::export::Soundtrack::Tracks, "tracks"), (session::export::Soundtrack::Video, "video"), (session::export::Soundtrack::None, "none")];
/// The software H.264 encoder's effort: how hard it works for the same quality in a smaller file.
const EFFORTS: [(Effort, &str, &str); 3] = [(Effort::Fast, "fast", "fast (bigger file)"), (Effort::Balanced, "balanced", "balanced"), (Effort::Best, "best", "best (slow, smallest file)")];
const ENCODERS: [(Encoder, &str); 3] = [(Encoder::Auto, "auto"), (Encoder::Hardware, "hardware"), (Encoder::Software, "software")];

/// Keep a queued export's format, size (as a share of its comp's long side), sound and encoder for the next dialog.
pub fn remember(job: &Job, long_side: f64, to: &mut crate::settings::Settings) {
    to.export_format = job.format.label().to_string();
    to.export_scale = job.size.map_or(1.0, |s| s / long_side.max(1.0));
    to.export_audio = SOUNDS.iter().find(|x| x.0 == job.audio).map_or("", |x| x.1).to_string();
    to.export_encoder = ENCODERS.iter().find(|x| x.0 == job.encoder).map_or("", |x| x.1).to_string();
    to.export_effort = EFFORTS.iter().find(|x| x.0 == job.effort).map_or("", |x| x.1).to_string();
}

/// The file an export would replace, if it is there: the file itself, or a PNG sequence's first frame.
fn existing(out: &str, from: f64) -> Option<PathBuf> {
    let p = PathBuf::from(out.trim().replace("%05d", &format!("{:05}", from as i64)));
    p.is_file().then_some(p)
}

/// The next name that is free: `name-2.mp4`, `name-3.mp4`… (`name-2_%05d.png` for a sequence).
fn free_name(out: &str, from: f64) -> String {
    let p = PathBuf::from(out.trim());
    let file = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let (stem, tail) = match file.find("_%05d") {
        Some(i) => (file[..i].to_string(), file[i..].to_string()),
        None => match file.rfind('.') {
            Some(i) => (file[..i].to_string(), file[i..].to_string()),
            None => (file.clone(), String::new()),
        },
    };
    // A name already numbered counts on from its number.
    let (base, start) = match stem.rsplit_once('-').and_then(|(b, n)| n.parse::<u32>().ok().map(|n| (b.to_string(), n))) {
        Some((b, n)) if !b.is_empty() => (b, n + 1),
        _ => (stem, 2),
    };
    (start..start + 10_000)
        .map(|n| p.with_file_name(format!("{base}-{n}{tail}")).to_string_lossy().into_owned())
        .find(|c| existing(c, from).is_none())
        .unwrap_or_else(|| out.to_string())
}

impl Dialog {
    /// `last`: the folder the last export went to (it starts there when it still exists; else the project's folder,
    /// else Videos).
    pub fn new(s: &Snap, kept: &crate::settings::Settings) -> Dialog {
        let last = kept.export_dir.as_str();
        let last = Some(PathBuf::from(last)).filter(|d| !last.is_empty() && d.is_dir());
        let format = Format::ALL.into_iter().find(|f| f.label() == kept.export_format).unwrap_or(Format::H264);
        let long = s.comp["longSide"].as_f64().unwrap_or(1024.0);
        let file = if format == Format::PngSeq { "_%05d.png".to_string() } else { format!(".{}", ext(format)) };
        let dir = last
            .or_else(|| s.path.as_ref().and_then(|p| p.parent().map(|d| d.to_path_buf())))
            .or_else(|| std::env::var("USERPROFILE").ok().map(|h| PathBuf::from(h).join("Videos")))
            .unwrap_or_default();
        let stem = s.path.as_ref().and_then(|p| p.file_stem()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "export".into());
        Dialog {
            out: dir.join(format!("{stem}{file}")).to_string_lossy().into_owned(),
            format,
            // The loop region when one is set, else the whole comp.
            from: s.loop_range.map_or(0.0, |l| l.0),
            to: s.loop_range.map_or(s.comp["frames"].as_f64().unwrap_or(1.0), |l| l.1),
            // The last export's share of the comp's size (half size stays half size on a bigger comp), on even pixels.
            size: if (kept.export_scale - 1.0).abs() < 1e-6 { long } else { ((long * kept.export_scale / 2.0).round() * 2.0).clamp(64.0, 8192.0) },
            audio: SOUNDS.iter().find(|x| x.1 == kept.export_audio).map_or(session::export::Soundtrack::Tracks, |x| x.0),
            encoder: ENCODERS.iter().find(|x| x.1 == kept.export_encoder).map_or(Encoder::Auto, |x| x.0),
            effort: EFFORTS.iter().find(|x| x.1 == kept.export_effort).map_or(Effort::Fast, |x| x.0),
            comp: s.comp["id"].as_str().unwrap_or("").to_string(),
        }
    }

    pub fn show(&mut self, ctx: &egui::Context, s: &Snap) -> Choice {
        let mut choice = Choice::Open;
        let frames = s.comp["frames"].as_f64().unwrap_or(1.0);
        egui::Window::new("Export").collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
            egui::Grid::new("export").num_columns(2).show(ui, |ui| {
                ui.label("Format");
                let before = self.format;
                egui::ComboBox::from_id_salt("fmt")
                    .selected_text(self.format.label())
                    .show_ui(ui, |ui| {
                        for f in Format::ALL {
                            ui.selectable_value(&mut self.format, f, f.label());
                        }
                    });
                if before != self.format {
                    let p = PathBuf::from(&self.out);
                    let stem = p.file_stem().map(|n| n.to_string_lossy().replace("_%05d", "")).unwrap_or_default();
                    let file = if self.format == Format::PngSeq { format!("{stem}_%05d.png") } else { format!("{stem}.{}", ext(self.format)) };
                    self.out = p.with_file_name(file).to_string_lossy().into_owned();
                }
                ui.end_row();
                ui.label("File");
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut self.out).desired_width(320.0));
                    if ui.button("…").clicked() {
                        let p = PathBuf::from(&self.out);
                        let mut d = rfd::FileDialog::new().add_filter(ext(self.format), &[ext(self.format)]);
                        if let Some(dir) = p.parent() {
                            d = d.set_directory(dir);
                        }
                        if let Some(f) = p.file_name() {
                            d = d.set_file_name(f.to_string_lossy());
                        }
                        if let Some(f) = d.save_file() {
                            self.out = f.to_string_lossy().into_owned();
                        }
                    }
                });
                ui.end_row();
                ui.label("Frames");
                ui.horizontal(|ui| {
                    ui.add(egui::DragValue::new(&mut self.from).range(0.0..=frames - 1.0).prefix("from "));
                    ui.add(egui::DragValue::new(&mut self.to).range(self.from + 1.0..=frames).prefix("to "));
                    if ui.small_button("all").clicked() {
                        (self.from, self.to) = (0.0, frames);
                    }
                });
                ui.end_row();
                ui.label("Long side (px)");
                ui.horizontal(|ui| {
                    ui.add(egui::DragValue::new(&mut self.size).range(64.0..=8192.0));
                    // The comp's size, half or double it, and the usual video sizes.
                    let long = s.project["comps"].as_array().into_iter().flatten().find(|c| c["id"] == self.comp.as_str()).and_then(|c| c["longSide"].as_f64()).unwrap_or(1024.0);
                    for (label, px, tip) in [("½", long / 2.0, "Half the comp's size"), ("1×", long, "The comp's size"), ("2×", long * 2.0, "Twice the comp's size"), ("720", 1280.0, "1280 on the long side (720p)"), ("1080", 1920.0, "1920 on the long side (1080p)"), ("4K", 3840.0, "3840 on the long side")] {
                        let px = ((px / 2.0).round() * 2.0).clamp(64.0, 8192.0);
                        if ui.add(egui::Button::new(label).small().selected((self.size - px).abs() < 0.5)).on_hover_text(tip).clicked() {
                            self.size = px;
                        }
                    }
                });
                ui.end_row();
                if self.format.has_audio() {
                    ui.label("Sound");
                    use session::export::Soundtrack;
                    let label = |s: Soundtrack| match s {
                        Soundtrack::Tracks => "the comp's audio tracks",
                        Soundtrack::Video => "the first video's own sound",
                        Soundtrack::None => "none",
                    };
                    egui::ComboBox::from_id_salt("soundtrack").selected_text(label(self.audio)).show_ui(ui, |ui| {
                        for st in [Soundtrack::Tracks, Soundtrack::Video, Soundtrack::None] {
                            ui.selectable_value(&mut self.audio, st, label(st));
                        }
                    });
                    ui.end_row();
                }
                if self.format == Format::H264 {
                    ui.label("Encoder");
                    egui::ComboBox::from_id_salt("enc")
                        .selected_text(match self.encoder {
                            Encoder::Auto => "hardware when there is one",
                            Encoder::Hardware => "hardware",
                            Encoder::Software => "software (same file on every machine)",
                        })
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut self.encoder, Encoder::Auto, "hardware when there is one");
                            ui.selectable_value(&mut self.encoder, Encoder::Hardware, "hardware");
                            ui.selectable_value(&mut self.encoder, Encoder::Software, "software (same file on every machine)");
                        });
                    ui.end_row();
                    if self.encoder != Encoder::Hardware {
                        ui.label("Software effort").on_hover_text("How hard the software encoder works: more effort is a smaller file of the same quality, and a slower export. The hardware encoder has no such setting");
                        egui::ComboBox::from_id_salt("effort").selected_text(EFFORTS.iter().find(|x| x.0 == self.effort).map_or("", |x| x.2)).show_ui(ui, |ui| {
                            for (e, _, label) in EFFORTS {
                                ui.selectable_value(&mut self.effort, e, label);
                            }
                        });
                        ui.end_row();
                    }
                }
            });
            // A file already there is replaced only knowingly: the button says so, or the name moves to a free one.
            let taken = existing(&self.out, self.from);
            if let Some(p) = &taken {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(format!("{} is already there.", p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default())).small().color(T.warn));
                    if ui.small_button("Keep both").on_hover_text("Export under the next free name instead").clicked() {
                        self.out = free_name(&self.out, self.from);
                    }
                });
            }
            ui.horizontal(|ui| {
                if ui.button(if taken.is_some() { "Replace it and add to queue" } else { "Add to queue" }).clicked() && !self.out.trim().is_empty() {
                    choice = Choice::Add(Job {
                        out: self.out.trim().to_string(),
                        format: self.format,
                        comp: self.comp.clone(),
                        from: self.from,
                        to: self.to,
                        size: Some(self.size),
                        audio: self.audio,
                        encoder: self.encoder,
                        effort: self.effort,
                        only_track: None,
                        gpu: true,
                    });
                }
                if ui.button("Cancel").clicked() {
                    choice = Choice::Cancel;
                }
            });
        });
        choice
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_taken_name_moves_to_the_next_free_one() {
        let d = std::env::temp_dir().join(format!("export-names-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let p = |n: &str| d.join(n).to_string_lossy().into_owned();
        assert!(existing(&p("song.mp4"), 0.0).is_none());
        std::fs::write(d.join("song.mp4"), b"x").unwrap();
        assert!(existing(&p("song.mp4"), 0.0).is_some());
        assert_eq!(free_name(&p("song.mp4"), 0.0), p("song-2.mp4"));
        // A numbered name counts on; taken numbers are skipped.
        std::fs::write(d.join("song-2.mp4"), b"x").unwrap();
        std::fs::write(d.join("song-3.mp4"), b"x").unwrap();
        assert_eq!(free_name(&p("song.mp4"), 0.0), p("song-4.mp4"));
        assert_eq!(free_name(&p("song-2.mp4"), 0.0), p("song-4.mp4"));
        // A sequence is taken when its first frame is there, and keeps its frame number at the end.
        std::fs::write(d.join("seq_00010.png"), b"x").unwrap();
        assert!(existing(&p("seq_%05d.png"), 10.0).is_some());
        assert!(existing(&p("seq_%05d.png"), 0.0).is_none());
        assert_eq!(free_name(&p("seq_%05d.png"), 10.0), p("seq-2_%05d.png"));
        // A name with a dash that isn't a number is left whole.
        std::fs::write(d.join("my-song.mov"), b"x").unwrap();
        assert_eq!(free_name(&p("my-song.mov"), 0.0), p("my-song-2.mov"));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn the_last_exports_settings_are_kept() {
        let mut s = crate::settings::Settings::defaults();
        let job = Job { out: "x.mov".into(), format: Format::ProRes4444, comp: "c".into(), from: 0.0, to: 10.0, size: Some(960.0), audio: session::export::Soundtrack::None, encoder: Encoder::Software, effort: Effort::Fast, only_track: None, gpu: true };
        remember(&job, 1920.0, &mut s);
        assert_eq!((s.export_format.as_str(), s.export_scale, s.export_audio.as_str(), s.export_encoder.as_str()), (Format::ProRes4444.label(), 0.5, "none", "software"));
    }
}
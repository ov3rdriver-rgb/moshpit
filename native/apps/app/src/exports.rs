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
                    state.lock().unwrap().status = match r {
                        Ok(enc) => Status::Done(enc, t.elapsed().as_secs_f64()),
                        Err(e) => Status::Failed(e),
                    };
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
                    ui.label(RichText::new(format!("done in {secs:.1} s · {enc}")).small().color(T.dim));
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
    comp: String,
}

fn ext(f: Format) -> &'static str {
    f.ext()
}

impl Dialog {
    /// `last`: the folder the last export went to (it starts there when it still exists; else the project's folder,
    /// else Videos).
    pub fn new(s: &Snap, last: &str) -> Dialog {
        let last = Some(PathBuf::from(last)).filter(|d| !last.is_empty() && d.is_dir());
        let dir = last
            .or_else(|| s.path.as_ref().and_then(|p| p.parent().map(|d| d.to_path_buf())))
            .or_else(|| std::env::var("USERPROFILE").ok().map(|h| PathBuf::from(h).join("Videos")))
            .unwrap_or_default();
        let stem = s.path.as_ref().and_then(|p| p.file_stem()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "export".into());
        Dialog {
            out: dir.join(format!("{stem}.mp4")).to_string_lossy().into_owned(),
            format: Format::H264,
            // The loop region when one is set, else the whole comp.
            from: s.loop_range.map_or(0.0, |l| l.0),
            to: s.loop_range.map_or(s.comp["frames"].as_f64().unwrap_or(1.0), |l| l.1),
            size: s.comp["longSide"].as_f64().unwrap_or(1024.0),
            audio: session::export::Soundtrack::Tracks,
            encoder: Encoder::Auto,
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
                ui.add(egui::DragValue::new(&mut self.size).range(64.0..=8192.0));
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
                }
            });
            ui.horizontal(|ui| {
                if ui.button("Add to queue").clicked() && !self.out.trim().is_empty() {
                    choice = Choice::Add(Job {
                        out: self.out.trim().to_string(),
                        format: self.format,
                        comp: self.comp.clone(),
                        from: self.from,
                        to: self.to,
                        size: Some(self.size),
                        audio: self.audio,
                        encoder: self.encoder,
                        effort: Effort::Fast,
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

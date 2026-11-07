//! The spike's window: frames from the decode thread at the clip's rate, converted on the GPU and shown as an
//! egui image. K drops keyframes, 1/2/3 splice to a clip, R restarts, Space pauses.

use crate::clip::Clip;
use crate::mosh::{self, Cmd, Frame, Stats};
use crate::yuv::Yuv;
use anyhow::{Result, anyhow};
use eframe::egui;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{Receiver, SyncSender};
use std::time::Instant;

pub fn run(mut paths: Vec<String>) -> Result<()> {
    // --demo: send a fixed run of commands on a timer, print what was measured, and close.
    let demo = paths.iter().any(|p| p == "--demo");
    paths.retain(|p| p != "--demo");
    if paths.is_empty() {
        return Err(anyhow!("view [--demo] <a.mp4> [b.mp4] [c.mp4]"));
    }
    let clips: Vec<Arc<Clip>> = paths.iter().map(|p| Clip::open(p).map(Arc::new)).collect::<Result<_>>()?;
    let report = Arc::new(std::sync::Mutex::new(String::new()));
    let out = report.clone();
    let options = eframe::NativeOptions {
        renderer: eframe::Renderer::Wgpu,
        viewport: egui::ViewportBuilder::default().with_inner_size([1100.0, 900.0]).with_title("spike"),
        ..Default::default()
    };
    eframe::run_native("spike", options, Box::new(move |cc| {
        let mut app = App::new(cc, clips);
        if demo {
            app.demo = Some(Demo { start: Instant::now(), step: 0, latencies: Vec::new(), rates: Vec::new(), report: out });
        }
        Ok(Box::new(app))
    }))
    .map_err(|e| anyhow!("{e}"))?;
    let r = report.lock().map(|r| r.clone()).unwrap_or_default();
    if !r.is_empty() {
        println!("{r}");
    }
    Ok(())
}

/// The scripted run: (seconds after start, command). The window closes at the end.
const DEMO: [(f64, Option<Cmd>); 7] = [
    (2.0, Some(Cmd::Splice(1))),
    (4.0, Some(Cmd::DropKeys)),
    (6.0, Some(Cmd::Splice(2))),
    (8.0, Some(Cmd::Splice(0))),
    (10.0, Some(Cmd::DropKeys)),
    (11.0, Some(Cmd::Restart)),
    (13.0, None),
];

struct Demo {
    start: Instant,
    step: usize,
    latencies: Vec<f64>,
    rates: Vec<f64>,
    report: Arc<std::sync::Mutex<String>>,
}

struct App {
    clips: Vec<Arc<Clip>>,
    yuv: Option<Yuv>,
    tex: Option<(egui::TextureId, egui::Vec2)>,
    cmds: SyncSender<Cmd>,
    frames: Receiver<Frame>,
    stats: Arc<Stats>,
    start: Instant,
    paused: bool,
    shown: u64,
    clock_base: u64,
    fps: f64,
    /// Display rate measured over the last second.
    rate: (Instant, u64, f64),
    sent: u64,
    /// When the last command was sent, and how long until the first frame decoded after it was on screen.
    pending: Option<(u64, Instant)>,
    latency_ms: Option<f64>,
    current: (usize, u64),
    backend: String,
    demo: Option<Demo>,
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>, clips: Vec<Arc<Clip>>) -> Self {
        let rs = cc.wgpu_render_state.as_ref();
        let backend = rs.map(|r| format!("{:?} on {}", r.adapter.get_info().backend, r.adapter.get_info().name)).unwrap_or_else(|| "no wgpu".into());
        let yuv = rs.map(|r| Yuv::new(&r.device));
        // Frames queued for the screen (SPIKE_DEPTH, default 3): more rides out decode jitter, fewer acts sooner.
        let depth = std::env::var("SPIKE_DEPTH").ok().and_then(|v| v.parse().ok()).unwrap_or(3usize).max(1);
        let (cmds, frames, stats) = mosh::spawn(clips.clone(), depth);
        let fps = clips[0].fps;
        Self {
            clips,
            yuv,
            tex: None,
            cmds,
            frames,
            stats,
            start: Instant::now(),
            paused: false,
            shown: 0,
            clock_base: 0,
            fps,
            rate: (Instant::now(), 0, 0.0),
            sent: 0,
            pending: None,
            latency_ms: None,
            current: (0, 0),
            backend,
            demo: None,
        }
    }

    fn send(&mut self, cmd: Cmd) {
        if self.cmds.try_send(cmd).is_ok() {
            self.sent += 1;
            self.pending = Some((self.sent, Instant::now()));
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let keys = ui.input(|i| {
            [egui::Key::K, egui::Key::Num1, egui::Key::Num2, egui::Key::Num3, egui::Key::R, egui::Key::Space].map(|k| i.key_pressed(k))
        });
        if keys[0] {
            self.send(Cmd::DropKeys);
        }
        for (i, pressed) in keys[1..4].iter().enumerate() {
            if *pressed && i < self.clips.len() {
                self.send(Cmd::Splice(i));
            }
        }
        if keys[4] {
            self.send(Cmd::Restart);
        }
        if keys[5] {
            self.paused = !self.paused;
            self.start = Instant::now();
            self.clock_base = self.shown;
        }
        let due_cmd = self.demo.as_mut().and_then(|d| {
            let (at, cmd) = *DEMO.get(d.step)?;
            (d.start.elapsed().as_secs_f64() >= at).then(|| {
                d.step += 1;
                cmd
            })
        });
        match due_cmd {
            Some(Some(cmd)) => self.send(cmd),
            Some(None) => {
                // The GPU's last converted frame, saved for checking against the CPU conversion.
                if let (Ok(path), Some(rs), Some(yuv)) = (std::env::var("SPIKE_SNAPSHOT"), frame.wgpu_render_state(), self.yuv.as_ref())
                    && let Some((w, h, rgba)) = yuv.read_back(&rs.device, &rs.queue)
                    && let Ok(file) = std::fs::File::create(&path)
                {
                    let mut enc = png::Encoder::new(std::io::BufWriter::new(file), w, h);
                    enc.set_color(png::ColorType::Rgba);
                    enc.set_depth(png::BitDepth::Eight);
                    let _ = enc.write_header().and_then(|mut wr| wr.write_image_data(&rgba));
                }
                if let Some(d) = &self.demo {
                    let avg = |v: &[f64]| if v.is_empty() { 0.0 } else { v.iter().sum::<f64>() / v.len() as f64 };
                    let max = |v: &[f64]| v.iter().copied().fold(0.0, f64::max);
                    let s = &self.stats;
                    let r = format!(
                        "backend: {}\nclip rate {:.1} fps; shown {:.1} fps on average (min {:.1}) over {} one-second samples\nkey-to-screen latency over {} commands: average {:.0} ms, worst {:.0} ms\ndecoded {} pictures, skipped {} keyframes, {} decode errors{}",
                        self.backend,
                        self.fps,
                        avg(&d.rates),
                        d.rates.iter().copied().fold(f64::INFINITY, f64::min),
                        d.rates.len(),
                        d.latencies.len(),
                        avg(&d.latencies),
                        max(&d.latencies),
                        s.decoded.load(Ordering::Relaxed),
                        s.skipped_keys.load(Ordering::Relaxed),
                        s.errors.load(Ordering::Relaxed),
                        self.stats.last_error.lock().map(|e| if e.is_empty() { String::new() } else { format!(" (last: {e})") }).unwrap_or_default(),
                    );
                    if let Ok(mut out) = d.report.lock() {
                        *out = r;
                    }
                }
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
            }
            None => {}
        }

        // Show the newest frame that is due by the clock (frames that fell behind are skipped).
        let mut latest: Option<Frame> = None;
        if !self.paused {
            let due = self.clock_base + (self.start.elapsed().as_secs_f64() * self.fps) as u64;
            while self.shown < due {
                match self.frames.try_recv() {
                    Ok(f) => {
                        self.shown += 1;
                        latest = Some(f);
                    }
                    Err(_) => break,
                }
            }
            // Decoding fell behind the clock: don't let the debt pile up.
            if self.shown + 2 < due {
                self.clock_base = self.shown;
                self.start = Instant::now();
            }
        }
        if let (Some(f), Some(rs), Some(yuv)) = (latest, frame.wgpu_render_state(), self.yuv.as_mut()) {
            if let Some(view) = yuv.draw(&rs.device, &rs.queue, &f.pic) {
                let mut r = rs.renderer.write();
                let id = match self.tex {
                    Some((id, _)) => {
                        r.update_egui_texture_from_wgpu_texture(&rs.device, &view, eframe::wgpu::FilterMode::Linear, id);
                        id
                    }
                    None => r.register_native_texture(&rs.device, &view, eframe::wgpu::FilterMode::Linear),
                };
                self.tex = Some((id, egui::vec2(f.pic.width as f32, f.pic.height as f32)));
            }
            self.current = (f.clip, f.generation);
            if let Some((n, t)) = self.pending
                && f.generation >= n
            {
                let ms = t.elapsed().as_secs_f64() * 1e3;
                self.latency_ms = Some(ms);
                self.pending = None;
                if let Some(d) = self.demo.as_mut() {
                    d.latencies.push(ms);
                }
            }
        }
        let now = Instant::now();
        if now.duration_since(self.rate.0).as_secs_f64() >= 1.0 {
            self.rate = (now, self.shown, (self.shown - self.rate.1) as f64 / now.duration_since(self.rate.0).as_secs_f64());
            // Skip the first second (window and GPU start-up) when averaging.
            if let Some(d) = self.demo.as_mut()
                && d.start.elapsed().as_secs_f64() > 1.5
            {
                d.rates.push(self.rate.2);
            }
        }

        egui::Panel::top("hud").show(ui, |ui| {
            let s = &self.stats;
            ui.horizontal_wrapped(|ui| {
                ui.monospace(format!(
                    "{}  |  showing {:.1} fps (clip {:.0})  |  clip {} {}  |  drop keys {}  |  decoded {}  skipped keys {}  errors {}  |  key-to-screen {}",
                    self.backend,
                    self.rate.2,
                    self.fps,
                    self.current.0 + 1,
                    self.clips[self.current.0].name,
                    if s.drop_keys.load(Ordering::Relaxed) { "ON" } else { "off" },
                    s.decoded.load(Ordering::Relaxed),
                    s.skipped_keys.load(Ordering::Relaxed),
                    s.errors.load(Ordering::Relaxed),
                    self.latency_ms.map_or("-".into(), |m| format!("{m:.0} ms")),
                ));
            });
            let err = self.stats.last_error.lock().map(|e| e.clone()).unwrap_or_default();
            ui.monospace(format!("K drop keys · 1/2/3 splice to clip · R restart · Space pause{}", if err.is_empty() { String::new() } else { format!("  |  last error: {err}") }));
        });
        egui::CentralPanel::default().show(ui, |ui| {
            if let Some((id, size)) = self.tex {
                let avail = ui.available_size();
                let scale = (avail.x / size.x).min(avail.y / size.y).min(1.0);
                ui.centered_and_justified(|ui| ui.image(egui::load::SizedTexture::new(id, size * scale)));
            }
        });
        ui.ctx().request_repaint();
    }
}

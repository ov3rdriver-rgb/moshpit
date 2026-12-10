//! `cli play`: play a comp in real time, in a window with its sound, or headless for a measurement.

use crate::Files;
use anyhow::{Result, anyhow, bail};
use eframe::egui;
use modulate::Timeline;
use session::player::{MakeProvider, Options, Player};
use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

pub fn run(args: Vec<String>) -> Result<()> {
    let (mut input, mut comp, mut from, mut size, mut headless, mut seconds, mut muted) = (None, None, 0usize, Some(960.0), false, 10.0, false);
    let mut it = args.into_iter();
    while let Some(a) = it.next() {
        let mut val = |n: &str| it.next().ok_or_else(|| anyhow!("{n} needs a value"));
        match a.as_str() {
            "--comp" => comp = Some(val("--comp")?),
            "--from" => from = val("--from")?.parse()?,
            "--size" => size = Some(val("--size")?.parse()?),
            "--full" => size = None,
            "--headless" => headless = true,
            "--seconds" => seconds = val("--seconds")?.parse()?,
            "--mute" => muted = true,
            s if s.starts_with('-') => bail!("unknown option {s}"),
            s => input = Some(s.to_string()),
        }
    }
    let input = input.ok_or_else(|| anyhow!("no project"))?;
    let json: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&input)?)?;
    let dir = Path::new(&input).parent().map(Path::to_path_buf).unwrap_or_default();
    let abs = |r: &str| {
        let p = Path::new(r);
        if p.is_absolute() { r.to_string() } else { dir.join(p).to_string_lossy().into_owned() }
    };
    let project = model::from_value(&json, &abs, &engine::Schemas)?;
    let tl = Arc::new(Timeline::of(&project).map_err(|e| anyhow!(e))?);
    let c = match &comp {
        Some(c) => tl.comps.iter().find(|x| &x.id == c || &x.name == c).ok_or_else(|| anyhow!("No comp {c}."))?,
        None => tl.comp(&project.main().id).unwrap(),
    };
    let lib = Arc::new(media::Library::new());
    let mut notes = vec![];
    let sampler = audio::cache::sampler(&lib, &tl, &mut notes).map(|s| Arc::new(s) as Arc<dyn modulate::FeatureSampler + Send + Sync>);
    let sound = c.audio.iter().any(|t| !t.clips.is_empty()).then(|| Arc::new(media::mix::mixdown(&lib, &tl, c, 0.0, c.frames)));
    let l2 = lib.clone();
    // Video pictures are converted and placed on the GPU when there is one (MOSHPIT_GPU=off: the CPU).
    let vgpu = session::files::shared_gpu();
    let video_on = vgpu.as_ref().map_or("video on the CPU".to_string(), |g| format!("video on {}", g.adapter));
    let make: MakeProvider = Arc::new(move || Box::new(Files::new(l2.clone()).with_gpu(vgpu.clone())));
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get()).min(12);
    let opts = Options { comp: c.id.clone(), from, long_side: size, threads, looping: !headless, muted, to: None, loop_from: None, cache_bytes: 2 << 30 };
    let player = Player::start(tl.clone(), opts, make, sampler, sound).map_err(|e| anyhow!(e))?;
    let clock = match player.clock.device() {
        Some(d) => format!("audio clock ({d})"),
        None => "frame clock (no sound or no device)".into(),
    };
    if headless {
        let mut player = player;
        let t = Instant::now();
        let mut lat = vec![];
        while t.elapsed().as_secs_f64() < seconds && !player.finished() {
            if let Some((f, _)) = player.take() {
                lat.push(player.clock.now() * c.fps - f as f64);
            }
            if let Some(e) = player.error() {
                bail!(e);
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        let el = t.elapsed().as_secs_f64();
        let s = player.stats();
        let following = player.clock.following_audio();
        player.stop();
        if std::env::var_os("MOSHPIT_AHEAD_STATS").is_some() {
            eprintln!("{}", media::ahead_stats());
        }
        if std::env::var_os("MOSHPIT_STAGE_STATS").is_some() {
            eprintln!("stages: {}", timeline::stage_stats());
            eprintln!("gpu: {}", gpu::video::stats());
        }
        let mean_late = if lat.is_empty() { 0.0 } else { lat.iter().sum::<f64>() / lat.len() as f64 / c.fps * 1000.0 };
        println!(
            "{}: {:.1} s at {} px on {threads} threads, {video_on}, {clock}{}: shown {} ({:.1} fps of {}), dropped {}, rendered {}, shown {:.0} ms after their time on average",
            c.name,
            el,
            size.map_or("full".into(), |s| format!("{s}")),
            if following { "" } else { ", fell back to wall time" },
            s.shown,
            s.shown as f64 / el,
            c.fps,
            s.dropped,
            s.rendered,
            mean_late
        );
        return Ok(());
    }
    let title = format!("{} — {}", c.name, Path::new(&input).file_name().unwrap_or_default().to_string_lossy());
    let options = eframe::NativeOptions { renderer: eframe::Renderer::Wgpu, viewport: egui::ViewportBuilder::default().with_inner_size([1280.0, 800.0]).with_title(title), ..Default::default() };
    let fps = c.fps;
    eframe::run_native("play", options, Box::new(move |_| Ok(Box::new(View { player: Some(player), tex: None, frame: 0, rate: (Instant::now(), 0, 0.0), clock, fps }))))
        .map_err(|e| anyhow!("{e}"))
}

struct View {
    player: Option<Player>,
    tex: Option<egui::TextureHandle>,
    frame: usize,
    rate: (Instant, usize, f64),
    clock: String,
    fps: f64,
}

impl eframe::App for View {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let Some(player) = self.player.as_mut() else { return };
        if let Some((f, img)) = player.take() {
            self.frame = f;
            let ci = egui::ColorImage::from_rgba_unmultiplied([img.width, img.height], &img.data);
            match &mut self.tex {
                Some(t) => t.set(ci, egui::TextureOptions::LINEAR),
                None => self.tex = Some(ui.ctx().load_texture("frame", ci, egui::TextureOptions::LINEAR)),
            }
        }
        let s = player.stats();
        let now = Instant::now();
        if now.duration_since(self.rate.0).as_secs_f64() >= 1.0 {
            self.rate = (now, s.shown, (s.shown - self.rate.1) as f64 / now.duration_since(self.rate.0).as_secs_f64());
        }
        let err = player.error();
        egui::Panel::top("hud").show(ui, |ui| {
            ui.monospace(format!(
                "frame {}  |  {:.1} fps of {}  |  dropped {}  |  {}{}{}",
                self.frame,
                self.rate.2,
                self.fps,
                s.dropped,
                self.clock,
                if player.clock.following_audio() || player.clock.device().is_none() { "" } else { " (stalled: wall time)" },
                err.map(|e| format!("  |  error: {e}")).unwrap_or_default()
            ));
        });
        egui::CentralPanel::default().show(ui, |ui| {
            if let Some(t) = &self.tex {
                let size = t.size_vec2();
                let avail = ui.available_size();
                let scale = (avail.x / size.x).min(avail.y / size.y);
                ui.centered_and_justified(|ui| ui.image(egui::load::SizedTexture::new(t.id(), size * scale)));
            }
        });
        ui.ctx().request_repaint();
    }

    fn on_exit(&mut self) {
        if let Some(p) = self.player.take() {
            p.stop();
        }
    }
}

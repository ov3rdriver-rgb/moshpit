//! The command line (working name `cli`). `cli render` writes one frame of a `.mosh` project as a PNG, or a
//! range of frames as an H.264 MP4, a ProRes 4444 MOV (with the comp's sound) or a PNG sequence; it also renders
//! prototype presets (v1 JSON) over source images. `--watch` renders again when the project or its media change;
//! `variations` and `batch` render seeds and folders (jobs.rs); `mcp` is the MCP server (crates/control).

mod bench;
mod jobs;
mod play;
mod serve;

// Frames are large and many threads allocate them at once: Windows' default heap serialises that.
#[global_allocator]
static ALLOC: mimalloc::MiMalloc = mimalloc::MiMalloc;

use anyhow::{Context, Result, anyhow, bail};
use engine::io::save_png;
use engine::{Frame, apply_recipe, flatten, import_preset_v1, render_still};
use media::Library;
use media::export::{Exporter, Format};
use modulate::Timeline;
use std::path::{Path, PathBuf};
use timeline::Session;

const USAGE: &str = "usage:
  cli render <project.mosh> -o <out.png> [--comp <id or name>] [--frame <n>] [--size <px>] [--no-flatten] [--times]
  cli render <project.mosh> -o <out.mp4 | out.mov | out.webm | out.gif | out_%05d.png> [--format h264|prores4444|vp9|gif|png-seq]
             [--comp <id or name>] [--from <frame>] [--to <frame>] [--size <px>] [--audio tracks|video|none] [--encoder auto|hardware|software]
             [--effort fast|balanced|best] [--fps <rate>] [--gpu] [--range <in>-<out>] [--watch]
  cli variations <project.mosh> -n <count> -o <dir> [--comp <id or name>] [--size <px>] [--frame <n>]
             one PNG per seed, variation-<seed>.png, the seeds spread from the comp's (a run repeats)
  cli batch --recipe <name> --in <dir> -o <dir> [--variations <n>] [--size <px>]
             every PNG / JPEG in the folder through a recipe, <name>-<i>.png
  cli mcp                the MCP server (stdio) over a running app's or `cli serve`'s control API
  cli render <preset.json> -o <out.png> --source <image> [--source <image>…] [--recipe <name>] [--seed <n>]
             [--size <px>] [--frame <n>] [--no-flatten]
  cli effects            list the effects and their params
  cli analyze <audio or video file> [-o <out.json>]   level, bands, flux, onsets, tempo and key
  cli play <project.mosh> [--comp <id or name>] [--from <frame>] [--size <px> | --full] [--mute]
             [--headless [--seconds <s>]]   play in real time with sound (headless: measure fps and drops)
  cli bench [--gpu]      the ARCHITECTURE.md performance budgets, on media it makes itself
  cli serve [<project.mosh> | --new <image>…]   a headless session with the control API (WebSocket JSON-RPC,
             ~/.moshpit/control.json), which the MCP server drives

One PNG is one frame, flattened onto the comp's background (white or black) unless --no-flatten. A video or a
sequence covers --from (default 0) to --to (default the comp's end), rendered in order. .mp4 is H.264 with AAC
sound, .mov ProRes 4444 with alpha and PCM sound, .webm VP9 with alpha and Opus sound, .gif a looping GIF (a palette
per frame, 1-bit alpha), a PNG name with %0Nd (or --format png-seq) a sequence
numbered from 1. --size sets the long side (default: the comp's). H.264 uses the OS's hardware encoder when there is one (--encoder software: FilmCraft's, the same file on every machine); --effort sets how hard the software encoder works (fast by default). --gpu runs effects with GPU kernels, track blends and
dissolves on the GPU (correct, not yet faster: each step reads its frame back).";

/// Read an image file into a frame: PNG, or baseline JPEG (the engine's codec).
pub fn load_image(path: &str) -> Result<Frame> {
    session::files::load_image(path).map_err(|e| anyhow!(e))
}

#[derive(Default)]
struct Args {
    input: PathBuf,
    out: String,
    comp: Option<String>,
    frame: Option<f64>,
    from: Option<f64>,
    to: Option<f64>,
    size: Option<f64>,
    format: Option<Format>,
    audio: session::export::Soundtrack,
    sources: Vec<String>,
    recipe: Option<String>,
    seed: Option<f64>,
    flatten: bool,
    gpu: bool,
    effort: media::export::Effort,
    /// The file's frame rate (the comp's when not given).
    fps: Option<f64>,
    encoder: media::export::Encoder,
    watch: bool,
    times: bool,
}

fn parse(mut it: impl Iterator<Item = String>) -> Result<Args> {
    let mut a = Args { flatten: true, ..Args::default() };
    let mut input = None;
    let mut out = None;
    while let Some(x) = it.next() {
        let mut val = |name: &str| it.next().ok_or_else(|| anyhow!("{name} needs a value"));
        match x.as_str() {
            "-o" | "--out" => out = Some(val("-o")?),
            "--comp" => a.comp = Some(val("--comp")?),
            "--frame" => a.frame = Some(val("--frame")?.parse().context("--frame")?),
            "--from" => a.from = Some(val("--from")?.parse().context("--from")?),
            "--to" => a.to = Some(val("--to")?.parse().context("--to")?),
            "--range" => {
                // The Electron CLI's form: <in>-<out> in frames, the end exclusive.
                let v = val("--range")?;
                let (i, o) = v.split_once('-').and_then(|(i, o)| Some((i.parse::<f64>().ok()?, o.parse::<f64>().ok()?))).ok_or_else(|| anyhow!("--range is <in>-<out> in frames, e.g. 0-120"))?;
                (a.from, a.to) = (Some(i), Some(o));
            }
            "--watch" => a.watch = true,
            "--size" => a.size = Some(val("--size")?.parse().context("--size")?),
            "--format" => {
                let f = val("--format")?;
                a.format = Some(Format::parse(&f).ok_or_else(|| anyhow!("unknown format {f} ({})", Format::NAMES))?);
            }
            "--audio" => {
                let v = val("--audio")?;
                a.audio = session::export::Soundtrack::parse(&v).ok_or_else(|| anyhow!("--audio is tracks, video or none, not {v}"))?;
            }
            "--source" => a.sources.push(val("--source")?),
            "--recipe" => a.recipe = Some(val("--recipe")?),
            "--seed" => a.seed = Some(val("--seed")?.parse().context("--seed")?),
            "--no-flatten" => a.flatten = false,
            "--gpu" => a.gpu = true,
            "--times" => a.times = true,
            "--encoder" => {
                let v = val("--encoder")?;
                a.encoder = media::export::Encoder::parse(&v).ok_or_else(|| anyhow!("--encoder is auto, hardware or software, not {v}"))?;
            }
            "--fps" => {
                let v = val("--fps")?;
                a.fps = Some(v.parse::<f64>().ok().filter(|f| *f > 0.0 && *f <= 240.0).ok_or_else(|| anyhow!("--fps is a frame rate up to 240, not {v}"))?);
            }
            "--effort" => {
                let v = val("--effort")?;
                a.effort = media::export::Effort::parse(&v).ok_or_else(|| anyhow!("--effort is fast, balanced or best, not {v}"))?;
            }
            s if s.starts_with('-') => bail!("unknown option {s}"),
            s => {
                if input.replace(PathBuf::from(s)).is_some() {
                    bail!("one input file at a time");
                }
            }
        }
    }
    a.input = input.ok_or_else(|| anyhow!("no input file"))?;
    a.out = out.ok_or_else(|| anyhow!("no output: -o <out.png | out.mp4 | out.mov | out.webm | out.gif>"))?;
    if a.format.is_none() && Format::of_path(&a.out).is_none() {
        bail!("{}: write .png, .mp4, .mov, .webm or .gif (or pass --format)", a.out);
    }
    Ok(a)
}

pub(crate) use session::files::Files;

fn render(a: &Args) -> Result<(Vec<String>, String)> {
    let text = std::fs::read_to_string(&a.input).with_context(|| format!("reading {}", a.input.display()))?;
    let json: serde_json::Value = serde_json::from_str(&text).with_context(|| format!("{} is not JSON", a.input.display()))?;
    let dir = a.input.parent().map(Path::to_path_buf).unwrap_or_default();
    if json.get("stack").is_some() && json.get("v").is_some() {
        // A prototype preset: a still over the given sources.
        if !a.out.to_ascii_lowercase().ends_with(".png") {
            bail!("a preset renders a PNG");
        }
        let mut still = import_preset_v1(&json).map_err(|e| anyhow!(e))?;
        if let Some(r) = &a.recipe {
            still = apply_recipe(&still, r).map_err(|e| anyhow!(e))?;
        }
        if let Some(s) = a.seed {
            still.seed = s;
        }
        if a.sources.is_empty() {
            bail!("a preset needs --source images");
        }
        let srcs: Vec<Frame> = a.sources.iter().map(|s| load_image(s)).collect::<Result<_>>()?;
        let mut out = render_still(&still, &srcs, a.size.unwrap_or(still.long_side), a.frame.unwrap_or(0.0), None).frame;
        if a.flatten {
            out = flatten(&out, &still.background);
        }
        save_png(&a.out, &out).map_err(|e| anyhow!(e))?;
        return Ok((vec![], a.out.clone()));
    }
    let abs = |r: &str| {
        let p = Path::new(r);
        if p.is_absolute() { r.to_string() } else { dir.join(p).to_string_lossy().into_owned() }
    };
    let project = model::from_value(&json, &abs, &engine::Schemas)?;
    let tl = Timeline::of(&project).map_err(|e| anyhow!(e))?;
    let comp = match &a.comp {
        Some(c) => tl.comps.iter().find(|x| &x.id == c || &x.name == c).ok_or_else(|| anyhow!("No comp {c}."))?,
        None => tl.comp(&project.main().id).unwrap(),
    };
    let lib = std::sync::Arc::new(Library::new());
    // --gpu also converts and places video pictures on the GPU.
    let vgpu = if a.gpu { session::files::shared_gpu() } else { None };
    let files = Files::new(lib.clone()).with_gpu(vgpu.clone());
    // Audio-driven automation, onset seeds and onset triggers read the comp's songs, analysed once and kept.
    let mut analysis_notes = vec![];
    let sampler = audio::cache::sampler(&lib, &tl, &mut analysis_notes);
    for n in &analysis_notes {
        files.note(n.clone());
    }
    let gpu = if a.gpu { gpu::WgpuGpu::new() } else { None };
    let gpu_ref = gpu.as_ref().map(|g| g as &dyn engine::gpu::Gpu);
    let last = comp.frames.max(1.0);
    let format = a.format.or_else(|| Format::of_path(&a.out)).unwrap();
    let pattern = a.out.contains('%');
    let one = format == Format::PngSeq && !pattern && a.format.is_none() && a.from.is_none() && a.to.is_none();
    if one {
        let f = a.frame.unwrap_or(0.0);
        if f < 0.0 || f >= last {
            bail!("frame {f} is outside {} (0–{})", comp.name, last - 1.0);
        }
        let mut session = Session::new(&tl, &files).with_gpu(gpu_ref);
        if let Some(s) = &sampler {
            session = session.with_sampler(s);
        }
        engine::timing::enable(a.times);
        let t0 = std::time::Instant::now();
        let mut out = session.render(&comp.id, f, a.size).map_err(|e| anyhow!(e))?;
        if a.times {
            // Each effect's time, as the rack shows it, and the whole frame (decoding included).
            eprintln!("frame {f}: {:.1} ms in all", t0.elapsed().as_secs_f64() * 1000.0);
            for t in &comp.tracks {
                for k in &t.clips {
                    if f < k.start || f >= k.start + k.length {
                        continue;
                    }
                    for fx in &k.chain {
                        if let Some(ms) = engine::timing::ms(&fx.id) {
                            eprintln!("  {:<12} {:<12} {:>8.1} ms", t.name, fx.kind, ms);
                        }
                    }
                }
            }
        }
        if a.flatten {
            out = flatten(&out, &comp.background);
        }
        save_png(&a.out, &out).map_err(|e| anyhow!(e))?;
        return Ok((files.errors.into_inner(), a.out.clone()));
    }
    let (from, to) = (a.from.unwrap_or(0.0).max(0.0), a.to.unwrap_or(last).min(last));
    if to <= from {
        bail!("nothing to render: --from {from} --to {to} ({} has {last} frames)", comp.name);
    }
    if gpu_ref.is_none() || format.sound_only() || a.fps.is_some() {
        // The app's export path (session::export): every core, in order, with progress.
        let job = session::export::Job { out: a.out.clone(), format, comp: comp.id.clone(), from, to, size: a.size, audio: a.audio, encoder: a.encoder, effort: a.effort, only_track: None, gpu: a.gpu, fps: a.fps };
        let n = (to - from) as usize;
        let encoder = session::export::run(&project, &job, lib.clone(), &mut |done, total| {
            if done % 25 == 0 || done == total {
                eprint!("\rframe {done}/{total}");
            }
            true
        })
        .map_err(|e| anyhow!(e))?;
        eprintln!("\nencoder: {encoder}");
        let what = if format == Format::PngSeq { format!("{} … {}", media::export::png_path(&a.out, 0).display(), media::export::png_path(&a.out, n - 1).display()) } else { a.out.clone() };
        return Ok((files.errors.into_inner(), what));
    }
    let (w, h) = Session::new(&tl, &files).comp_size(comp, a.size.unwrap_or(comp.long_side), 0);
    let audio = (a.audio == session::export::Soundtrack::Tracks && format.has_audio() && comp.audio.iter().any(|t| !t.clips.is_empty())).then(|| media::mix::mixdown(&files.lib, &tl, comp, from, to));
    let mut ex = Exporter::create_full(format, &a.out, w, h, comp.fps, audio, a.effort, a.encoder).map_err(|e| anyhow!(e))?;
    let encoder = ex.encoder();
    let n = (to - from) as usize;
    let frames: Vec<f64> = (0..n).map(|i| from + i as f64).collect();
    let mut sink = |i: usize, frame: Frame| -> Result<(), String> {
        ex.write(&frame)?;
        if (i + 1) % 25 == 0 || i + 1 == n {
            eprint!("\rframe {}/{n}", i + 1);
        }
        Ok(())
    };
    if let Some(g) = gpu_ref {
        // The GPU belongs to this thread: render in order here.
        let mut session = Session::new(&tl, &files).with_cache(1 << 30).with_gpu(Some(g));
        if let Some(s) = &sampler {
            session = session.with_sampler(s);
        }
        for (i, f) in frames.iter().enumerate() {
            let frame = session.render(&comp.id, *f, a.size).map_err(|e| anyhow!(e))?;
            sink(i, frame).map_err(|e| anyhow!(e))?;
        }
    } else {
        let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
        let make = || Files::new(lib.clone()).with_gpu(vgpu.clone());
        timeline::parallel::render_frames(&tl, &comp.id, &frames, a.size, threads, 2 << 30, sampler.as_ref().map(|s| s as &(dyn modulate::FeatureSampler + Sync)), &make, &mut sink).map_err(|e| anyhow!(e))?;
    }    eprintln!();
    ex.finish().map_err(|e| anyhow!(e))?;
    eprintln!("encoder: {encoder}");
    let what = if format == Format::PngSeq {
        format!("{} … {}", media::export::png_path(&a.out, 0).display(), media::export::png_path(&a.out, n - 1).display())
    } else {
        a.out.clone()
    };
    Ok((files.errors.into_inner(), what))
}

/// `cli analyze`: the analysis the app keeps for a song (JSON as the Electron app writes it), and a summary.
fn analyze_cmd(args: Vec<String>) -> Result<()> {
    let (mut input, mut out) = (None, None);
    let mut it = args.into_iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "-o" | "--out" => out = it.next(),
            s if s.starts_with('-') => bail!("unknown option {s}"),
            s => input = Some(s.to_string()),
        }
    }
    let input = input.ok_or_else(|| anyhow!("no input file"))?;
    let t = std::time::Instant::now();
    let pcm = Library::new().mono(&input, 22050).map_err(|e| anyhow!(e))?;
    let a = audio::analyze(&pcm, 22050.0);
    if let Some(o) = &out {
        std::fs::write(o, serde_json::to_string(&a)?)?;
    }
    let key = a.key.as_ref().map(|k| format!("{} ({:.0}% sure)", k.name, k.confidence * 100.0)).unwrap_or_default();
    println!("{input}: {:.1} s, {} BPM ({:.0}% sure), first beat at {} s, {} onsets, key {key}, in {} ms", a.duration, a.tempo.bpm, a.tempo.confidence * 100.0, a.tempo.offset, a.onsets.len(), t.elapsed().as_millis());
    let band = |b: &str| a.transients.iter().filter(|x| x.band == b).count();
    println!("  {} beats, {} bars (first downbeat at {} s), transients: {} low, {} mid, {} high", a.beats.len(), a.downbeats.len(), a.downbeats.first().map_or("-".into(), |d| d.to_string()), band("low"), band("mid"), band("high"));
    Ok(())
}

fn main() {
    // The vision models, when installed (face mesh, face boxes, the AI cut-out); without them effects use their
    // classic finders.
    let _ = vision::install();
    #[cfg(feature = "motion")]
    session::files::install_motion();
    let mut args = std::env::args().skip(1);
    let cmd = args.next();
    let result = match cmd.as_deref() {
        Some("render") => parse(args).and_then(|a| {
            let once = || -> Result<()> {
                let t = std::time::Instant::now();
                let (warnings, what) = render(&a)?;
                for w in warnings {
                    eprintln!("note: {w}");
                }
                println!("wrote {what} in {} ms", t.elapsed().as_millis());
                Ok(())
            };
            if !a.watch {
                return once();
            }
            // Watch: render again whenever the project or its media change, until stopped (Ctrl+C). A failed
            // render is reported and waited out.
            loop {
                // The files as they are before this render reads them.
                let list = jobs::watched(&a.input);
                let before = jobs::stamps(&list);
                if let Err(e) = once() {
                    println!("render failed: {e:#}");
                }
                println!("watching for changes (Ctrl+C to stop)…");
                let changed = jobs::wait_change(&list, &before);
                println!("{} changed", changed.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
            }
        }),
        Some("variations") => jobs::variations(args.collect()),
        Some("batch") => jobs::batch(args.collect()),
        Some("mcp") => control::mcp::serve_stdio().map_err(|e| anyhow!(e)),
        Some("analyze") => analyze_cmd(args.collect()),
        Some("play") => play::run(args.collect()),
        Some("serve") => serve::run(args.collect()),
        Some("bench") => bench::run(args.any(|a| a == "--gpu")),
        Some("effects") => {
            for e in engine::effects() {
                let keys: Vec<&str> = e.params.iter().map(|d| d.key).collect();
                println!("{:<10} {:<18} {}", e.kind, e.label, keys.join(" "));
            }
            Ok(())
        }
        _ => {
            eprintln!("{USAGE}");
            std::process::exit(2);
        }
    };
    if let Err(e) = result {
        eprintln!("error: {e:#}");
        std::process::exit(1);
    }
}

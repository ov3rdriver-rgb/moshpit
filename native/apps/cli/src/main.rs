//! The command line (working name `cli`). N1: `cli render` writes a PNG of one frame of a `.mosh` project, or of a
//! prototype preset (v1 JSON) over source images. Video export, variations, batch and watch follow in N2.

mod comp;

use anyhow::{Context, Result, anyhow, bail};
use engine::io::{decode_png, save_png};
use engine::{Frame, apply_recipe, flatten, import_preset_v1, render_still};
use std::path::{Path, PathBuf};

const USAGE: &str = "usage:
  cli render <project.mosh> -o <out.png> [--comp <id or name>] [--frame <n>] [--size <px>] [--no-flatten]
  cli render <preset.json> -o <out.png> --source <image> [--source <image>…] [--recipe <name>] [--seed <n>]
             [--size <px>] [--frame <n>] [--no-flatten]
  cli effects            list the effects and their params

--size sets the long side (default: the comp's or preset's). PNG and baseline JPEG images are read.
The output is flattened onto the comp's background (white or black) unless --no-flatten.";

/// Read an image file into a frame: PNG, or baseline JPEG (the engine's codec).
pub fn load_image(path: &str) -> Result<Frame> {
    let bytes = std::fs::read(path).with_context(|| format!("reading {path}"))?;
    if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
        return decode_png(&bytes).map_err(|e| anyhow!("{path}: {e}"));
    }
    if bytes.starts_with(&[0xff, 0xd8]) {
        let d = engine::jpeg::decode(&bytes).ok_or_else(|| anyhow!("{path}: only baseline JPEGs open in N1 (progressive ones follow)"))?;
        return Ok(Frame::from_data(d.width, d.height, d.rgba));
    }
    bail!("{path}: not a PNG or JPEG")
}

struct Args {
    input: PathBuf,
    out: PathBuf,
    comp: Option<String>,
    frame: f64,
    size: Option<f64>,
    sources: Vec<String>,
    recipe: Option<String>,
    seed: Option<f64>,
    flatten: bool,
}

fn parse(mut it: impl Iterator<Item = String>) -> Result<Args> {
    let mut a = Args { input: PathBuf::new(), out: PathBuf::new(), comp: None, frame: 0.0, size: None, sources: vec![], recipe: None, seed: None, flatten: true };
    let mut input = None;
    let mut out = None;
    while let Some(x) = it.next() {
        let mut val = |name: &str| it.next().ok_or_else(|| anyhow!("{name} needs a value"));
        match x.as_str() {
            "-o" | "--out" => out = Some(PathBuf::from(val("-o")?)),
            "--comp" => a.comp = Some(val("--comp")?),
            "--frame" => a.frame = val("--frame")?.parse().context("--frame")?,
            "--size" => a.size = Some(val("--size")?.parse().context("--size")?),
            "--source" => a.sources.push(val("--source")?),
            "--recipe" => a.recipe = Some(val("--recipe")?),
            "--seed" => a.seed = Some(val("--seed")?.parse().context("--seed")?),
            "--no-flatten" => a.flatten = false,
            s if s.starts_with('-') => bail!("unknown option {s}"),
            s => {
                if input.replace(PathBuf::from(s)).is_some() {
                    bail!("one input file at a time");
                }
            }
        }
    }
    a.input = input.ok_or_else(|| anyhow!("no input file"))?;
    a.out = out.ok_or_else(|| anyhow!("no output: -o <out.png>"))?;
    if a.out.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).as_deref() != Some("png") {
        bail!("N1 writes PNG only (video export follows in N2)");
    }
    Ok(a)
}

fn render(a: &Args) -> Result<Vec<String>> {
    let text = std::fs::read_to_string(&a.input).with_context(|| format!("reading {}", a.input.display()))?;
    let json: serde_json::Value = serde_json::from_str(&text).with_context(|| format!("{} is not JSON", a.input.display()))?;
    let dir = a.input.parent().map(Path::to_path_buf).unwrap_or_default();
    if json.get("stack").is_some() && json.get("v").is_some() {
        // A prototype preset: a still over the given sources.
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
        let mut out = render_still(&still, &srcs, a.size.unwrap_or(still.long_side), a.frame, None).frame;
        if a.flatten {
            out = flatten(&out, &still.background);
        }
        save_png(&a.out, &out).map_err(|e| anyhow!(e))?;
        return Ok(vec![]);
    }
    let abs = |r: &str| {
        let p = Path::new(r);
        if p.is_absolute() { r.to_string() } else { dir.join(p).to_string_lossy().into_owned() }
    };
    let project = model::from_value(&json, &abs, &engine::Schemas)?;
    let comp = match &a.comp {
        Some(c) => project.comps.iter().find(|x| &x.id == c || &x.name == c).ok_or_else(|| anyhow!("No comp {c}."))?,
        None => project.main(),
    };
    if a.frame < 0.0 || a.frame >= comp.frames.max(1.0) {
        bail!("frame {} is outside {} (0–{})", a.frame, comp.name, comp.frames - 1.0);
    }
    let mut r = comp::Renderer::new(&project);
    let mut out = r.render(&comp.id, a.frame, a.size, 0)?;
    if a.flatten {
        out = flatten(&out, &comp.background);
    }
    save_png(&a.out, &out).map_err(|e| anyhow!(e))?;
    Ok(r.warnings)
}

fn main() {
    let mut args = std::env::args().skip(1);
    let cmd = args.next();
    let result = match cmd.as_deref() {
        Some("render") => parse(args).and_then(|a| {
            let t = std::time::Instant::now();
            let warnings = render(&a)?;
            for w in warnings {
                eprintln!("note: {w}");
            }
            println!("wrote {} in {} ms", a.out.display(), t.elapsed().as_millis());
            Ok(())
        }),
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

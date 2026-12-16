//! `cli variations`, `cli batch` and `cli render --watch`, as the Electron command line runs them
//! (apps/desktop/src/renderer/cli.ts): N seeds of one frame, every image of a folder through a recipe, and a render
//! that runs again whenever the project or its media change.

use crate::Files;
use anyhow::{Context, Result, anyhow, bail};
use engine::io::save_png;
use media::Library;
use modulate::Timeline;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};
use timeline::Session;

/// The seed of variation `i`: spread from the comp's own, so a run repeats (the Electron CLI's rule).
pub fn seed_of(base: f64, i: usize) -> f64 {
    (base + i as f64 * 7919.0).rem_euclid(1_000_000.0)
}

/// A project file's JSON with its media paths made absolute.
pub fn read_project(path: &Path) -> Result<Value> {
    let text = std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    let mut json: Value = serde_json::from_str(&text).with_context(|| format!("{} is not JSON", path.display()))?;
    let dir = path.parent().map(Path::to_path_buf).unwrap_or_default();
    if let Some(media) = json.get_mut("media").and_then(Value::as_array_mut) {
        for m in media {
            if let Some(p) = m.get("path").and_then(Value::as_str)
                && !Path::new(p).is_absolute()
            {
                m["path"] = json!(dir.join(p).to_string_lossy());
            }
        }
    }
    Ok(json)
}

/// The comp a job names (id or name, any case), or the main comp.
fn comp_index(json: &Value, name: Option<&str>) -> Result<usize> {
    let comps = json["comps"].as_array().ok_or_else(|| anyhow!("the project has no comps"))?;
    let i = match name {
        Some(n) => comps.iter().position(|c| c["id"] == json!(n) || c["name"].as_str().is_some_and(|x| x.eq_ignore_ascii_case(n))),
        None => comps.iter().position(|c| c["id"] == json["mainComp"]).or(Some(0)),
    };
    i.ok_or_else(|| {
        let names: Vec<&str> = comps.iter().filter_map(|c| c["name"].as_str()).collect();
        anyhow!("No comp \"{}\". Comps: {}.", name.unwrap_or(""), names.join(", "))
    })
}

/// One frame of a comp as a PNG (`file`: the JSON is a project file's) (flattened onto the comp's background unless `flatten` is off). Returns the size.
fn still(json: &Value, file: bool, comp: usize, frame: f64, size: Option<f64>, flatten: bool, out: &Path, lib: &Arc<Library>) -> Result<(usize, usize)> {
    // A project file's JSON (versioned, migrated), or a project the command layer built in memory.
    let project: model::Project = if file { model::from_value(json, &|p: &str| p.to_string(), &engine::Schemas)? } else { serde_json::from_value(json.clone())? };
    let tl = Timeline::of(&project).map_err(|e| anyhow!(e))?;
    let id = json["comps"][comp]["id"].as_str().unwrap_or_default().to_string();
    let c = tl.comp(&id).ok_or_else(|| anyhow!("no comp {id}"))?;
    let files = Files::new(lib.clone()).with_gpu(None);
    let mut notes = vec![];
    let sampler = audio::cache::sampler(lib, &tl, &mut notes);
    let mut session = Session::new(&tl, &files);
    if let Some(s) = &sampler {
        session = session.with_sampler(s);
    }
    let f = frame.clamp(0.0, (c.frames - 1.0).max(0.0));
    let mut img = session.render(&id, f, size).map_err(|e| anyhow!(e))?;
    if flatten {
        img = engine::flatten(&img, &c.background);
    }
    if let Some(dir) = out.parent() {
        std::fs::create_dir_all(dir)?;
    }
    save_png(out, &img).map_err(|e| anyhow!(e))?;
    for e in files.errors.into_inner() {
        eprintln!("note: {e}");
    }
    Ok((img.width, img.height))
}

struct Opts {
    input: Option<PathBuf>,
    out: Option<PathBuf>,
    comp: Option<String>,
    size: Option<f64>,
    frame: f64,
    count: Option<usize>,
    recipe: Option<String>,
    dir: Option<PathBuf>,
    flatten: bool,
}

fn opts(args: Vec<String>, count_flag: &str) -> Result<Opts> {
    let mut o = Opts { input: None, out: None, comp: None, size: None, frame: 0.0, count: None, recipe: None, dir: None, flatten: true };
    let mut it = args.into_iter();
    while let Some(a) = it.next() {
        let mut val = |n: &str| it.next().ok_or_else(|| anyhow!("{n} needs a value"));
        match a.as_str() {
            "-o" | "--out" => o.out = Some(PathBuf::from(val("-o")?)),
            "--comp" => o.comp = Some(val("--comp")?),
            "--size" => o.size = Some(val("--size")?.parse().context("--size")?),
            "--frame" => o.frame = val("--frame")?.parse().context("--frame")?,
            "--recipe" => o.recipe = Some(val("--recipe")?),
            "--in" => o.dir = Some(PathBuf::from(val("--in")?)),
            "--no-flatten" => o.flatten = false,
            s if s == count_flag => {
                let n: usize = val(count_flag)?.parse().with_context(|| count_flag.to_string())?;
                if n == 0 {
                    bail!("{count_flag} must be at least 1");
                }
                o.count = Some(n);
            }
            s if s.starts_with('-') => bail!("unknown option {s}"),
            s => {
                if o.input.replace(PathBuf::from(s)).is_some() {
                    bail!("one project at a time");
                }
            }
        }
    }
    Ok(o)
}

/// `cli variations <project.mosh> -n <count> -o <dir>`: `variation-<seed>.png` for each seed.
pub fn variations(args: Vec<String>) -> Result<()> {
    let o = opts(args, "-n")?;
    let (Some(input), Some(out)) = (o.input, o.out) else { bail!("variations needs a project and -o <dir>") };
    let mut json = read_project(&input)?;
    let ci = comp_index(&json, o.comp.as_deref())?;
    let base = json["comps"][ci]["seed"].as_f64().unwrap_or(0.0);
    let lib = Arc::new(Library::new());
    let t = std::time::Instant::now();
    for i in 0..o.count.unwrap_or(6) {
        let seed = seed_of(base, i);
        json["comps"][ci]["seed"] = json!(seed);
        let path = out.join(format!("variation-{seed}.png"));
        let (w, h) = still(&json, true, ci, o.frame, o.size, o.flatten, &path, &lib)?;
        println!("wrote {} ({w}×{h})", path.display());
    }
    println!("{} variations in {} ms", o.count.unwrap_or(6), t.elapsed().as_millis());
    Ok(())
}

/// The images a batch takes: PNG and JPEG (what the engine decodes), sorted by name.
fn images(dir: &Path) -> Result<(Vec<PathBuf>, Vec<String>)> {
    let mut take = vec![];
    let mut skipped = vec![];
    for e in std::fs::read_dir(dir).with_context(|| format!("reading {}", dir.display()))? {
        let p = e?.path();
        let ext = p.extension().map(|x| x.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
        match ext.as_str() {
            "png" | "jpg" | "jpeg" => take.push(p),
            "webp" | "bmp" => skipped.push(p.file_name().unwrap().to_string_lossy().into_owned()),
            _ => {}
        }
    }
    take.sort();
    skipped.sort();
    Ok((take, skipped))
}

/// `cli batch --recipe <name> --in <dir> -o <dir> [--variations <n>]`: `<stem>-<i>.png` for every image.
pub fn batch(args: Vec<String>) -> Result<()> {
    let o = opts(args, "--variations")?;
    if o.input.is_some() {
        bail!("batch takes its images from --in <dir>");
    }
    let (Some(recipe), Some(dir), Some(out)) = (o.recipe, o.dir, o.out) else { bail!("batch needs --recipe, --in <dir> and -o <dir>") };
    let names: Vec<&str> = engine::still::recipes().iter().map(|(n, _)| *n).collect();
    let Some(recipe) = names.iter().find(|n| n.eq_ignore_ascii_case(&recipe)) else { bail!("No recipe \"{recipe}\". Recipes: {}.", names.join(", ")) };
    let (files, skipped) = images(&dir)?;
    for s in &skipped {
        eprintln!("note: {s} skipped (PNG and JPEG only)");
    }
    if files.is_empty() {
        bail!("No images in {}.", dir.display());
    }
    let count = o.count.unwrap_or(1);
    println!("batch: {} image{} × {count} with \"{recipe}\"", files.len(), if files.len() == 1 { "" } else { "s" });
    let lib = Arc::new(Library::new());
    let t = std::time::Instant::now();
    for path in &files {
        let item = crate::serve::image_item(&path.to_string_lossy())?;
        let p = commands::new_project(vec![item]);
        let clip = p["comps"][0]["tracks"][0]["clips"][0]["id"].clone();
        let (mut p, _) = commands::run_command(&p, "recipe.apply", &json!({ "clip": clip, "recipe": recipe })).map_err(|e| anyhow!("{e}"))?;
        let base = p["comps"][0]["seed"].as_f64().unwrap_or(0.0);
        let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        for i in 0..count {
            p["comps"][0]["seed"] = json!(seed_of(base, i));
            let dest = out.join(format!("{stem}-{}.png", i + 1));
            let (w, h) = still(&p, false, 0, o.frame, o.size, o.flatten, &dest, &lib)?;
            println!("wrote {} ({w}×{h})", dest.display());
        }
    }
    println!("batch done in {} ms", t.elapsed().as_millis());
    Ok(())
}

/// The files a render reads: the project and every media file it names.
pub fn watched(project: &Path) -> Vec<PathBuf> {
    let mut v = vec![project.to_path_buf()];
    if let Ok(json) = read_project(project) {
        for m in json["media"].as_array().into_iter().flatten() {
            if let Some(p) = m["path"].as_str() {
                v.push(PathBuf::from(p));
            }
        }
    }
    v
}

/// Each file's time and size now (None for one that is missing).
pub type Stamps = Vec<Option<(SystemTime, u64)>>;

pub fn stamps(paths: &[PathBuf]) -> Stamps {
    paths.iter().map(|p| std::fs::metadata(p).ok().and_then(|m| Some((m.modified().ok()?, m.len())))).collect()
}

/// Wait until one of the files differs from `before` (its stamps taken before the render that read them, so a
/// change made while rendering counts: taken after it, that change was never seen), and settles (a save's
/// several writes count once). Returns it.
pub fn wait_change(paths: &[PathBuf], before: &Stamps) -> PathBuf {
    loop {
        std::thread::sleep(Duration::from_millis(200));
        let now = stamps(paths);
        if let Some(i) = (0..paths.len()).find(|&i| now[i] != before[i]) {
            // Settle: until two looks 300 ms apart agree.
            let mut last = now;
            loop {
                std::thread::sleep(Duration::from_millis(300));
                let again = stamps(paths);
                if again == last {
                    return paths[i].clone();
                }
                last = again;
            }
        }
    }
}

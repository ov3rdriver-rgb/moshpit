//! Keeping more than one state of a project: numbered versions (`song.mosh` → `song-v2.mosh` → `song-v3.mosh`),
//! and collecting a project with every file it uses into one folder, to archive it or move it to another machine.

use serde_json::{Value, json};
use std::path::{Path, PathBuf};

/// The next version's file beside `path`: `-v<n+1>` after a name that ends `-v<n>` (its zeros kept), else `-v2`;
/// numbers already taken (says `taken`) are passed over.
pub fn next_version(path: &Path, taken: &dyn Fn(&Path) -> bool) -> PathBuf {
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "Untitled".into());
    let ext = path.extension().map(|e| e.to_string_lossy().into_owned()).unwrap_or_else(|| "mosh".into());
    let (base, mut n, width) = match stem.rfind("-v") {
        Some(i) if stem.len() > i + 2 && stem[i + 2..].chars().all(|c| c.is_ascii_digit()) && stem.len() - i - 2 <= 6 => (stem[..i].to_string(), stem[i + 2..].parse::<u64>().unwrap_or(1), stem.len() - i - 2),
        _ => (stem.clone(), 1, 1),
    };
    loop {
        n += 1;
        let p = path.with_file_name(format!("{base}-v{n:0width$}.{ext}"));
        if !taken(&p) {
            return p;
        }
    }
}

/// What a collect did.
#[derive(Debug, Default, PartialEq)]
pub struct Collected {
    pub file: PathBuf,
    pub copied: usize,
    pub bytes: u64,
    /// Media whose file was not found (by name): left pointing where it did.
    pub missing: Vec<String>,
}

/// Write a copy of `project` as `<folder>/<stem>.mosh` with every media file it uses copied into
/// `<folder>/<stem>.media` (two files of one name get different names there). The project given is not changed.
pub fn collect(project: &Value, folder: &Path, stem: &str) -> Result<Collected, String> {
    let mut p = project.clone();
    let media_dir = folder.join(format!("{stem}.media"));
    let mut out = Collected { file: folder.join(format!("{stem}.mosh")), ..Default::default() };
    // Source file → its copy, so an item used twice is copied once.
    let mut done: Vec<(PathBuf, PathBuf)> = vec![];
    for m in p.get_mut("media").and_then(Value::as_array_mut).into_iter().flatten() {
        let Some(from) = m["path"].as_str().filter(|s| !s.is_empty()).map(PathBuf::from) else { continue };
        if !from.is_file() {
            out.missing.push(m["name"].as_str().unwrap_or("media").to_string());
            continue;
        }
        let to = match done.iter().find(|(f, _)| *f == from) {
            Some((_, t)) => t.clone(),
            None => {
                let name = from.file_name().ok_or("a media path has no file name")?.to_string_lossy().into_owned();
                let (stem, ext) = match name.rsplit_once('.') {
                    Some((s, e)) => (s.to_string(), format!(".{e}")),
                    None => (name.clone(), String::new()),
                };
                let to = (1..).map(|i| media_dir.join(if i == 1 { name.clone() } else { format!("{stem}-{i}{ext}") })).find(|c| !done.iter().any(|(_, t)| t == c)).unwrap();
                std::fs::create_dir_all(&media_dir).map_err(|e| format!("{}: {e}", media_dir.display()))?;
                out.bytes += std::fs::copy(&from, &to).map_err(|e| format!("copying {}: {e}", from.display()))?;
                out.copied += 1;
                done.push((from.clone(), to.clone()));
                to
            }
        };
        m["path"] = json!(to.to_string_lossy());
    }
    std::fs::create_dir_all(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    control::save_project(&p, &out.file)?;
    Ok(out)
}

/// A size in words: "3.2 MB".
pub fn size(bytes: u64) -> String {
    match bytes {
        0..=1023 => format!("{bytes} B"),
        1024..=1_048_575 => format!("{:.0} KB", bytes as f64 / 1024.0),
        1_048_576..=1_073_741_823 => format!("{:.1} MB", bytes as f64 / 1_048_576.0),
        _ => format!("{:.2} GB", bytes as f64 / 1_073_741_824.0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_count_up_and_pass_over_taken_names() {
        let none = |_: &Path| false;
        let name = |p: PathBuf| p.file_name().unwrap().to_string_lossy().into_owned();
        assert_eq!(name(next_version(Path::new("d/song.mosh"), &none)), "song-v2.mosh");
        assert_eq!(name(next_version(Path::new("d/song-v2.mosh"), &none)), "song-v3.mosh");
        assert_eq!(name(next_version(Path::new("d/song-v009.mosh"), &none)), "song-v010.mosh");
        // "-v" that isn't a number is part of the name.
        assert_eq!(name(next_version(Path::new("d/live-vibes.mosh"), &none)), "live-vibes-v2.mosh");
        let taken = |p: &Path| ["song-v3.mosh", "song-v4.mosh"].contains(&p.file_name().unwrap().to_string_lossy().as_ref());
        assert_eq!(name(next_version(Path::new("d/song-v2.mosh"), &taken)), "song-v5.mosh");
        assert_eq!(next_version(Path::new("d/song.mosh"), &none).parent(), Some(Path::new("d")));
    }

    #[test]
    fn sizes_read_in_words() {
        assert_eq!((size(900), size(20_480), size(3_355_443), size(2_147_483_648)), ("900 B".into(), "20 KB".into(), "3.2 MB".into(), "2.00 GB".into()));
    }
}

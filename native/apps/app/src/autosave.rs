//! Autosave and recovery (the Electron app's autosave): every 30 s unsaved work is written as a snapshot, one file
//! per project (by its path, or "untitled"), with where you were. Saving removes the project's snapshot and a clean
//! quit removes this session's; at launch any left behind (the app crashed or was killed) are offered for recovery,
//! newest first, and dropped once answered.
//!
//! Snapshots live in `%LOCALAPPDATA%\moshpit-native\autosave` (`MOSHPIT_AUTOSAVE_DIR` moves them,
//! `MOSHPIT_AUTOSAVE_SECONDS` changes the interval). A session driven by a script (`MOSHPIT_CONTROL_FILE` set)
//! doesn't autosave unless `MOSHPIT_AUTOSAVE_DIR` is set too, so tests never touch your snapshots.

use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Where snapshots go, or None when autosave is off.
pub fn dir() -> Option<PathBuf> {
    if let Some(d) = std::env::var_os("MOSHPIT_AUTOSAVE_DIR") {
        return Some(PathBuf::from(d));
    }
    if std::env::var_os("MOSHPIT_CONTROL_FILE").is_some() {
        return None;
    }
    let base = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    Some(base.join("moshpit-native").join("autosave"))
}

/// Seconds between snapshots as Settings has it (f64 bits; 30 until set).
static SECONDS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Set the time between snapshots (Settings); `MOSHPIT_AUTOSAVE_SECONDS` still wins.
pub fn set_interval(seconds: f64) {
    SECONDS.store(seconds.max(1.0).to_bits(), std::sync::atomic::Ordering::Relaxed);
}

fn interval() -> Duration {
    let set = f64::from_bits(SECONDS.load(std::sync::atomic::Ordering::Relaxed));
    let s = std::env::var("MOSHPIT_AUTOSAVE_SECONDS").ok().and_then(|v| v.parse::<f64>().ok()).filter(|s| *s > 0.0).unwrap_or(if set >= 1.0 { set } else { 30.0 });
    Duration::from_secs_f64(s)
}

/// The snapshot file of a project (its path, or untitled): its name made safe, the last 120 characters.
fn file(dir: &Path, path: Option<&Path>) -> PathBuf {
    let key = path.map_or_else(|| "untitled".to_string(), |p| p.to_string_lossy().into_owned());
    let safe: String = key.chars().map(|c| if c.is_alphanumeric() || c == '.' || c == '-' || c == '_' { c } else { '_' }).collect();
    let tail: String = safe.chars().rev().take(120).collect::<Vec<_>>().into_iter().rev().collect();
    dir.join(format!("{tail}.json"))
}

/// How many earlier autosaves are kept for each project.
pub const KEPT: usize = 20;

/// Where a project's earlier autosaves are kept: `history` in the autosave folder, one file per autosave, named
/// for the project and the time. Unlike the snapshot for recovery, these stay after a save or a clean quit.
fn history_file(dir: &Path, path: Option<&Path>, time: u64) -> PathBuf {
    let key = file(dir, path).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    dir.join("history").join(format!("{key}__{time:013}.json"))
}

/// The files of `names` (a project's history, any order) beyond the newest `keep`.
fn beyond(mut names: Vec<PathBuf>, keep: usize) -> Vec<PathBuf> {
    names.sort();
    let n = names.len().saturating_sub(keep);
    names.truncate(n);
    names
}

fn history_files(dir: &Path, path: Option<&Path>) -> Vec<PathBuf> {
    let key = file(dir, path).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let prefix = format!("{key}__");
    std::fs::read_dir(dir.join("history")).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "json") && p.file_name().is_some_and(|n| n.to_string_lossy().starts_with(&prefix))).collect()
}

/// A project's earlier autosaves, newest first (without their projects: `read` loads one).
pub fn history(path: Option<&Path>) -> Vec<(PathBuf, u64)> {
    let Some(d) = dir() else { return vec![] };
    let mut v: Vec<(PathBuf, u64)> = history_files(&d, path).into_iter().filter_map(|p| {
        let t = p.file_stem()?.to_string_lossy().rsplit_once("__")?.1.parse::<u64>().ok()?;
        Some((p, t))
    }).collect();
    v.sort_by(|a, b| b.1.cmp(&a.1));
    v
}

/// How long ago a time (milliseconds since 1970) was, in words.
pub fn ago(time: u64) -> String {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
    let s = now.saturating_sub(time) / 1000;
    match s {
        0..=59 => format!("{s} s ago"),
        60..=3599 => format!("{} min ago", s / 60),
        3600..=86399 => format!("{} h ago", s / 3600),
        _ => format!("{} days ago", s / 86400),
    }
}

/// Read one snapshot file.
pub fn read(f: &Path) -> Option<Snapshot> {
    let v: Value = serde_json::from_str(&std::fs::read_to_string(f).ok()?).ok()?;
    Some(Snapshot { file: f.to_path_buf(), project: v.get("project")?.clone(), path: v["path"].as_str().map(PathBuf::from), time: v["time"].as_u64().unwrap_or(0), comp: v["comp"].as_str().unwrap_or("").to_string(), frame: v["frame"].as_f64().unwrap_or(0.0) })
}

/// A snapshot left behind.
#[derive(Clone, Debug)]
pub struct Snapshot {
    pub file: PathBuf,
    /// The project (absolute media paths, as the document holds it).
    pub project: Value,
    pub path: Option<PathBuf>,
    /// Milliseconds since 1970.
    pub time: u64,
    pub comp: String,
    pub frame: f64,
}

impl Snapshot {
    pub fn name(&self) -> String {
        self.path.as_ref().and_then(|p| p.file_name()).map_or_else(|| "an untitled project".into(), |n| n.to_string_lossy().into_owned())
    }
    /// How long ago it was written, in words.
    pub fn when(&self) -> String {
        ago(self.time)
    }
}

/// The snapshots in the folder, newest first (unreadable ones are skipped).
pub fn list() -> Vec<Snapshot> {
    let Some(d) = dir() else { return vec![] };
    let mut v: Vec<Snapshot> = std::fs::read_dir(&d)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
        .filter_map(|e| read(&e.path()))
        .collect();
    v.sort_by(|a, b| b.time.cmp(&a.time));
    v
}

/// Remove snapshot files.
pub fn remove(files: &[PathBuf]) {
    for f in files {
        let _ = std::fs::remove_file(f);
    }
}

/// The autosave timer and what this session wrote.
pub struct Autosave {
    last: Instant,
    /// The document revision last written.
    rev: u64,
    /// Files this session wrote (removed on a clean quit).
    pub written: Vec<PathBuf>,
    /// The document's path and save count last frame.
    path: Option<PathBuf>,
    saves: u64,
}

impl Default for Autosave {
    fn default() -> Self {
        Autosave { last: Instant::now(), rev: 0, written: vec![], path: None, saves: 0 }
    }
}

impl Autosave {
    /// Every interval: write the document if it has unsaved changes not written yet.
    pub fn tick(&mut self, doc: &control::Doc) -> Result<bool, String> {
        if self.last.elapsed() < interval() {
            return Ok(false);
        }
        self.last = Instant::now();
        self.write(doc, false)
    }

    /// Write a snapshot of `doc` (when dirty and changed since the last one, or `force`d).
    pub fn write(&mut self, doc: &control::Doc, force: bool) -> Result<bool, String> {
        let Some(d) = dir() else { return Ok(false) };
        if !doc.dirty() || (!force && doc.rev == self.rev) {
            return Ok(false);
        }
        std::fs::create_dir_all(&d).map_err(|e| format!("autosave: {e}"))?;
        let f = file(&d, doc.path.as_deref());
        let time = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
        let snap = json!({ "project": doc.project, "path": doc.path.as_ref().map(|p| p.to_string_lossy()), "time": time, "comp": doc.comp, "frame": doc.frame() });
        let tmp = f.with_extension("tmp");
        std::fs::write(&tmp, serde_json::to_string(&snap).map_err(|e| e.to_string())?).map_err(|e| format!("autosave: {e}"))?;
        std::fs::rename(&tmp, &f).map_err(|e| format!("autosave: {e}"))?;
        // The same state into the project's history (File > Earlier autosaves), the oldest beyond KEPT dropped.
        let h = history_file(&d, doc.path.as_deref(), time);
        if h.parent().is_some_and(|p| std::fs::create_dir_all(p).is_ok()) && std::fs::copy(&f, &h).is_ok() {
            remove(&beyond(history_files(&d, doc.path.as_deref()), KEPT));
        }
        self.rev = doc.rev;
        if !self.written.contains(&f) {
            self.written.push(f);
        }
        Ok(true)
    }

    /// The project was saved (to `path`, perhaps from `was`, its path before): its snapshots go.
    pub fn saved(&mut self, path: Option<&Path>, was: Option<&Path>) {
        let Some(d) = dir() else { return };
        let gone = [file(&d, path), file(&d, was)];
        remove(&gone);
        self.written.retain(|f| !gone.contains(f));
    }

    /// Each frame: once the document was saved (from the window or the control API, perhaps edited again since) or
    /// has nothing unsaved (another was opened), the snapshots written for it go.
    pub fn follow(&mut self, doc: &control::Doc) {
        let path = doc.path.clone();
        let saved = doc.saves != self.saves;
        self.saves = doc.saves;
        if (saved || !doc.dirty()) && !self.written.is_empty() {
            if let Some(d) = dir() {
                let mine = [file(&d, path.as_deref()), file(&d, self.path.as_deref())];
                if self.written.iter().any(|f| mine.contains(f)) {
                    let was = self.path.clone();
                    self.saved(path.as_deref(), was.as_deref());
                }
            }
        }
        self.path = path;
    }

    /// A clean quit: this session's snapshots go.
    pub fn quit(&mut self) {
        remove(&self.written);
        self.written.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshot_names_are_safe_and_short() {
        let d = Path::new("x");
        assert_eq!(file(d, None), d.join("untitled.json"));
        let f = file(d, Some(Path::new(r"C:\Users\me\My Songs\track one.mosh")));
        let name = f.file_name().unwrap().to_string_lossy().into_owned();
        assert!(!name.contains(['\\', ':', ' ']), "{name}");
        assert!(name.ends_with("track_one.mosh.json"), "{name}");
        let long = "a".repeat(400) + ".mosh";
        assert_eq!(file(d, Some(Path::new(&long))).file_name().unwrap().len(), 125);
    }

    #[test]
    fn history_keeps_the_newest_of_each_project() {
        let d = Path::new("x");
        let h = history_file(d, Some(Path::new("a b.mosh")), 1234);
        assert_eq!(h, d.join("history").join("a_b.mosh__0000000001234.json"));
        // The names sort by time, so the oldest go first.
        let names: Vec<PathBuf> = [5u64, 1, 9, 3].iter().map(|t| history_file(d, None, *t)).collect();
        assert_eq!(beyond(names.clone(), 2), [history_file(d, None, 1), history_file(d, None, 3)]);
        assert!(beyond(names, 4).is_empty());
    }
}

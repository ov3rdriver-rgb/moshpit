//! Recent projects (File > Open recent): the last ten opened or saved, newest first, in
//! `%LOCALAPPDATA%\moshpit-native\recent.json` (`MOSHPIT_RECENT_FILE` moves it; off when `MOSHPIT_CONTROL_FILE` is
//! set without it, as autosave is, so test runs never touch the real list).

use std::path::{Path, PathBuf};

const MAX: usize = 10;

fn file() -> Option<PathBuf> {
    if let Some(f) = std::env::var_os("MOSHPIT_RECENT_FILE") {
        return Some(PathBuf::from(f));
    }
    if std::env::var_os("MOSHPIT_CONTROL_FILE").is_some() {
        return None;
    }
    Some(std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir).join("moshpit-native").join("recent.json"))
}

#[derive(Default)]
pub struct Recent {
    pub paths: Vec<PathBuf>,
    /// The document path last seen (a new one goes to the top).
    seen: Option<PathBuf>,
}

impl Recent {
    pub fn load() -> Recent {
        let paths = file().and_then(|f| std::fs::read_to_string(f).ok()).and_then(|t| serde_json::from_str::<Vec<PathBuf>>(&t).ok()).unwrap_or_default();
        Recent { paths, seen: None }
    }

    /// Follow the document's path: one it wasn't at before (opened, saved as, from the API too) goes to the top.
    pub fn follow(&mut self, path: Option<&Path>) {
        if path == self.seen.as_deref() {
            return;
        }
        self.seen = path.map(Path::to_path_buf);
        if let Some(p) = path {
            self.add(p);
        }
    }

    pub fn add(&mut self, p: &Path) {
        self.paths.retain(|x| x != p);
        self.paths.insert(0, p.to_path_buf());
        self.paths.truncate(MAX);
        self.write();
        // The OS's recent documents too (the taskbar's jump list, Explorer's Recent), outside test runs.
        if file().is_some() {
            os_recent(p);
        }
    }

    /// Forget one (it's gone).
    pub fn forget(&mut self, p: &Path) {
        self.paths.retain(|x| x != p);
        self.write();
    }

    fn write(&self) {
        if let Some(f) = file() {
            if let Some(d) = f.parent() {
                let _ = std::fs::create_dir_all(d);
            }
            let _ = std::fs::write(f, serde_json::to_string_pretty(&self.paths).unwrap_or_default());
        }
    }
}

/// Add a file to Windows' recent documents (SHAddToRecentDocs; the jump list shows the ones of its type).
#[cfg(windows)]
fn os_recent(p: &Path) {
    use std::os::windows::ffi::OsStrExt;
    let wide: Vec<u16> = p.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    // SAFETY: a NUL-terminated wide path that outlives the call, as SHARD_PATHW asks.
    unsafe { windows::Win32::UI::Shell::SHAddToRecentDocs(windows::Win32::UI::Shell::SHARD_PATHW.0 as u32, Some(wide.as_ptr() as *const core::ffi::c_void)) };
}

#[cfg(not(windows))]
fn os_recent(_: &Path) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn newest_first_without_repeats() {
        let mut r = Recent::default();
        for p in ["a.mosh", "b.mosh", "a.mosh"] {
            r.paths.retain(|x| x != Path::new(p));
            r.paths.insert(0, PathBuf::from(p));
        }
        assert_eq!(r.paths, vec![PathBuf::from("a.mosh"), PathBuf::from("b.mosh")]);
    }
}

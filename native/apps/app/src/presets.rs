//! Presets (controller.ts exportPreset / importPreset): a clip's base mix and chain with its comp's seed, size,
//! aspect and background, as the prototype's v1 JSON (`{app, v: 1, seed, size, aspect, bg, base, stack}`), so the
//! prototype, the Electron app and `cli render <preset.json>` all read it. Loading runs `preset.import` on a clip.

use crate::{Action, Snap};
use serde_json::{Value, json};

/// The v1 preset of a clip (None for a graph clip: presets hold a base mix and one chain).
pub fn of_clip(comp: &Value, clip: &Value) -> Result<Value, String> {
    if clip["graph"].is_object() {
        return Err("Presets hold a base mix and one chain: turn the graph back into a stack to save one.".into());
    }
    let c = comp;
    let stack: Vec<Value> = clip["chain"].as_array().into_iter().flatten().map(|f| json!({ "type": f["type"], "on": f["on"].as_bool().unwrap_or(true), "p": f["params"].clone() })).collect();
    Ok(json!({
        "app": "moshpit", "v": 1, "seed": c["seed"], "size": c["longSide"], "aspect": c["aspect"], "bg": c["background"],
        "base": clip["base"].as_object().cloned().unwrap_or_default(), "stack": stack,
    }))
}

/// Save the selected clip's preset to a file the user picks.
pub fn save(s: &Snap) -> Action {
    let Some((_, clip)) = s.selected_clip() else { return Action::Status("Select a clip to save its preset.".into()) };
    let preset = match of_clip(&s.comp, clip) {
        Ok(p) => p,
        Err(e) => return Action::Status(e),
    };
    let name = format!("moshpit-preset-{}.json", s.comp["seed"].as_f64().unwrap_or(0.0));
    let Some(path) = rfd::FileDialog::new().add_filter("Preset", &["json"]).set_file_name(&name).save_file() else { return Action::Status(String::new()) };
    match std::fs::write(&path, serde_json::to_string_pretty(&preset).unwrap_or_default()) {
        Ok(()) => Action::Status(format!("Saved preset {}", path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default())),
        Err(e) => Action::Status(format!("Saving the preset failed: {e}")),
    }
}

/// Load a preset file into a clip (the selected one, else the top one under the playhead).
pub fn load(s: &Snap) -> Vec<Action> {
    let Some(clip) = crate::variations::target_clip(s) else { return vec![Action::Status("Select a clip to load a preset into.".into())] };
    let Some(path) = rfd::FileDialog::new().add_filter("Preset", &["json"]).pick_file() else { return vec![] };
    load_file(&clip, &path)
}

/// `load`, from a known file (the control API).
pub fn load_file(clip: &str, path: &std::path::Path) -> Vec<Action> {
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) => return vec![Action::Status(format!("{}: {e}", path.display()))],
    };
    match serde_json::from_str::<Value>(&text) {
        Ok(preset) => vec![
            Action::PresetLoad(clip.to_string(), preset),
            Action::Status(format!("Loaded preset {}", path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default())),
        ],
        Err(_) => vec![Action::Status("That file is not a Moshpit preset.".into())],
    }
}

/// The preset library: a folder of v1 preset files, listed in the rack (`MOSHPIT_PRESETS_DIR`; beside the settings
/// file otherwise; off when `MOSHPIT_CONTROL_FILE` is set without it, so test runs never touch the real one).
pub fn library_dir() -> Option<std::path::PathBuf> {
    if let Ok(d) = std::env::var("MOSHPIT_PRESETS_DIR") {
        return Some(d.into());
    }
    if std::env::var("MOSHPIT_CONTROL_FILE").is_ok() {
        return None;
    }
    let base = std::env::var("LOCALAPPDATA").map(std::path::PathBuf::from).unwrap_or_else(|_| std::env::temp_dir());
    Some(base.join("moshpit-native").join("presets"))
}

/// The library's presets in a folder: (name, file), by name without regard to case.
pub fn library_in(dir: &std::path::Path) -> Vec<(String, std::path::PathBuf)> {
    let mut out: Vec<(String, std::path::PathBuf)> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("json")))
        .filter_map(|p| Some((p.file_stem()?.to_string_lossy().into_owned(), p)))
        .collect();
    out.sort_by_key(|(n, _)| n.to_lowercase());
    out
}

pub fn library() -> Vec<(String, std::path::PathBuf)> {
    library_dir().map(|d| library_in(&d)).unwrap_or_default()
}

/// A preset's name as a file name: the characters Windows refuses become spaces, runs of spaces one, no dots or
/// spaces at the ends, at most 80 characters. None when nothing is left.
pub fn file_name(name: &str) -> Option<String> {
    let clean: String = name.chars().map(|c| if c.is_control() || "<>:\"/\\|?*".contains(c) { ' ' } else { c }).collect();
    let clean = clean.split_whitespace().collect::<Vec<_>>().join(" ");
    let clean: String = clean.trim_matches(|c: char| c == '.' || c == ' ').chars().take(80).collect();
    let clean = clean.trim_matches(|c: char| c == '.' || c == ' ').to_string();
    (!clean.is_empty()).then_some(clean)
}

/// Keep a clip's preset in a library folder under a name (a preset already there by that name is replaced).
pub fn keep_in(dir: &std::path::Path, name: &str, comp: &Value, clip: &Value) -> Result<std::path::PathBuf, String> {
    let name = file_name(name).ok_or("Give the preset a name.")?;
    let preset = of_clip(comp, clip)?;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let path = dir.join(format!("{name}.json"));
    std::fs::write(&path, serde_json::to_string_pretty(&preset).unwrap_or_default()).map_err(|e| e.to_string())?;
    Ok(path)
}

/// Keep the selected clip's preset in the library.
pub fn keep(s: &Snap, name: &str) -> Action {
    let Some((_, clip)) = s.selected_clip() else { return Action::Status("Select a clip to keep its preset.".into()) };
    let Some(dir) = library_dir() else { return Action::Status("The preset library is off in this run.".into()) };
    match keep_in(&dir, name, &s.comp, clip) {
        Ok(p) => Action::Status(format!("Kept preset {} in the library.", p.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default())),
        Err(e) => Action::Status(format!("Keeping the preset failed: {e}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_become_safe_file_names() {
        assert_eq!(file_name("  Acid / wash: v2?  ").as_deref(), Some("Acid wash v2"));
        assert_eq!(file_name("..melt..").as_deref(), Some("melt"));
        assert_eq!(file_name(" / . "), None);
        assert_eq!(file_name(&"x".repeat(200)).map(|n| n.len()), Some(80));
    }

    #[test]
    fn the_library_keeps_lists_and_replaces() {
        let dir = std::env::temp_dir().join(format!("presets-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let comp = json!({ "seed": 7, "longSide": 1024, "aspect": "1:1", "background": "black" });
        let clip = json!({ "id": "k", "base": { "mode": "blocks" }, "chain": [{ "id": "f1", "type": "rgb", "on": true, "params": { "amount": 5 } }] });
        keep_in(&dir, "zebra", &comp, &clip).unwrap();
        keep_in(&dir, "Acid: wash", &comp, &clip).unwrap();
        keep_in(&dir, "zebra", &comp, &clip).unwrap();
        std::fs::write(dir.join("notes.txt"), "x").unwrap();
        let names: Vec<String> = library_in(&dir).into_iter().map(|(n, _)| n).collect();
        assert_eq!(names, ["Acid wash", "zebra"]);
        let read: Value = serde_json::from_str(&std::fs::read_to_string(dir.join("zebra.json")).unwrap()).unwrap();
        assert_eq!(read["v"], 1);
        assert_eq!(read["stack"][0]["type"], "rgb");
        assert!(keep_in(&dir, " / ", &comp, &clip).is_err());
        assert!(keep_in(&dir, "g", &comp, &json!({ "graph": {} })).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}

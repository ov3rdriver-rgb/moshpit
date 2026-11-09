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
            Action::Run("preset.import".into(), json!({ "clip": clip, "preset": preset })),
            Action::Status(format!("Loaded preset {}", path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default())),
        ],
        Err(_) => vec![Action::Status("That file is not a Moshpit preset.".into())],
    }
}

//! The rack: the selected clip's sources, base mix and effect chain, or (nothing selected) the comp's settings and
//! final chain. Every control is generated from the param schemas; each edit is a command (a slider drag is one
//! undo step).

use crate::theme::{self, T};
use crate::{Action, Snap, panels};
use eframe::egui::{self, RichText};
use engine::params::{Kind, ParamDef};
use serde_json::{Value, json};

/// Output sizes: social, video and print (the long side sets how big effects draw), as the Electron app lists them.
const SIZE_PRESETS: [(&str, i64, i64); 10] = [
    ("1080 × 1080 · square", 1080, 1080),
    ("1080 × 1350 · 4:5 portrait", 1080, 1350),
    ("1080 × 1920 · 9:16 story", 1080, 1920),
    ("1280 × 720 · 720p", 1280, 720),
    ("1920 × 1080 · 1080p", 1920, 1080),
    ("3840 × 2160 · 4K", 3840, 2160),
    ("3600 × 3600 · 12in sleeve, 300 dpi", 3600, 3600),
    ("2480 × 3508 · A4, 300 dpi", 2480, 3508),
    ("3508 × 4961 · A3, 300 dpi", 3508, 4961),
    ("3600 × 5400 · 24 × 36in poster, 150 dpi", 3600, 5400),
];

pub struct View {
    /// Width and height set separately (the shape unlocked).
    size_free: bool,
    /// The preset save / load row is open.
    preset_menu: bool,
    preset: String,
    /// Cycle length in beats (None: the whole clip).
    cycle: Option<f64>,
    steps: i64,
    /// The Comp tab is showing (with nothing selected it always does).
    comp_tab: bool,
    /// The selection last seen.
    seen: Option<String>,
    /// Soloed effects, by chain (target): the one playing alone, and the others that were on before (switched back
    /// on when the solo ends).
    solo: std::collections::HashMap<String, (String, Vec<String>)>,
    /// The effects copied last (also on the system clipboard as text, so Ctrl+V pastes them onto the selected clip).
    fx_clip: Vec<Value>,
    /// The Add effect menu that is open (its chain's target) and its find box.
    find: (String, String),
    /// The effects pinned to the top of the Add effect menu, by kind (kept in the settings).
    pub favs: Vec<String>,
    /// The preset library as last listed (None: list it again), and the name a preset is kept under.
    library: Option<Vec<(String, std::path::PathBuf)>>,
    preset_name: String,
    /// The motion section (a clip of a motion comp): its layers and properties.
    #[cfg(feature = "motion")]
    motion: crate::motion_rack::State,
}

impl Default for View {
    fn default() -> Self {
        View { size_free: false, preset_menu: false, preset: "sine".into(), cycle: Some(4.0), steps: 4, comp_tab: false, seen: None, solo: Default::default(), fx_clip: vec![], find: Default::default(), favs: vec![], library: None, preset_name: String::new(), #[cfg(feature = "motion")] motion: Default::default() }
    }
}

const FIT_KEYS: [&str; 5] = ["fit", "px", "py", "scale", "turn"];

/// The Add effect menu's folders. Every effect is in one (the test below fails for an effect left out); one missing
/// from these still shows, under Other.
const FOLDERS: &[(&str, &[&str])] = &[
    ("Glitch", &["datamosh", "bleed", "jpeg", "glitch", "glitchmap", "slices", "crush", "quad"]),
    ("Sort & smear", &["pixelsort", "flowsort", "drag", "smear", "melt", "stretch"]),
    ("Time & feedback", &["feedback", "echo", "stutter", "strobe", "slitscan"]),
    ("Distort", &["transform", "wave", "twist", "lens", "mirror", "droste", "shatter", "tiles", "flyeye", "wrap3d", "shake", "splitter"]),
    ("Colour & light", &["color", "rgb", "duotone", "solarize", "threshold", "glow", "blur", "edges"]),
    ("Texture & retro", &["noise", "dither", "halftone", "ascii", "vhs", "crt", "coral"]),
    ("Tracking & overlays", &["tracker", "blobs", "track", "vectors", "labels"]),
    ("Faces & cut-outs", &["face", "cutout", "mask"]),
];

/// The folders, each effect by kind, with any effect no folder names under Other.
fn folders() -> Vec<(&'static str, Vec<&'static str>)> {
    let mut out: Vec<(&str, Vec<&str>)> = FOLDERS.iter().map(|(f, k)| (*f, k.to_vec())).collect();
    let rest: Vec<&str> = engine::effects::effects().iter().map(|e| e.kind).filter(|k| !FOLDERS.iter().any(|(_, ks)| ks.contains(k))).collect();
    if !rest.is_empty() {
        out.push(("Other", rest));
    }
    out
}

/// The effects a search finds: every word of it is in the effect's label, kind or folder (case ignored). Those
/// whose name starts with the search come first, then those with it in the name, then the rest, each in the
/// folders' order. An empty search finds none.
fn found(query: &str) -> Vec<&'static str> {
    let q = query.to_lowercase();
    let words: Vec<&str> = q.split_whitespace().collect();
    if words.is_empty() {
        return vec![];
    }
    let mut out = vec![];
    for (folder, kinds) in folders() {
        for kind in kinds {
            let label = engine::effects::effect(kind).map_or(String::new(), |e| e.label.to_lowercase());
            let hay = format!("{label} {kind} {folder}").to_lowercase();
            if words.iter().all(|w| hay.contains(w)) {
                let rank = if label.starts_with(q.trim()) || kind.starts_with(q.trim()) { 0 } else if words.iter().all(|w| label.contains(w) || kind.contains(w)) { 1 } else { 2 };
                out.push((rank, kind));
            }
        }
    }
    out.sort_by_key(|(rank, _)| *rank);
    out.into_iter().map(|(_, k)| k).collect()
}

/// One effect in the Add effect menu: its name (a click adds it and answers true) and its pin.
fn effect_row(ui: &mut egui::Ui, kind: &str, favs: &mut Vec<String>, target: &str, actions: &mut Vec<Action>) -> bool {
    let Some(e) = engine::effects::effect(kind) else { return false };
    let mut added = false;
    ui.horizontal(|ui| {
        let pinned = favs.iter().any(|f| f == kind);
        if ui.add(egui::Button::selectable(pinned, RichText::new("pin").small())).on_hover_text(if pinned { "Take it out of Pinned" } else { "Keep it in Pinned, at the top of this menu" }).clicked() {
            if pinned {
                favs.retain(|f| f != kind);
            } else {
                favs.push(kind.to_string());
            }
        }
        let mut b = ui.button(e.label);
        if let Some(h) = crate::help::effect(kind) {
            b = b.on_hover_text(h);
        }
        if b.clicked() {
            actions.push(Action::Run("effect.add".into(), json!({ "target": target, "type": kind })));
            added = true;
        }
    });
    added
}

#[cfg(test)]
mod folder_tests {
    #[test]
    fn a_search_finds_effects_by_name_kind_or_folder() {
        assert!(super::found("").is_empty());
        assert!(super::found("   ").is_empty());
        let all: Vec<&str> = engine::effects::effects().iter().map(|e| e.kind).collect();
        // Every effect is found by its own label and by its kind.
        for e in engine::effects::effects() {
            assert!(super::found(e.label).contains(&e.kind), "{} by label", e.kind);
            assert!(super::found(&e.kind.to_uppercase()).contains(&e.kind), "{} by kind", e.kind);
        }
        // A folder's name finds everything in it; words narrow; nonsense finds nothing.
        let (folder, kinds) = &super::folders()[0];
        let got = super::found(folder);
        assert!(kinds.iter().all(|k| got.contains(k)));
        assert!(super::found(&format!("{folder} zzzz")).is_empty());
        assert!(super::found("zzzz").is_empty());
        // A name that starts with the search comes before one found by its folder.
        assert_eq!(super::found("sol").first(), Some(&"solarize"));
        assert_eq!(super::found("so").first(), Some(&"solarize"));
        assert!(super::found("so").contains(&"pixelsort"));
        assert!(got.iter().all(|k| all.contains(k)));
    }


    #[test]
    fn every_effect_is_in_one_folder() {
        for e in engine::effects::effects() {
            let n = super::FOLDERS.iter().filter(|(_, ks)| ks.contains(&e.kind)).count();
            assert_eq!(n, 1, "{} is in {n} folders", e.kind);
        }
        for (f, ks) in super::FOLDERS {
            for k in *ks {
                assert!(engine::effects::effect(k).is_some(), "{f} names {k}, which isn't an effect");
            }
        }
    }
}

/// One param's edit: the new value, whether it merges with the edits before it (a drag, typing), and whether a drag
/// (or typing) just ended.
struct Edit {
    value: Option<Value>,
    merge: bool,
    ended: bool,
    /// The control, for its right-click menu.
    resp: Option<egui::Response>,
    /// Its Pick button was pressed: take a colour (true) or a point (false) from the monitor.
    pick: Option<bool>,
}

fn edit(value: Option<Value>, merge: bool, ended: bool) -> Edit {
    Edit { value, merge, ended, resp: None, pick: None }
}

impl Edit {
    fn on(mut self, r: egui::Response) -> Edit {
        self.resp = Some(r);
        self
    }
}

/// Start picking from the monitor for a setting set by `name` with `args` (the value goes at `slot`, a JSON pointer
/// into the args). A point sets the param and its "y" partner.
fn start_pick(actions: &mut Vec<Action>, color: bool, label: &str, name: &str, args: &Value, slot: &str) {
    let mut a = args.clone();
    if let Some(v) = a.pointer_mut(slot) {
        *v = Value::Null;
    } else {
        a["value"] = Value::Null;
    }
    let mut sets = vec![a.clone()];
    if !color {
        let mut y = a;
        y["key"] = json!("y");
        sets.push(y);
    }
    actions.push(Action::Pick(Some(crate::monitor::Pick { color, label: label.to_string(), name: name.to_string(), slot: slot.to_string(), sets })));
}

/// One param's control.
fn param_ui(ui: &mut egui::Ui, d: &ParamDef, v: &Value, sources: usize) -> Edit {
    let label = d.label;
    match &d.kind {
        Kind::Number { min, max, step, default, pick } => {
            let old = v.as_f64().unwrap_or(*default);
            let mut x = old;
            let mut picked = false;
            let r = ui
                .horizontal(|ui| {
                    // An anchor (x with its y) can be clicked on the monitor.
                    if *pick == Some("x") && ui.small_button("Pick").on_hover_text("Click the point on the monitor (Esc cancels)").clicked() {
                        picked = true;
                    }
                    ui.add(egui::Slider::new(&mut x, *min..=*max).step_by(*step).text(label).clamping(egui::SliderClamping::Edits))
                })
                .inner;
            let ended = r.drag_stopped() || r.lost_focus();
            // Rounded to the step's decimals (0.7, not 0.7000000000000001), and only what the user did.
            let decimals = (-step.log10().floor()).max(0.0).min(9.0) as i32;
            // Double-click: back to the default (the click that came first moved it; both are one undo step).
            let reset = r.double_clicked();
            let x = if reset { *default } else { (x * 10f64.powi(decimals)).round() / 10f64.powi(decimals) };
            let mut e = edit(((by_user(&r) || reset) && x != old).then(|| engine::params::num_value(x)), true, ended || reset).on(r);
            e.pick = picked.then_some(false);
            e
        }
        Kind::Enum { options, default } => {
            let cur = v.as_str().unwrap_or(default).to_string();
            let mut out = None;
            // The right-click menu (automate, macro, learn) sits on the label: one on the combo itself would share
            // its popup and shut the dropdown.
            let r = ui
                .horizontal(|ui| {
                    egui::ComboBox::from_id_salt(ui.make_persistent_id(label)).selected_text(&cur).show_ui(ui, |ui| {
                        for o in options {
                            if ui.selectable_label(cur == *o, *o).clicked() && cur != *o {
                                out = Some(json!(o));
                            }
                        }
                    });
                    ui.add(egui::Label::new(label).sense(egui::Sense::click())).on_hover_text("Right-click to automate this choice")
                })
                .inner;
            edit(out, false, false).on(r)
        }
        Kind::Bool { default } => {
            let mut b = v.as_bool().unwrap_or(*default);
            let r = ui.checkbox(&mut b, label);
            edit((r.clicked() && r.changed()).then(|| json!(b)), false, false).on(r)
        }
        Kind::Color { default } => {
            let mut text = v.as_str().unwrap_or(default).to_string();
            let mut out = None;
            let mut picked = false;
            ui.horizontal(|ui| {
                if ui.small_button("Pick").on_hover_text("Click a colour on the monitor (Esc cancels)").clicked() {
                    picked = true;
                }
                if let Some(mut rgb) = hex(&text) {
                    if ui.color_edit_button_srgb(&mut rgb).changed() {
                        text = format!("#{:02x}{:02x}{:02x}", rgb[0], rgb[1], rgb[2]);
                        out = Some(json!(text));
                    }
                }
                let r = ui.add(egui::TextEdit::singleline(&mut text).desired_width(90.0));
                if r.changed() {
                    out = Some(json!(text));
                }
                ui.label(label);
            });
            let mut e = edit(out, true, false);
            e.pick = picked.then_some(true);
            e
        }
        Kind::Text { default, suggest: Some("fonts"), .. } => {
            // The installed fonts, as a list (typing a name or a CSS stack still works).
            let mut text = v.as_str().unwrap_or(default).to_string();
            let mut out = None;
            let mut ended = false;
            ui.horizontal(|ui| {
                egui::ComboBox::from_id_salt(("font", d.key)).selected_text(&text).width(150.0).height(320.0).show_ui(ui, |ui| {
                    for f in font_families() {
                        if ui.selectable_label(*f == text, f).clicked() && *f != text {
                            out = Some(json!(f));
                            ended = true;
                        }
                    }
                });
                let r = ui.add(egui::TextEdit::singleline(&mut text).desired_width(90.0)).on_hover_text("A font name, or a CSS list (\"Impact, sans-serif\")");
                if r.changed() {
                    out = Some(json!(text));
                }
                ended |= r.lost_focus();
                ui.label(label);
            });
            edit(out, true, ended)
        }
        Kind::Text { default, multiline, .. } => {
            let mut text = v.as_str().unwrap_or(default).to_string();
            ui.label(label);
            let r = if *multiline { ui.text_edit_multiline(&mut text) } else { ui.text_edit_singleline(&mut text) };
            edit(r.changed().then(|| json!(text)), true, r.lost_focus())
        }
        Kind::Source { default, allow_self } => {
            let old = v.as_f64().unwrap_or(*default) as i64;
            let mut i = old;
            let lo = if *allow_self { -1 } else { 0 };
            // The range takes in the current value, so showing it never changes it.
            let hi = (sources as i64 - 1).max(lo).max(old);
            let r = ui.add(egui::DragValue::new(&mut i).range(lo.min(old)..=hi).custom_formatter(|n, _| if n < 0.0 { "this frame".into() } else { format!("source {}", n as i64 + 1) }));
            ui.label(label);
            edit((by_user(&r) && i != old).then(|| json!(i)), true, r.drag_stopped() || r.lost_focus())
        }
    }
}

/// What a mask setting does (its tooltip).
fn mask_help(key: &str) -> &'static str {
    match key {
        "maskOn" => "Limit this effect to part of the picture: it shows inside the mask, and its input shows outside",
        "maskFrom" => "A shape you place (rectangle, ellipse, a path of points you click on the monitor); the picture itself (its brightness, a colour, what is opaque); what the vision models find in it (a person, face, hair, clothes, objects); or one of the clip's sources as a matte",
        "maskX" | "maskY" => "Where the shape's middle is, across and down the frame (drag it on the monitor)",
        "maskW" | "maskH" => "The shape's size as a share of the frame (a path: 0.5 is as drawn)",
        "maskRot" => "Turn the shape about its middle",
        "maskRound" => "Round the rectangle's corners",
        "maskSmooth" => "Curves through the points instead of straight lines",
        "maskLow" | "maskHigh" => "The range of brightness the effect shows in",
        "maskColor" => "The colour the effect shows in (Pick takes one from the monitor)",
        "maskRange" => "How far from that colour still counts",
        "maskSoft" => "A gradual edge to the range instead of a hard one",
        "maskGrow" => "Push the mask's edge out, or pull it in (authored at 1024 px)",
        "maskFeather" => "Blur the mask's edge (authored at 1024 px)",
        "maskInvert" => "The effect shows outside the mask instead",
        "maskAmount" => "How much of the effect shows inside the mask",
        "maskShow" => "Tint what is outside the mask red, on the monitor only: exports, stills and frozen tracks never show it",
        "maskClass" => "Which things count, by name and separated by commas (person, dog, car…). Empty: everything the detector finds",
        "maskSource" => "Which of this clip's sources is the matte: add a picture, a video or another comp to the clip's sources and pick it here",
        "maskUse" => "Read the matte's brightness (white shows the effect), or what of it is opaque",
        _ => "",
    }
}

/// The effect being masked on the monitor (its id), kept in the UI's memory: the rack sets it, the monitor reads it.
pub fn mask_edit(ctx: &egui::Context) -> Option<String> {
    ctx.data(|d| d.get_temp::<String>(egui::Id::unique("mask-edit"))).filter(|s| !s.is_empty())
}
pub fn set_mask_edit(ctx: &egui::Context, id: Option<&str>) {
    ctx.data_mut(|d| d.insert_temp(egui::Id::unique("mask-edit"), id.unwrap_or("").to_string()));
}

/// An effect's mask: where it applies. Its settings are params of the effect (engine::mask), so they automate,
/// take LFOs and learn MIDI as any other.
fn mask_section(ui: &mut egui::Ui, s: &Snap, fx: &Value, fid: &str, sources: usize, actions: &mut Vec<Action>) {
    let stored: model::Obj = fx["params"].as_object().cloned().unwrap_or_default();
    // (The Mask effect's is on unless switched off.)
    let p = engine::mask::settings(fx["type"].as_str().unwrap_or(""), &stored);
    let on = p.bool("maskOn");
    let id = ui.make_persistent_id(("mask", fid));
    egui::CollapsingHeader::new(RichText::new("Mask").color(if on { T.accent } else { T.dim })).id_salt(id).default_open(on).show(ui, |ui| {
        for d in engine::mask::schema() {
            if !engine::mask::visible(d.key, &p) {
                continue;
            }
            let e = param_ui(ui, d, p.0.get(d.key).unwrap_or(&Value::Null), sources);
            if let Some(r) = &e.resp {
                r.clone().on_hover_text(mask_help(d.key));
            }
            let target = json!({ "effect": fid, "param": d.key });
            let lfo = fx["anim"].get(d.key).filter(|l| l.is_object());
            mod_badge(ui, s, &target, lfo.is_some());
            let can = d.animatable && !matches!(d.key, "maskOn" | "maskShow") && matches!(d.kind, Kind::Number { .. } | Kind::Enum { .. } | Kind::Bool { .. });
            if let Some(r) = &e.resp {
                automate_menu(r, s, target.clone(), can.then_some(lfo.is_some()), actions);
            }
            // Switching a mask on starts placing it on the monitor.
            if d.key == "maskOn" && e.value == Some(json!(true)) {
                set_mask_edit(ui.ctx(), Some(fid));
            }
            push(actions, e, "param.set", json!({ "effect": fid, "key": d.key }), format!("param:{fid}:{}", d.key));
            if let Some(l) = lfo {
                lfo_panel(ui, &target, l, actions);
            }
        }
        let from = p.str("maskFrom");
        if on && engine::mask::SHAPES.contains(&from) {
            ui.horizontal(|ui| {
                let editing = mask_edit(ui.ctx()).as_deref() == Some(fid);
                if ui.selectable_label(editing, "Place on monitor").on_hover_text("Handles for this mask over the monitor: drag to move it, its corners to size it, the top handle to turn it. A path: click to add points, drag them, right-click one to remove it").clicked() {
                    set_mask_edit(ui.ctx(), (!editing).then_some(fid));
                }
                if from == "path" {
                    let n = engine::mask::points(fx["params"].get("maskPath")).len();
                    ui.label(RichText::new(format!("{n} point{}", if n == 1 { "" } else { "s" })).small().color(T.dim));
                    if ui.add_enabled(n > 0, egui::Button::new("Clear").small()).on_hover_text("Remove every point of the path").clicked() {
                        actions.push(Action::Run("param.set".into(), json!({ "effect": fid, "key": "maskPath", "value": [] })));
                    }
                }
            });
            // Each point of the path is a setting of its own: right-click one to automate it or give it an LFO.
            let pts = engine::mask::points(fx["params"].get("maskPath"));
            if from == "path" && !pts.is_empty() {
                let moved = (0..pts.len()).any(|i| ["x", "y"].iter().any(|a| fx["anim"].get(format!("maskPath.{i}.{a}")).is_some_and(Value::is_object)));
                egui::CollapsingHeader::new(RichText::new("Points").small()).id_salt(("mask-points", fid)).default_open(moved).show(ui, |ui| {
                    for (i, pt) in pts.iter().enumerate() {
                        for (axis, v) in [("x", pt.0), ("y", pt.1)] {
                            let key = format!("maskPath.{i}.{axis}");
                            let Some(d) = engine::mask::param_def(&key) else { continue };
                            let e = param_ui(ui, &d, &json!(v), sources);
                            let target = json!({ "effect": fid, "param": key });
                            let lfo = fx["anim"].get(&key).filter(|l| l.is_object());
                            mod_badge(ui, s, &target, lfo.is_some());
                            if let Some(r) = &e.resp {
                                r.clone().on_hover_text("Where this point is, across or down the frame (0 to 1). Right-click to automate it or give it an LFO");
                                automate_menu(r, s, target.clone(), Some(lfo.is_some()), actions);
                            }
                            push(actions, e, "param.set", json!({ "effect": fid, "key": key }), format!("param:{fid}:{key}"));
                            if let Some(l) = lfo {
                                lfo_panel(ui, &target, l, actions);
                            }
                        }
                    }
                });
            }
        }
    });
}

/// The installed font families, read once.
fn font_families() -> &'static [String] {
    static F: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
    F.get_or_init(engine::fonts::families)
}

/// A badge beside a moved setting (the Electron rack's ◆ / ◉): "lane 62%" (the curve's value at the playhead), or
/// "LFO", or "macro" / "MIDI" for mappings.
fn mod_badge(ui: &mut egui::Ui, s: &Snap, target: &Value, lfo: bool) {
    let mut parts: Vec<String> = vec![];
    for lane in s.comp["automation"].as_array().into_iter().flatten() {
        for k in lane["clips"].as_array().into_iter().flatten().filter(|k| same_target(&k["target"], target)) {
            let (a, b) = (k["start"].as_f64().unwrap_or(0.0), k["start"].as_f64().unwrap_or(0.0) + k["length"].as_f64().unwrap_or(0.0));
            let live = (s.frame >= a && s.frame < b).then(|| crate::timeline::curve(s, k)).flatten().map(|(pts, len, _)| commands::pattern_value(&pts, crate::timeline::pattern_x(k, len, s.frame)));
            parts.push(match (k["kind"].as_str(), live) {
                (Some("audio"), _) => "audio".into(),
                (_, Some(v)) => format!("lane {:.0}%", v * 100.0),
                _ => "lane".into(),
            });
        }
    }
    if lfo {
        parts.push("LFO".into());
    }
    if macro_of(s, target).is_some() {
        parts.push("macro".into());
    }
    if s.project["controls"].as_array().into_iter().flatten().any(|c| same_target(&c["target"], target)) {
        parts.push("MIDI/OSC".into());
    }
    if !parts.is_empty() {
        ui.label(RichText::new(format!("   moved by: {}", parts.join(", "))).small().color(T.accent)).on_hover_text("What moves this setting while it plays; the slider is its value where nothing does");
    }
}

/// A setting's one-line help (help.ts) as its tooltip.
fn help_tip(e: &Edit, kind: &str, key: &str) {
    if let (Some(r), Some(h)) = (&e.resp, crate::help::param(kind, key)) {
        r.clone().on_hover_text(h);
    }
}

/// A generator's settings (solid, gradient, text), edited in place: every clip using it follows.
fn generator_settings(ui: &mut egui::Ui, s: &Snap, m: &Value, actions: &mut Vec<Action>) {
    let mid = m["id"].as_str().unwrap_or("").to_string();
    let Some(def) = engine::generators::generator(m["generator"]["type"].as_str().unwrap_or("")) else { return };
    ui.label(RichText::new(format!("{} · {}×{}", def.label, m["width"], m["height"])).small().color(T.dim));
    let params = &m["generator"]["params"];
    let resolved = crate::visible::with_defaults(&def.params, params);
    for d in def.params.iter() {
        if !crate::visible::visible(m["generator"]["type"].as_str().unwrap_or(""), d.key, &resolved) {
            continue;
        }
        let e = param_ui(ui, d, &params[d.key], 0);
        let lfo = m["generator"]["anim"].get(d.key).filter(|l| l.is_object());
        if let Some(r) = &e.resp {
            automate_menu(r, s, json!({ "media": mid, "param": d.key }), d.animatable.then_some(lfo.is_some()), actions);
        }
        if let Some(color) = e.pick {
            start_pick(actions, color, d.label, "media.set", &json!({ "media": mid, "generator": { "params": { d.key: null } } }), &format!("/generator/params/{}", d.key));
        }
        if let Some(v) = e.value {
            let args = json!({ "media": mid, "generator": { "params": { d.key: v } } });
            actions.push(if e.merge { Action::Merged("media.set".into(), args, format!("gen:{mid}:{}", d.key)) } else { Action::Run("media.set".into(), args) });
        }
        if e.ended {
            actions.push(Action::EndMerge);
        }
        if let Some(l) = lfo {
            lfo_panel(ui, &json!({ "media": mid, "param": d.key }), l, actions);
        }
        // A colour's red, green and blue (0–255): each a slider that edits the colour, and that right-click
        // automates (a curve, the music, an LFO, a macro) on its own.
        if matches!(d.kind, engine::params::Kind::Color { .. }) {
            let kind = m["generator"]["type"].as_str().unwrap_or("");
            let hex = resolved.get(d.key).and_then(Value::as_str).unwrap_or("#000000").to_string();
            for (c, _, i) in engine::generators::CHANNELS {
                let key = format!("{}.{c}", d.key);
                let Some(cd) = engine::generators::param_def(kind, &key) else { continue };
                let e = param_ui(ui, &cd, &json!(engine::generators::hex_channel(&hex, i)), 0);
                let lfo = m["generator"]["anim"].get(&key).filter(|l| l.is_object());
                if let Some(r) = &e.resp {
                    automate_menu(r, s, json!({ "media": mid, "param": key }), Some(lfo.is_some()), actions);
                }
                if let Some(v) = e.value {
                    let mut p = resolved.as_object().cloned().unwrap_or_default();
                    engine::generators::set_param(&mut p, &key, v);
                    let args = json!({ "media": mid, "generator": { "params": { d.key: p.get(d.key).cloned().unwrap_or(Value::Null) } } });
                    actions.push(if e.merge { Action::Merged("media.set".into(), args, format!("gen:{mid}:{key}")) } else { Action::Run("media.set".into(), args) });
                }
                if e.ended {
                    actions.push(Action::EndMerge);
                }
                if let Some(l) = lfo {
                    lfo_panel(ui, &json!({ "media": mid, "param": key }), l, actions);
                }
            }
        }
    }
}

/// Queue an edit: `args` plus the value, merged (a drag) or as one step.
fn push(actions: &mut Vec<Action>, e: Edit, name: &str, mut args: Value, key: String) {
    if let Some(color) = e.pick {
        let label = args["key"].as_str().unwrap_or("").to_string();
        start_pick(actions, color, &label, name, &args, "/value");
    }
    if let Some(v) = e.value {
        args["value"] = v;
        actions.push(if e.merge { Action::Merged(name.into(), args, key) } else { Action::Run(name.into(), args) });
    }
    if e.ended {
        actions.push(Action::EndMerge);
    }
}

/// A human name for what an automation clip drives, e.g. "RGB split > Red X" or "Track 2 > opacity".
/// Every routing in the comp (the Electron mod list): (what kind, the setting it moves, by what, a clip to select).
fn modulations(s: &Snap) -> Vec<(&'static str, String, String, Option<String>)> {
    let mut out = vec![];
    for lane in s.comp["automation"].as_array().into_iter().flatten() {
        for k in lane["clips"].as_array().into_iter().flatten() {
            let by = if k["kind"] == "audio" { format!("{} (audio)", lane["name"].as_str().unwrap_or("lane")) } else { format!("{} (curve)", lane["name"].as_str().unwrap_or("lane")) };
            out.push(("lane", target_label(s, &k["target"]), by, k["id"].as_str().map(str::to_string)));
        }
    }
    for t in s.comp["tracks"].as_array().into_iter().flatten() {
        for k in t["clips"].as_array().into_iter().flatten() {
            let kid = k["id"].as_str().map(str::to_string);
            for (p, l) in k["baseAnim"].as_object().into_iter().flatten().filter(|(_, l)| l.is_object()) {
                out.push(("LFO", target_label(s, &json!({ "base": k["id"], "param": p })), format!("{} wave", l["shape"].as_str().unwrap_or("sine")), kid.clone()));
            }
            for fx in commands::doc::clip_chains(k).into_iter().flatten() {
                for (p, l) in fx["anim"].as_object().into_iter().flatten().filter(|(_, l)| l.is_object()) {
                    out.push(("LFO", target_label(s, &json!({ "effect": fx["id"], "param": p })), format!("{} wave", l["shape"].as_str().unwrap_or("sine")), kid.clone()));
                }
            }
        }
    }
    for m in s.comp["macros"].as_array().into_iter().flatten() {
        for map in m["maps"].as_array().into_iter().flatten() {
            out.push(("macro", target_label(s, &map["target"]), m["name"].as_str().unwrap_or("macro").to_string(), None));
        }
    }
    for c in s.project["controls"].as_array().into_iter().flatten() {
        let src = &c["source"];
        let by = if let Some(a) = src["address"].as_str() { format!("OSC {a}") } else { format!("MIDI {} {} (channel {})", if src["kind"] == "note" { "note" } else { "CC" }, src["number"], src["channel"]) };
        out.push(("control", target_label(s, &c["target"]), by, None));
    }
    out
}

pub fn target_label(s: &Snap, t: &Value) -> String {
    let comp = &s.comp;
    let find = |key: &str, id: &Value| comp[key].as_array().and_then(|a| a.iter().find(|x| x["id"] == *id)).and_then(|x| x["name"].as_str()).map(str::to_string);
    let param = t["param"].as_str().unwrap_or("");
    if t.get("macro").is_some() {
        return format!("Macro > {}", find("macros", &t["macro"]).unwrap_or("missing macro".into()));
    }
    if let Some(k) = t["look"].as_str() {
        return format!("Look > {}", modulate::look::KNOBS.iter().find(|x| x.key == k).map_or(k, |x| x.label));
    }
    if t.get("track").is_some() {
        let name = find("tracks", &t["track"]).unwrap_or("missing track".into());
        return if t["prop"] == "send" { format!("{name} > send to {}", find("tracks", &t["to"]).unwrap_or("a missing return".into())) } else { format!("{name} > opacity") };
    }
    if t.get("base").is_some() {
        let l = engine::basemix::base_params().iter().find(|d| d.key == param).map_or(param, |d| d.label);
        return format!("Base mix > {l}");
    }
    if let Some(m) = t.get("media").and_then(|m| s.media(m.as_str().unwrap_or(""))) {
        // A motion comp's property: its layer and name.
        #[cfg(feature = "motion")]
        if m["origin"] == "motion"
            && let Some((label, ..)) = motion::project_of(&m["motion"]).ok().and_then(|p| motion::edit::target_info(&p, param, 0.0))
        {
            return format!("{} > {label}", m["name"].as_str().unwrap_or("Motion"));
        }
        let l = m["generator"]["type"].as_str().and_then(|k| engine::generators::param_def(k, param)).map_or(param, |d| d.label);
        return format!("{} > {l}", m["name"].as_str().unwrap_or("generator"));
    }
    let fx = commands::doc::comp_effects(comp).into_iter().find(|f| f["id"] == t["effect"]);
    match fx.and_then(|f| engine::effects::effect(f["type"].as_str().unwrap_or(""))) {
        Some(d) => format!("{} > {}", d.label, d.params.iter().find(|p| p.key == param).map_or(param, |p| p.label)),
        None => format!("missing effect > {param}"),
    }
}

/// Automation clips in the comp driving `t`.
fn clips_for(s: &Snap, t: &Value) -> Vec<String> {
    s.comp["automation"].as_array().into_iter().flatten().flat_map(|tr| tr["clips"].as_array().into_iter().flatten()).filter(|k| same_target(&k["target"], t)).filter_map(|k| k["id"].as_str().map(str::to_string)).collect()
}

/// Same target (key order and all, as the command layer compares them).
pub fn same_target(a: &Value, b: &Value) -> bool {
    serde_json::to_string(a).ok() == serde_json::to_string(b).ok()
}

/// The macro a setting is mapped to.
pub fn macro_of<'a>(s: &'a Snap, t: &Value) -> Option<&'a Value> {
    s.comp["macros"].as_array()?.iter().find(|m| m["maps"].as_array().is_some_and(|ms| ms.iter().any(|x| same_target(&x["target"], t))))
}

/// A setting's right-click menu: automate it with a curve or from audio, map it to a macro, or find its automation.
/// The right-click menu of a setting: macros, LFO (`animated`: whether it has one; None where it can't), curve and
/// audio automation, MIDI / OSC learn.
pub fn automate_menu(r: &egui::Response, s: &Snap, target: Value, animated: Option<bool>, actions: &mut Vec<Action>) {
    r.context_menu(|ui| {
        if target.get("macro").is_none() {
            let macros = s.comp["macros"].as_array().cloned().unwrap_or_default();
            if let Some(m) = macro_of(s, &target) {
                if ui.button(format!("Unmap from macro \"{}\"", m["name"].as_str().unwrap_or(""))).on_hover_text("Take this setting off its macro (it stays where the macro left it)").clicked() {
                    actions.push(Action::Run("macro.unmap".into(), json!({ "macro": m["id"], "target": target })));
                    ui.close();
                }
            } else {
                for m in &macros {
                    if ui.button(format!("Map to macro \"{}\"", m["name"].as_str().unwrap_or(""))).on_hover_text("Turn this setting with the macro over its whole range; edit the range under Macros").clicked() {
                        actions.push(Action::Run("macro.map".into(), json!({ "macro": m["id"], "target": target })));
                        ui.close();
                    }
                }
                if macros.len() < commands::MAX_MACROS && ui.button("Map to a new macro").on_hover_text("A new macro (on the Comp tab, under Macros), with this setting mapped over its whole range").clicked() {
                    actions.push(Action::MapNewMacro(target.clone()));
                    ui.close();
                }
            }
            ui.separator();
        }
        if let (Some(args), Some(on)) = (lfo_args(&target), animated) {
            if !on && ui.button("Animate with an LFO").on_hover_text("Sweep this setting over time: a shape, synced to the tempo, the clip or seconds").clicked() {
                let mut a = args.clone();
                a["lfo"] = json!({});
                actions.push(Action::Run("param.animate".into(), a));
                ui.close();
            }
            if on && ui.button("Remove the LFO").on_hover_text("The setting goes back to its slider value").clicked() {
                let mut a = args.clone();
                a["lfo"] = Value::Null;
                actions.push(Action::Run("param.animate".into(), a));
                ui.close();
            }
        }
        if ui.button("Automate with a curve").on_hover_text("A curve automation clip for this setting, over its clip (or the whole comp)").clicked() {
            actions.push(Action::Automate(target.clone(), "curve".into()));
            ui.close();
        }
        if ui.button("Learn MIDI / OSC").on_hover_text("Map a MIDI knob, key or OSC message to this setting: choose this, then move the knob").clicked() {
            actions.push(Action::Learn(Some(target.clone())));
            ui.close();
        }
        if ui.button("Automate from audio").on_hover_text("An automation clip that follows an audio track: level, onsets or a frequency band").clicked() {
            actions.push(Action::Automate(target.clone(), "audio".into()));
            ui.close();
        }
        let existing = clips_for(s, &target);
        if let Some(first) = existing.first() {
            if ui.button(format!("Select its automation ({})", existing.len())).clicked() {
                actions.push(Action::Select(Some(first.clone())));
                ui.close();
            }
        }
    });
}

/// The param.animate arguments (without `lfo`) for a setting that can carry an LFO: an effect param or a clip's
/// base-mix param.
fn lfo_args(target: &Value) -> Option<Value> {
    if let Some(e) = target.get("effect") {
        Some(json!({ "effect": e, "param": target["param"] }))
    } else if let Some(m) = target.get("media") {
        Some(json!({ "media": m, "param": target["param"] }))
    } else {
        target.get("base").map(|b| json!({ "clip": b, "param": target["param"] }))
    }
}

const LFO_SHAPES: [&str; 8] = ["sine", "triangle", "saw", "ramp down", "square", "step", "noise", "random"];
const LFO_RATES: [f64; 9] = [0.125, 0.25, 0.5, 1.0, 2.0, 3.0, 4.0, 8.0, 16.0];
/// Tempo sync as in music software: a note division (1/4 is one beat) or bars, stored as a rate per beat or bar.
const LFO_DIVISIONS: [(&str, &str, f64); 9] = [
    ("1/32", "beat", 8.0),
    ("1/16", "beat", 4.0),
    ("1/8", "beat", 2.0),
    ("1/4", "beat", 1.0),
    ("1/2", "beat", 0.5),
    ("1 bar", "bar", 1.0),
    ("2 bars", "bar", 0.5),
    ("4 bars", "bar", 0.25),
    ("8 bars", "bar", 0.125),
];

fn rate_label(r: f64) -> String {
    if r < 1.0 { format!("1/{}", (1.0 / r).round()) } else { format!("{r}") }
}

/// A setting's LFO animator (the Electron app's LfoPanel): shape, sync (tempo divisions, per clip, per second),
/// rate, the sweep's min and max, phase, chance (stepped shapes) and the window in the clip it runs over.
fn lfo_panel(ui: &mut egui::Ui, args: &Value, lfo: &Value, actions: &mut Vec<Action>) {
    let key = format!("lfo:{}:{}:", args["effect"].as_str().or(args["clip"].as_str()).unwrap_or(""), args["param"].as_str().unwrap_or(""));
    let set = |actions: &mut Vec<Action>, o: Value| {
        let mut a = args.clone();
        a["lfo"] = o;
        actions.push(Action::Run("param.animate".into(), a));
    };
    let shape = lfo["shape"].as_str().unwrap_or("sine").to_string();
    let sync = lfo["sync"].as_str().unwrap_or("clip").to_string();
    let rate = lfo["rate"].as_f64().unwrap_or(1.0);
    let tempo = sync == "beat" || sync == "bar";
    egui::Frame::new().inner_margin(egui::Margin { left: 14, right: 0, top: 2, bottom: 4 }).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(RichText::new("LFO").small().color(T.accent));
            egui::ComboBox::from_id_salt((&key, "shape")).selected_text(&shape).width(64.0).show_ui(ui, |ui| {
                for sh in LFO_SHAPES {
                    if ui.selectable_label(sh == shape, sh).clicked() && sh != shape {
                        set(actions, json!({ "shape": sh }));
                    }
                }
            })
            .response
            .on_hover_text("Shape: how the value moves. Step holds a random value per cycle, noise drifts smoothly, random jumps every frame");
            let sync_name = if tempo { "tempo" } else if sync == "second" { "per second" } else { "per clip" };
            egui::ComboBox::from_id_salt((&key, "sync")).selected_text(sync_name).width(64.0).show_ui(ui, |ui| {
                for (name, v, tip) in [("tempo", "beat", "Synced to the comp tempo: one cycle per note division or per bars (1/4 is one beat)"), ("per clip", "clip", "Cycles per clip: the motion loops cleanly over the clip"), ("per second", "second", "Cycles per second")] {
                    if ui.selectable_label(name == sync_name, name).on_hover_text(tip).clicked() && name != sync_name {
                        set(actions, json!({ "sync": v, "rate": 1 }));
                    }
                }
            });
            if tempo {
                let div = LFO_DIVISIONS.iter().find(|(_, s, r)| *s == sync && (r - rate).abs() < 1e-9).map_or_else(|| format!("{}× per {sync}", rate_label(rate)), |d| d.0.to_string());
                egui::ComboBox::from_id_salt((&key, "div")).selected_text(div).width(52.0).show_ui(ui, |ui| {
                    for (label, s, r) in LFO_DIVISIONS {
                        if ui.selectable_label(s == sync && (r - rate).abs() < 1e-9, label).clicked() {
                            set(actions, json!({ "sync": s, "rate": r }));
                        }
                    }
                })
                .response
                .on_hover_text("Cycle length: a note division (1/4 is one beat) or bars");
            } else {
                let unit = if sync == "second" { " Hz" } else { "×" };
                egui::ComboBox::from_id_salt((&key, "rate")).selected_text(format!("{}{unit}", rate_label(rate))).width(52.0).show_ui(ui, |ui| {
                    for r in LFO_RATES {
                        if ui.selectable_label((r - rate).abs() < 1e-9, format!("{}{unit}", rate_label(r))).clicked() {
                            set(actions, json!({ "rate": r }));
                        }
                    }
                })
                .response
                .on_hover_text(if sync == "second" { "Cycles per second" } else { "Cycles over the clip" });
            }
            if ui.small_button("x").on_hover_text("Remove the animator: the setting goes back to its slider value").clicked() {
                set(actions, Value::Null);
            }
        });
        let stepped = shape == "step" || shape == "random";
        for (k, label, tip, default) in [
            ("min", "min", "The bottom of the sweep, as a share of the setting's range", 0.0),
            ("max", "max", "The top of the sweep (below min runs it upside down)", 1.0),
            ("phase", "phase", "Where in the cycle it starts", 0.0),
            ("chance", "chance", "How likely the value changes at each step", 1.0),
            ("from", "from", "Where in the clip the animator starts (before that the slider applies)", 0.0),
            ("to", "to", "Where in the clip the animator stops", 1.0),
        ] {
            if k == "chance" && !stepped {
                continue;
            }
            let mut v = lfo[k].as_f64().unwrap_or(default);
            let r = ui.add(egui::Slider::new(&mut v, 0.0..=1.0).step_by(0.01).text(label)).on_hover_text(tip);
            let mut a = args.clone();
            a["lfo"] = json!({ k: v });
            merged(actions, &r, r.changed(), "param.animate", a, format!("{key}{k}"));
        }
    });
}

/// Preset cycle lengths as in music software: note divisions (1/4 is one beat), bars, or the whole clip.
fn cycles(per_bar: f64) -> Vec<(&'static str, Option<f64>)> {
    vec![
        ("1/16", Some(0.25)),
        ("1/8", Some(0.5)),
        ("1/4", Some(1.0)),
        ("1/2", Some(2.0)),
        ("1 bar", Some(per_bar)),
        ("2 bars", Some(2.0 * per_bar)),
        ("4 bars", Some(4.0 * per_bar)),
        ("8 bars", Some(8.0 * per_bar)),
        ("whole clip", None),
    ]
}

/// A seed for "New": 0–999998, as the Electron app's randomSeed.
pub fn random_seed() -> i64 {
    let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64);
    let mut x = n ^ 0x9e3779b97f4a7c15;
    x ^= x >> 33;
    x = x.wrapping_mul(0xff51afd7ed558ccd);
    x ^= x >> 33;
    (x % 999_999) as i64
}

/// How often an effect's randomness changes (its seed mode).
const SEED_MODES: [(&str, &str); 7] = [
    ("fixed", "same every frame"),
    ("everyFrame", "new every frame"),
    ("everyN", "new every N frames"),
    ("everyBeat", "new every beat"),
    ("everyBar", "new every bar"),
    ("onset", "new on each onset"),
    ("everyLoop", "new each loop of the source"),
];

fn seed_mode(ui: &mut egui::Ui, fx: &Value, fid: &str, actions: &mut Vec<Action>) {
    let mode = fx["seedMode"]["kind"].as_str().unwrap_or("fixed").to_string();
    ui.horizontal(|ui| {
        ui.label("Look");
        let label = SEED_MODES.iter().find(|(k, _)| *k == mode).map_or(mode.as_str(), |(_, l)| l);
        egui::ComboBox::from_id_salt(("seedmode", fid)).selected_text(label).show_ui(ui, |ui| {
            for (k, l) in SEED_MODES {
                if ui.selectable_label(mode == k, l).clicked() && mode != k {
                    let m = if k == "everyN" { json!({ "kind": k, "n": 4 }) } else { json!({ "kind": k }) };
                    actions.push(Action::Run("effect.set".into(), json!({ "effect": fid, "seedMode": m })));
                }
            }
        });
        if mode == "everyN" {
            let old = fx["seedMode"]["n"].as_i64().unwrap_or(4);
            let mut n = old;
            let r = ui.add(egui::DragValue::new(&mut n).range(1..=600).suffix(" frames"));
            if by_user(&r) && n != old {
                actions.push(Action::Merged("effect.set".into(), json!({ "effect": fid, "seedMode": { "kind": "everyN", "n": n } }), format!("seedn:{fid}")));
            }
            if r.drag_stopped() || r.lost_focus() {
                actions.push(Action::EndMerge);
            }
        }
    });
}

/// A change the user made (dragging, typing, clicking), not one the widget made showing a value.
pub fn by_user(r: &egui::Response) -> bool {
    r.changed() && (r.dragged() || r.drag_stopped() || r.has_focus() || r.lost_focus() || r.clicked())
}

/// A slider's change as one undo step for the whole drag.
fn merged(actions: &mut Vec<Action>, r: &egui::Response, changed: bool, name: &str, args: Value, key: String) {
    // Only what the user did: a slider re-snapping a value set elsewhere (a drag on the timeline, an undo) to its
    // step also reports a change, which would cut the other edit's undo step.
    if changed && by_user(r) {
        actions.push(Action::Merged(name.into(), args, key));
    }
    if r.drag_stopped() || r.lost_focus() {
        actions.push(Action::EndMerge);
    }
}

/// Speed (a log slider, ¼× to 16×, double-click: 1×), reverse and, for picture clips, what plays past the source's
/// end: the Electron app's Time panel and the audio clip's speed and direction.
fn time_controls(ui: &mut egui::Ui, clip: &Value, kid: &str, cmd: &str, picture: bool, actions: &mut Vec<Action>) {
    let speed = clip["speed"].as_f64().unwrap_or(1.0).max(0.05);
    let mut l = speed.log2();
    let tip = if picture {
        "Playback speed of the sources: below 1 slows (frames repeat, no blending), above 1 skips; the clip's length stays, unless faster would run it past the end of its sources: then it is cut back to them. Linked sound follows, tape-style. Double-click: 1×"
    } else {
        "Playback speed, tape-style: the pitch drops as it slows and rises as it speeds up. A linked picture clip follows. Double-click: 1×"
    };
    let r = ui.add(egui::Slider::new(&mut l, -2.0..=4.0).step_by(0.05).show_value(false).text(format!("Speed {speed:.2}×"))).on_hover_text(tip);
    let v = ((2f64.powf(l)) * 100.0).round() / 100.0;
    merged(actions, &r, r.changed() && v != speed, cmd, json!({ "clip": kid, "speed": v }), format!("speed:{kid}"));
    if r.double_clicked() {
        actions.push(Action::Run(cmd.into(), json!({ "clip": kid, "speed": 1.0 })));
    }
    let mut rev = clip["reverse"] == true;
    if ui.checkbox(&mut rev, "Reverse").on_hover_text(if picture { "Play the sources backwards" } else { "Play the sound backwards (a linked picture clip follows)" }).changed() {
        actions.push(Action::Run(cmd.into(), json!({ "clip": kid, "reverse": rev })));
    }
    if picture {
        let end = clip["end"].as_str().unwrap_or("hold").to_string();
        let names = [("hold", "hold the last frame"), ("loop", "loop"), ("ping-pong", "ping-pong")];
        let shown = names.iter().find(|(k, _)| *k == end).map_or("hold the last frame", |x| x.1);
        ui.horizontal(|ui| {
            ui.label("At the end");
            egui::ComboBox::from_id_salt(("end", kid)).selected_text(shown).show_ui(ui, |ui| {
                for (k, n) in names {
                    if ui.selectable_label(k == end, n).clicked() && k != end {
                        actions.push(Action::Run(cmd.into(), json!({ "clip": kid, "end": k })));
                    }
                }
            })
            .response
            .on_hover_text("Past the end of a video or comp source: hold its last frame, start over, or turn around");
        });
    }
}

fn hex(s: &str) -> Option<[u8; 3]> {
    let h = s.strip_prefix('#')?;
    if h.len() != 6 {
        return None;
    }
    let p = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).ok();
    Some([p(0)?, p(2)?, p(4)?])
}

fn source_name(s: &Snap, src: &Value) -> String {
    if src.get("below") == Some(&json!(true)) {
        return "Tracks below".into();
    }
    if let Some(m) = src.get("media").and_then(Value::as_str) {
        return s.media(m).and_then(|m| m["name"].as_str()).unwrap_or(m).to_string();
    }
    if let Some(c) = src.get("comp").and_then(Value::as_str) {
        let name = s.project["comps"].as_array().and_then(|cs| cs.iter().find(|x| x["id"] == c)).and_then(|x| x["name"].as_str()).unwrap_or(c);
        return format!("Comp: {name}");
    }
    "?".into()
}

impl View {
    /// Whether the rack shows the comp (its tab, or nothing selected).
    pub fn on_comp(&self, s: &Snap) -> bool {
        self.comp_tab || (s.selected_clip().is_none() && s.selected_auto().is_none() && !s.track_selected())
    }

    /// Show the Comp tab (its macros, triggers and final chain).
    pub fn show_comp(&mut self) {
        self.comp_tab = true;
    }

    pub fn show(&mut self, ui: &mut egui::Ui, s: &Snap, actions: &mut Vec<Action>) {
        // A new selection brings its tab forward; the Comp tab stays reachable while something is selected.
        if s.selected != self.seen {
            self.seen = s.selected.clone();
            if s.selected.is_some() {
                self.comp_tab = false;
            }
        }
        let (clip, auto, audio) = (s.selected_clip(), s.selected_auto(), s.selected_audio());
        let track = s.track_selected().then(|| s.selected_track()).flatten();
        let has_sel = clip.is_some() || auto.is_some() || track.is_some() || audio.is_some();
        ui.horizontal(|ui| {
            let label = if auto.is_some() { "Automation" } else if track.is_some() { "Track" } else if audio.is_some() { "Audio" } else { "Clip" };
            if ui.add_enabled(has_sel, egui::Button::selectable(has_sel && !self.comp_tab, label)).on_hover_text("The selected clip's sources, base mix and effects").clicked() {
                self.comp_tab = false;
            }
            if ui.selectable_label(!has_sel || self.comp_tab, "Comp").on_hover_text("The comp's settings, macros, triggers and final chain").clicked() {
                self.comp_tab = true;
            }
        });
        ui.separator();
        egui::ScrollArea::vertical().id_salt("rack").auto_shrink([false, false]).show(ui, |ui| match (clip, auto) {
            _ if self.comp_tab => self.comp(ui, s, actions),
            (Some((_, clip)), _) => self.clip(ui, s, clip, actions),
            (None, Some(auto)) => self.auto(ui, s, auto, actions),
            _ if track.is_some() => self.track(ui, s, track.unwrap(), actions),
            _ if audio.is_some() => {
                let (t, k) = audio.unwrap();
                self.audio_clip(ui, s, k, t, actions)
            }
            _ => self.comp(ui, s, actions),
        });
    }

    /// The selected automation clip: a curve's presets, loop and copies, or an audio follower's settings.
    fn auto(&mut self, ui: &mut egui::Ui, s: &Snap, clip: &Value, actions: &mut Vec<Action>) {
        let kid = clip["id"].as_str().unwrap_or("").to_string();
        let curve = clip["kind"] == "curve";
        ui.horizontal(|ui| {
            theme::heading(ui, if curve { "Curve automation" } else { "Audio automation" });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.small_button("x").on_hover_text("Deselect (Esc)").clicked() {
                    actions.push(Action::Select(None));
                }
            });
        });
        ui.label(format!("> {}", target_label(s, &clip["target"])));
        ui.label(RichText::new(format!("frames {}–{}", clip["start"], clip["start"].as_f64().unwrap_or(0.0) + clip["length"].as_f64().unwrap_or(0.0))).small().color(T.dim));
        ui.separator();
        if curve {
            ui.label(RichText::new("Edit the curve on its lane: click to add a point, drag points, right-click or double-click to delete one. Drag the clip by its top strip.").small().color(T.dim));
            let per_bar = s.project["tempo"]["beatsPerBar"].as_f64().unwrap_or(4.0);
            ui.horizontal(|ui| {
                egui::ComboBox::from_id_salt("preset").selected_text(&self.preset).show_ui(ui, |ui| {
                    for p in commands::PRESETS {
                        ui.selectable_value(&mut self.preset, p.to_string(), p);
                    }
                });
                let cyc = cycles(per_bar);
                let label = cyc.iter().find(|(_, b)| *b == self.cycle).map_or("whole clip", |(l, _)| l);
                egui::ComboBox::from_id_salt("cycle").selected_text(label).show_ui(ui, |ui| {
                    for (l, b) in cyc {
                        ui.selectable_value(&mut self.cycle, b, l);
                    }
                });
                if self.preset == "random steps" {
                    ui.add(egui::DragValue::new(&mut self.steps).range(1..=64).suffix(" steps"));
                }
                if ui.button("Apply").on_hover_text("Fill the curve with this shape, one cycle repeating across the clip").clicked() {
                    let mut args = json!({ "clip": kid, "preset": self.preset, "steps": self.steps });
                    if let Some(b) = self.cycle {
                        args["beats"] = json!(b);
                    }
                    actions.push(Action::Run("auto.preset".into(), args));
                }
            });
            ui.horizontal(|ui| {
                let mut looped = clip["loop"] == true;
                if ui.checkbox(&mut looped, "Loop").on_hover_text("Repeat the curve across the clip").clicked() {
                    actions.push(Action::Run("auto.setClip".into(), json!({ "clip": kid, "loop": looped })));
                }
                let linked = clip["pattern"].as_str().map_or(0, |p| commands::pattern_uses(&s.project, p));
                if linked > 1 && ui.button(format!("Make unique (linked x{linked})")).clicked() {
                    actions.push(Action::Run("auto.makeUnique".into(), json!({ "clip": kid })));
                }
            });
            ui.horizontal(|ui| {
                if ui.button("Linked copy").on_hover_text("A copy after this one that shares the curve").clicked() {
                    actions.push(Action::Run("auto.duplicateClip".into(), json!({ "clip": kid })));
                }
                if ui.button("Copy").on_hover_text("An independent copy after this one").clicked() {
                    actions.push(Action::Run("auto.duplicateClip".into(), json!({ "clip": kid, "linked": false })));
                }
            });
        } else {
            let a = &clip["audio"];
            let set = |audio: Value| json!({ "clip": kid, "audio": audio });
            egui::Grid::new("follower").num_columns(2).show(ui, |ui| {
                ui.label("Follow");
                let cur = a["track"].as_str().unwrap_or("").to_string();
                let tracks = s.comp["audio"].as_array().cloned().unwrap_or_default();
                let name = tracks.iter().find(|t| t["id"] == cur.as_str()).and_then(|t| t["name"].as_str()).unwrap_or("?").to_string();
                egui::ComboBox::from_id_salt("follow").selected_text(name).show_ui(ui, |ui| {
                    for t in &tracks {
                        if ui.selectable_label(t["id"] == cur.as_str(), t["name"].as_str().unwrap_or("")).clicked() {
                            actions.push(Action::Run("auto.setClip".into(), set(json!({ "track": t["id"] }))));
                        }
                    }
                });
                ui.end_row();
                ui.label("Listen to");
                let feat = a["feature"].as_str().unwrap_or("level").to_string();
                egui::ComboBox::from_id_salt("feature").selected_text(&feat).show_ui(ui, |ui| {
                    for f in commands::AUDIO_FEATURES {
                        if ui.selectable_label(feat == f, f).clicked() && feat != f {
                            actions.push(Action::Run("auto.setClip".into(), set(json!({ "feature": f }))));
                        }
                    }
                });
                ui.end_row();
                for (k, l, lo, hi, step) in [("amount", "Amount", -1.0, 1.0, 0.01), ("attack", "Attack ms", 0.0, 500.0, 1.0), ("release", "Release ms", 10.0, 2000.0, 10.0)] {
                    ui.label(l);
                    let old = a[k].as_f64().unwrap_or(0.0);
                    let mut x = old;
                    let r = ui.add(egui::Slider::new(&mut x, lo..=hi).step_by(step));
                    let x = (x / step).round() * step;
                    let x = (x * 100.0).round() / 100.0;
                    if by_user(&r) && x != old {
                        actions.push(Action::Merged("auto.setClip".into(), set(json!({ k: x })), format!("follow:{kid}:{k}")));
                    }
                    if r.drag_stopped() || r.lost_focus() {
                        actions.push(Action::EndMerge);
                    }
                    ui.end_row();
                }
                ui.label("Invert");
                let mut inv = a["invert"] == true;
                if ui.checkbox(&mut inv, "loud pulls it down").clicked() {
                    actions.push(Action::Run("auto.setClip".into(), set(json!({ "invert": inv }))));
                }
                ui.end_row();
            });
        }
        ui.separator();
        if ui.button("Delete this automation").clicked() {
            actions.push(Action::Run("auto.removeClip".into(), json!({ "clip": kid })));
            actions.push(Action::Select(None));
        }
    }

    fn comp(&mut self, ui: &mut egui::Ui, s: &Snap, actions: &mut Vec<Action>) {
        let c = &s.comp;
        let cid = c["id"].clone();
        theme::heading(ui, &format!("Comp · {}", c["name"].as_str().unwrap_or("")));
        ui.label(RichText::new("Select a clip on the timeline to edit its look.").color(T.dim));
        // The comp itself: its name, whether it's the main one (what the project renders), and deleting it.
        ui.horizontal(|ui| {
            let mut name = c["name"].as_str().unwrap_or("").to_string();
            let r = ui.add(egui::TextEdit::singleline(&mut name).desired_width(140.0)).on_hover_text("The comp's name");
            if r.changed() {
                actions.push(Action::Merged("comp.set".into(), json!({ "comp": cid, "name": name }), format!("comp.name:{cid}")));
            }
            if r.lost_focus() {
                actions.push(Action::EndMerge);
            }
            let main = s.project["mainComp"] == cid;
            if main {
                ui.label(RichText::new("main").small().color(T.dim)).on_hover_text("The project renders and exports this comp by default");
            } else {
                if ui.small_button("Make main").on_hover_text("Render and export this comp by default").clicked() {
                    actions.push(Action::Run("comp.setMain".into(), json!({ "comp": cid })));
                }
                if ui.small_button("Delete comp").on_hover_text("Only when no other comp uses it").clicked() {
                    actions.push(Action::Run("comp.remove".into(), json!({ "comp": cid })));
                }
            }
        });
        let mut fps = c["fps"].as_f64().unwrap_or(30.0);
        let mut frames = c["frames"].as_f64().unwrap_or(1.0) as i64;
        let mut long = c["longSide"].as_f64().unwrap_or(1024.0) as i64;
        let mut seed = c["seed"].as_f64().unwrap_or(0.0) as i64;
        let mut aspect = c["aspect"].as_str().unwrap_or("first image").to_string();
        egui::Grid::new("comp").num_columns(2).show(ui, |ui| {
            ui.label("Frame rate");
            if ui.add(egui::DragValue::new(&mut fps).range(1.0..=240.0).speed(0.1).update_while_editing(false)).changed() {
                actions.push(Action::Merged("comp.set".into(), json!({ "comp": cid, "fps": fps }), "comp.fps".into()));
            }
            ui.end_row();
            ui.label("Length");
            ui.horizontal(|ui| {
                // Typed lengths apply when the typing is done (Enter or clicking away), not digit by digit.
                if ui.add(egui::DragValue::new(&mut frames).range(1..=1_000_000).suffix(" frames").update_while_editing(false)).changed() {
                    actions.push(Action::Merged("comp.set".into(), json!({ "comp": cid, "frames": frames }), "comp.frames".into()));
                }
                // The same length in seconds (at the frame rate).
                let mut secs = frames as f64 / fps.max(1.0);
                if ui.add(egui::DragValue::new(&mut secs).range(0.01..=100_000.0).speed(0.05).max_decimals(2).suffix(" s").update_while_editing(false)).changed() {
                    actions.push(Action::Merged("comp.set".into(), json!({ "comp": cid, "frames": (secs * fps).round().max(1.0) }), "comp.frames".into()));
                }
            });
            ui.end_row();
            // Output size: a preset, the first source's shape, or any width and height (the shape locked or not).
            let first = c["aspect"] == "first image";
            let (w, h) = commands::doc::comp_size(&s.project, c, c["longSide"].as_f64().unwrap_or(1024.0), 0);
            let (w, h) = (w as i64, h as i64);
            let current = if first { "match first source".to_string() } else { SIZE_PRESETS.iter().find(|p| p.1 == w && p.2 == h).map_or("custom".to_string(), |p| p.0.to_string()) };
            ui.label("Size");
            egui::ComboBox::from_id_salt("comp-size").selected_text(current).width(200.0).show_ui(ui, |ui| {
                if ui.selectable_label(first, "match first source").clicked() {
                    actions.push(Action::Run("comp.set".into(), json!({ "comp": cid, "aspect": "first image" })));
                }
                for (label, pw, ph) in SIZE_PRESETS {
                    if ui.selectable_label(!first && pw == w && ph == h, label).clicked() {
                        actions.push(Action::Run("comp.set".into(), json!({ "comp": cid, "longSide": pw.max(ph), "aspect": format!("{pw}:{ph}") })));
                    }
                }
            });
            ui.end_row();
            ui.label("");
            ui.horizontal(|ui| {
                let (mut nw, mut nh) = (w, h);
                let rw = ui.add(egui::DragValue::new(&mut nw).range(8..=8192).suffix(" w")).on_hover_text("Width in pixels");
                ui.label("×");
                let rh = ui.add(egui::DragValue::new(&mut nh).range(8..=8192).suffix(" h")).on_hover_text("Height in pixels");
                let lock = !self.size_free;
                if ui.selectable_label(lock, "lock").on_hover_text(if lock { "Shape locked: changing one side scales the other. Click to set them separately" } else { "Shape free: width and height are set separately. Click to lock the shape" }).clicked() {
                    self.size_free = !self.size_free;
                }
                let long = c["longSide"].as_f64().unwrap_or(1024.0);
                let typed = if rw.changed() { Some((nw, true)) } else if rh.changed() { Some((nh, false)) } else { None };
                if let Some((v, is_w)) = typed {
                    let args = if lock {
                        let l = (v as f64 * long / if is_w { w } else { h } as f64).round().clamp(8.0, 8192.0);
                        json!({ "comp": cid, "longSide": l })
                    } else {
                        let (a, b) = if is_w { (v, h) } else { (w, v) };
                        json!({ "comp": cid, "longSide": a.max(b), "aspect": format!("{a}:{b}") })
                    };
                    actions.push(Action::Merged("comp.set".into(), args, "comp.size".into()));
                }
                if rw.drag_stopped() || rh.drag_stopped() || rw.lost_focus() || rh.lost_focus() {
                    actions.push(Action::EndMerge);
                }
            });
            ui.end_row();
            ui.label("Long side (px)");
            if ui.add(egui::DragValue::new(&mut long).range(8..=8192)).changed() {
                actions.push(Action::Merged("comp.set".into(), json!({ "comp": cid, "longSide": long }), "comp.long".into()));
            }
            ui.end_row();
            ui.label("Aspect");
            let r = ui.add(egui::TextEdit::singleline(&mut aspect).desired_width(110.0));
            if r.lost_focus() && aspect != c["aspect"].as_str().unwrap_or("") {
                actions.push(Action::Run("comp.set".into(), json!({ "comp": cid, "aspect": aspect })));
            }
            ui.end_row();
            ui.label("Background");
            let bg = c["background"].as_str().unwrap_or("transparent").to_string();
            egui::ComboBox::from_id_salt("bg").selected_text(&bg).show_ui(ui, |ui| {
                for o in ["transparent", "white", "black"] {
                    if ui.selectable_label(bg == o, o).clicked() && bg != o {
                        actions.push(Action::Run("comp.set".into(), json!({ "comp": cid, "background": o })));
                    }
                }
            });
            ui.end_row();
            ui.label("Seed");
            ui.horizontal(|ui| {
                if ui.add(egui::DragValue::new(&mut seed).range(0..=999_999)).changed() {
                    actions.push(Action::Merged("comp.set".into(), json!({ "comp": cid, "seed": seed }), "comp.seed".into()));
                }
                if ui.button("New").on_hover_text("A new seed for the whole comp (clips with their own seed keep it)").clicked() {
                    let r = (std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.subsec_nanos()) % 999_999) as i64;
                    actions.push(Action::Run("comp.set".into(), json!({ "comp": cid, "seed": r })));
                }
            });
            ui.end_row();
        });
        ui.separator();
        let on = modulate::look::active(c.get("look").and_then(Value::as_object));
        egui::CollapsingHeader::new(if on { "Look (on)" } else { "Look" }).id_salt("look").default_open(true).show(ui, |ui| panels::look(ui, s, actions));
        let n = c["macros"].as_array().map_or(0, Vec::len);
        egui::CollapsingHeader::new(format!("Macros ({n})")).id_salt("macros").default_open(true).show(ui, |ui| panels::macros(ui, s, actions));
        let n = c["triggers"].as_array().map_or(0, Vec::len);
        egui::CollapsingHeader::new(format!("Triggers ({n})")).id_salt("triggers").default_open(true).show(ui, |ui| panels::triggers(ui, s, actions));
        let n = s.project["controls"].as_array().map_or(0, Vec::len);
        egui::CollapsingHeader::new(format!("MIDI / OSC ({n})")).id_salt("controls").default_open(true).show(ui, |ui| panels::controls(ui, s, actions));
        let mods = modulations(s);
        egui::CollapsingHeader::new(format!("Modulation ({})", mods.len())).id_salt("mods").default_open(false).show(ui, |ui| {
            if mods.is_empty() {
                ui.label(RichText::new("Nothing moves a setting yet: automation lanes, LFOs, macros and MIDI / OSC mappings all list here.").small().color(T.dim));
            }
            for (kind, what, by, select) in &mods {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(*kind).small().color(T.accent));
                    let l = ui.add(egui::Label::new(what.as_str()).sense(egui::Sense::click()));
                    ui.label(RichText::new(by.as_str()).small().color(T.dim));
                    if let Some(id) = select
                        && l.on_hover_text("Select it").clicked()
                    {
                        actions.push(Action::Select(Some(id.clone())));
                    }
                });
            }
        });
        ui.separator();
        theme::heading(ui, "Final chain (on the whole comp)");
        let chain = c["finalChain"].as_array().cloned().unwrap_or_default();
        self.chain(ui, s, &chain, &format!("final:{}", cid.as_str().unwrap_or("")), 0, actions);
    }

    fn clip(&mut self, ui: &mut egui::Ui, s: &Snap, clip: &Value, actions: &mut Vec<Action>) {
        let kid = clip["id"].as_str().unwrap_or("").to_string();
        let mosh = clip["kind"] == "mosh";
        let sources = clip["sources"].as_array().cloned().unwrap_or_default();
        let title = sources.first().map(|x| source_name(s, x)).unwrap_or_else(|| "Clip".into());
        ui.horizontal(|ui| {
            theme::heading(ui, &title);
            ui.label(RichText::new(if mosh { "mosh clip" } else { "media clip" }).small().color(T.dim));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.small_button("x").on_hover_text("Deselect (Esc)").clicked() {
                    actions.push(Action::Select(None));
                }
            });
        });
        ui.label(RichText::new(format!("frames {}–{} · {} long", clip["start"], clip["start"].as_f64().unwrap_or(0.0) + clip["length"].as_f64().unwrap_or(0.0), clip["length"])).small().color(T.dim));
        ui.horizontal(|ui| {
            if !mosh && ui.button("Make mosh clip").on_hover_text("Take more sources and a base mix").clicked() {
                actions.push(Action::Run("clip.convert".into(), json!({ "clip": kid })));
            }
            egui::ComboBox::from_id_salt("recipe").selected_text("Recipe…").show_ui(ui, |ui| {
                for (name, _) in engine::still::recipes() {
                    if ui.selectable_label(false, *name).clicked() {
                        actions.push(Action::Run("recipe.apply".into(), json!({ "clip": kid, "recipe": name })));
                    }
                }
            });
        });
        // Resample: the comp's render fed back into this clip (S: this frame; Ctrl+J: consolidate its span).
        ui.horizontal(|ui| {
            if ui.button("Resample").on_hover_text("Render this frame into the clip's sources (S)").clicked() {
                actions.push(Action::Resample(None, None));
            }
            if ui.add(egui::Button::selectable(self.preset_menu, "Presets")).on_hover_text("The preset library: keep this clip's look by name, load a kept one, or save and load preset files").clicked() {
                self.preset_menu = !self.preset_menu;
                self.library = None;
            }
            if ui.button("Consolidate").on_hover_text("Render the clip's span (or the loop) into a video that becomes its only source, so the look is baked and the chain can start again (Ctrl+J)").clicked() {
                actions.push(Action::Consolidate(None));
            }
            if mosh {
                let mut mode = s.resample_mode;
                crate::resample::mode_select(ui, &mut mode);
                if mode != s.resample_mode {
                    actions.push(Action::ResampleMode(mode));
                }
            }
        });
        if self.preset_menu {
            // The library: presets kept by name, a click away; and preset files anywhere.
            let lib = self.library.get_or_insert_with(crate::presets::library).clone();
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut self.preset_name).hint_text("name").desired_width(110.0));
                let ok = crate::presets::file_name(&self.preset_name).is_some();
                if ui.add_enabled(ok, egui::Button::new("Keep").small()).on_hover_text("Keep this clip's look in the preset library under this name (the same name replaces it)").clicked() {
                    actions.push(crate::presets::keep(s, &self.preset_name));
                    self.preset_name.clear();
                    self.library = None;
                }
                if ui.small_button("Save file…").on_hover_text("Save the preset as a file anywhere").clicked() {
                    actions.push(crate::presets::save(s));
                }
                if ui.small_button("Load file…").clicked() {
                    actions.extend(crate::presets::load(s));
                }
            });
            if lib.is_empty() {
                ui.label(RichText::new("No presets kept yet: name this look and press Keep.").small().color(T.dim));
            }
            ui.horizontal_wrapped(|ui| {
                for (name, path) in &lib {
                    let b = ui.small_button(name).on_hover_text("Load this preset into the clip (right-click: show its file, or delete it)");
                    if b.clicked() {
                        actions.extend(crate::presets::load_file(&kid, path));
                    }
                    b.context_menu(|ui| {
                        if ui.button("Show in Explorer").clicked() {
                            crate::exports::reveal(path);
                            ui.close();
                        }
                        if ui.button("Delete from the library").on_hover_text("Deletes the preset's file; clips that used it keep their look").clicked() {
                            actions.push(Action::Status(match std::fs::remove_file(path) {
                                Ok(()) => format!("Deleted preset {name}."),
                                Err(e) => format!("Deleting {name} failed: {e}"),
                            }));
                            self.library = None;
                            ui.close();
                        }
                    });
                }
            });
        }
        // The clip's seed: the comp's, or its own (a take), which only this clip's effects follow.
        ui.horizontal(|ui| {
            let comp_seed = s.comp["seed"].as_i64().unwrap_or(0);
            let own = clip.get("seed").and_then(Value::as_i64);
            ui.label("Seed").on_hover_text("This clip's own seed (its effects' randomness); the comp seed when it has none");
            ui.monospace(format!("{}", own.unwrap_or(comp_seed)));
            if ui.button("New").on_hover_text("A new seed for this clip only (kept in its takes)").clicked() {
                actions.push(Action::Run("clip.take".into(), json!({ "clip": kid, "seed": random_seed() })));
            }
            if ui.button("Audition…").on_hover_text("Six seeds for this clip side by side; click one to keep it (V)").clicked() {
                actions.push(Action::Variations);
            }
            match own {
                Some(_) => {
                    if ui.button("Use comp's").on_hover_text("Back to the comp seed (the takes stay)").clicked() {
                        actions.push(Action::Run("clip.take".into(), json!({ "clip": kid, "clear": true })));
                    }
                }
                None => {
                    ui.label(RichText::new("(comp's)").small().color(T.dim));
                }
            }
        });
        let takes = clip["takes"].as_array().map_or(0, |t| t.len());
        if takes > 1 {
            ui.horizontal(|ui| {
                ui.label(RichText::new(format!("{takes} takes")).small().color(T.dim));
                if ui.small_button("< Prev").clicked() {
                    actions.push(Action::Run("clip.take".into(), json!({ "clip": kid, "step": -1 })));
                }
                if ui.small_button("Next >").clicked() {
                    actions.push(Action::Run("clip.take".into(), json!({ "clip": kid, "step": 1 })));
                }
            });
        }

        // A clip of a motion comp: its layers and their properties.
        #[cfg(feature = "motion")]
        if let Some(m) = crate::motion_rack::media_of(s, clip) {
            self.motion.show(ui, s, clip, m, actions);
        }
        ui.separator();
        theme::heading(ui, "Sources");
        for (i, src) in sources.iter().enumerate() {
            ui.horizontal(|ui| {
                ui.label(format!("{}. {}", i + 1, source_name(s, src)));
                if mosh {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button("x").clicked() {
                            actions.push(Action::Run("source.remove".into(), json!({ "clip": kid, "index": i })));
                        }
                        if i + 1 < sources.len() && ui.small_button("v").clicked() {
                            actions.push(Action::Run("source.move".into(), json!({ "clip": kid, "index": i, "delta": 1 })));
                        }
                        if i > 0 && ui.small_button("^").clicked() {
                            actions.push(Action::Run("source.move".into(), json!({ "clip": kid, "index": i, "delta": -1 })));
                        }
                    });
                }
            });
            if let Some(m) = src.get("media").and_then(Value::as_str).and_then(|m| s.media(m)) {
                if m.get("generator").is_some_and(|g| g.is_object()) {
                    ui.indent(("gen", i), |ui| generator_settings(ui, s, m, actions));
                }
                if m.get("video").is_some_and(|v| !v.is_null()) {
                    let mut inn = src["in"].as_f64().unwrap_or(0.0);
                    let r = ui.add(egui::Slider::new(&mut inn, 0.0..=m["video"]["duration"].as_f64().unwrap_or(1.0)).text("in (s)").step_by(0.01));
                    if r.changed() {
                        actions.push(Action::Merged("source.set".into(), json!({ "clip": kid, "index": i, "in": inn }), format!("in:{kid}:{i}")));
                    }
                    if r.drag_stopped() {
                        actions.push(Action::EndMerge);
                    }
                }
            }
        }
        if mosh {
            egui::ComboBox::from_id_salt("addsrc").selected_text("Add source…").show_ui(ui, |ui| {
                for m in s.project["media"].as_array().into_iter().flatten() {
                    let is_audio = m.get("audio").is_some_and(|a| !a.is_null()) && m.get("video").is_none_or(|v| v.is_null());
                    if !is_audio && ui.selectable_label(false, m["name"].as_str().unwrap_or("?")).clicked() {
                        actions.push(Action::Run("source.add".into(), json!({ "clip": kid, "source": { "media": m["id"] } })));
                    }
                }
                for c in s.project["comps"].as_array().into_iter().flatten().filter(|c| c["id"] != s.comp["id"]) {
                    if ui.selectable_label(false, format!("comp: {}", c["name"].as_str().unwrap_or("?"))).clicked() {
                        actions.push(Action::Run("source.add".into(), json!({ "clip": kid, "source": { "comp": c["id"] } })));
                    }
                }
                if ui.selectable_label(false, "Tracks below").clicked() {
                    actions.push(Action::Run("source.add".into(), json!({ "clip": kid, "source": { "below": true } })));
                }
            });
        }

        // Time: how the sources play (speed, reverse, past their end), for clips with a media or comp source.
        if sources.iter().any(|x| x.get("below").is_none()) {
            ui.separator();
            ui.horizontal(|ui| {
                theme::heading(ui, "Time");
                ui.label(egui::RichText::new("how the sources play").small().color(T.dim));
            });
            time_controls(ui, clip, &kid, "clip.set", true, actions);
        }

        // The transition into the next clip (a clip starting where this one ends): kind, length and direction.
        let end = clip["start"].as_f64().unwrap_or(0.0) + clip["length"].as_f64().unwrap_or(0.0);
        let cut = s.comp["tracks"].as_array().into_iter().flatten().find(|t| t["clips"].as_array().is_some_and(|ks| ks.iter().any(|k| k["id"] == kid.as_str()))).is_some_and(|t| {
            t["clips"].as_array().into_iter().flatten().any(|k| k["id"] != kid.as_str() && (k["start"].as_f64().unwrap_or(-9.0) - end).abs() < 0.5)
        });
        let tr = clip.get("transition").filter(|t| t.is_object());
        if cut || tr.is_some() {
            ui.separator();
            ui.horizontal(|ui| {
                theme::heading(ui, "Transition");
                ui.label(RichText::new("into the next clip (Ctrl+T)").small().color(T.dim));
            });
            let kind = tr.and_then(|t| t["type"].as_str()).unwrap_or("none").to_string();
            ui.horizontal(|ui| {
                let mut pick = kind.clone();
                egui::ComboBox::from_id_salt(("trans", &kid)).selected_text(&pick).show_ui(ui, |ui| {
                    for t in std::iter::once("none").chain(commands::TRANSITION_TYPES) {
                        ui.selectable_value(&mut pick, t.to_string(), t);
                    }
                });
                if pick != kind {
                    actions.push(Action::Run("clip.transition".into(), json!({ "clip": kid, "type": pick })));
                }
                if let Some(t) = tr {
                    let mut len = t["length"].as_f64().unwrap_or(15.0);
                    let r = ui.add(egui::DragValue::new(&mut len).range(1.0..=240.0).suffix(" frames")).on_hover_text("How long it runs over the next clip's first frames");
                    if r.changed() {
                        actions.push(Action::Merged("clip.transition".into(), json!({ "clip": kid, "type": kind, "length": len.round() }), format!("trlen:{kid}")));
                    }
                    if r.drag_stopped() || r.lost_focus() {
                        actions.push(Action::EndMerge);
                    }
                    if kind == "wipe" || kind == "slitscan" {
                        let dir = t["dir"].as_str().unwrap_or("right").to_string();
                        let mut d = dir.clone();
                        egui::ComboBox::from_id_salt(("trdir", &kid)).selected_text(&d).width(70.0).show_ui(ui, |ui| {
                            for x in commands::TRANSITION_DIRS {
                                ui.selectable_value(&mut d, x.to_string(), x);
                            }
                        });
                        if d != dir {
                            actions.push(Action::Run("clip.transition".into(), json!({ "clip": kid, "type": kind, "dir": d })));
                        }
                    }
                }
            });
        }

        ui.separator();
        theme::heading(ui, if mosh { "Base mix" } else { "Fit" });
        let base = &clip["base"];
        let resolved = crate::visible::with_defaults(engine::basemix::base_params(), base);
        for d in engine::basemix::base_params().iter() {
            if !mosh && !FIT_KEYS.contains(&d.key) {
                continue;
            }
            if !crate::visible::visible("base", d.key, &resolved) {
                continue;
            }
            let e = param_ui(ui, d, &base[d.key], sources.len());
            help_tip(&e, "base", d.key);
            mod_badge(ui, s, &json!({ "base": kid, "param": d.key }), clip["baseAnim"].get(d.key).is_some_and(|l| l.is_object()));
            let lfo = clip["baseAnim"].get(d.key).filter(|l| l.is_object());
            if let Some(r) = &e.resp {
                automate_menu(r, s, json!({ "base": kid, "param": d.key }), d.animatable.then_some(lfo.is_some()), actions);
            }
            push(actions, e, "base.set", json!({ "clip": kid, "key": d.key }), format!("base:{kid}:{}", d.key));
            if let Some(l) = lfo {
                lfo_panel(ui, &json!({ "clip": kid, "param": d.key }), l, actions);
            }
        }

        ui.separator();
        theme::heading(ui, "Effects");
        let chain = clip["chain"].as_array().cloned().unwrap_or_default();
        self.chain(ui, s, &chain, &kid, sources.len(), actions);
        if let Some(t) = s.selected_track() {
            ui.separator();
            self.track(ui, s, t, actions);
        }
    }

    /// The selected audio clip (gain, fades, speed and direction; a linked picture clip shares the speed and
    /// direction) and its track (name, volume, mute, solo, remove).
    fn audio_clip(&mut self, ui: &mut egui::Ui, s: &Snap, clip: &Value, track: &Value, actions: &mut Vec<Action>) {
        let kid = clip["id"].as_str().unwrap_or("").to_string();
        let name = clip["media"].as_str().and_then(|m| s.media(m)).and_then(|m| m["name"].as_str()).unwrap_or("missing");
        ui.horizontal(|ui| {
            theme::heading(ui, "Audio clip");
            let linked = if clip.get("link").is_some_and(|l| !l.is_null()) { " · linked to its picture" } else { "" };
            ui.label(egui::RichText::new(format!("{name}{linked}")).small().color(T.dim));
        });
        let mut gain = clip["gain"].as_f64().unwrap_or(1.0);
        let r = ui.add(egui::Slider::new(&mut gain, 0.0..=2.0).step_by(0.01).text("Gain")).on_hover_text("The clip's own volume (linear; the track's is below). Double-click: 1");
        merged(actions, &r, r.changed(), "audio.setClip", json!({ "clip": kid, "gain": gain }), format!("again:{kid}"));
        if r.double_clicked() {
            actions.push(Action::Run("audio.setClip".into(), json!({ "clip": kid, "gain": 1.0 })));
        }
        let fps = s.comp["fps"].as_f64().unwrap_or(30.0);
        let len = clip["length"].as_f64().unwrap_or(1.0);
        for (key, label, tip) in [("fadeIn", "Fade in (frames)", "Frames of fade from the clip's start (0: none)"), ("fadeOut", "Fade out (frames)", "Frames of fade before the clip's end (0: none)")] {
            let mut v = clip[key].as_f64().unwrap_or(0.0);
            let r = ui.add(egui::Slider::new(&mut v, 0.0..=len.max(1.0)).step_by(1.0).text(label)).on_hover_text(format!("{tip}; {:.2} s", v / fps));
            merged(actions, &r, r.changed(), "audio.setClip", json!({ "clip": kid, key: v.round() }), format!("{key}:{kid}"));
        }
        for (arg, key, label) in [("in", "fadeInCurve", "Fade in curve"), ("out", "fadeOutCurve", "Fade out curve")] {
            let mut v = clip[key].as_f64().unwrap_or(0.0);
            let r = ui.add(egui::Slider::new(&mut v, -1.0..=1.0).step_by(0.01).text(label)).on_hover_text("The fade's shape: below 0 it stays quiet and rises late, above 0 it rises early; 0 is a straight line. On the timeline: hold Alt over the fade and drag up or down. Double-click: 0");
            merged(actions, &r, r.changed(), "audio.fadeCurve", json!({ "clip": kid, arg: v }), format!("{key}:{kid}"));
            if r.double_clicked() {
                actions.push(Action::Run("audio.fadeCurve".into(), json!({ "clip": kid, arg: 0.0 })));
            }
        }
        time_controls(ui, clip, &kid, "audio.setClip", false, actions);

        ui.separator();
        let tid = track["id"].as_str().unwrap_or("").to_string();
        theme::heading(ui, "Audio track");
        let mut tname = track["name"].as_str().unwrap_or("").to_string();
        let r = ui.add(egui::TextEdit::singleline(&mut tname).desired_width(160.0)).on_hover_text("The track's name");
        if r.lost_focus() && tname != track["name"].as_str().unwrap_or("") {
            actions.push(Action::Run("audio.setTrack".into(), json!({ "track": tid, "name": tname })));
        }
        let mut tg = track["gain"].as_f64().unwrap_or(1.0);
        let r = ui.add(egui::Slider::new(&mut tg, 0.0..=2.0).step_by(0.01).text("Volume")).on_hover_text("The track's volume (linear). Double-click: 1");
        merged(actions, &r, r.changed(), "audio.setTrack", json!({ "track": tid, "gain": tg }), format!("tgain:{tid}"));
        if r.double_clicked() {
            actions.push(Action::Run("audio.setTrack".into(), json!({ "track": tid, "gain": 1.0 })));
        }
        ui.horizontal(|ui| {
            for (key, label) in [("mute", "Mute"), ("solo", "Solo")] {
                let mut on = track[key] == true;
                if ui.checkbox(&mut on, label).changed() {
                    actions.push(Action::Run("audio.setTrack".into(), json!({ "track": tid, key: on })));
                }
            }
            if ui.button("Remove track").on_hover_text("Remove this audio track and its clips (Ctrl+Z brings it back)").clicked() {
                actions.push(Action::Run("audio.removeTrack".into(), json!({ "track": tid })));
                actions.push(Action::Select(None));
            }
        });
    }

    /// A track's insert (the chain every clip on it passes through, after its own chain and before the blend), its
    /// sends to the return tracks, and freeze. Shown for the selected track, and under the selected clip's chain.
    fn track(&mut self, ui: &mut egui::Ui, s: &Snap, t: &Value, actions: &mut Vec<Action>) {
        let tid = t["id"].as_str().unwrap_or("").to_string();
        let ret = t["return"] == true;
        theme::heading(ui, &format!("Track insert: {}", t["name"].as_str().unwrap_or("")));
        ui.label(RichText::new(if ret { "on what the sends bring in, before the blend" } else { "every clip on the track, before the blend" }).small().color(T.dim));
        let frozen = t.get("frozen").is_some_and(|f| !f.is_null());
        if frozen {
            let stale = commands::freeze::freeze_stale(&s.project, &tid).unwrap_or(false);
            ui.label(RichText::new(if stale { "Frozen, but stale: what it depended on changed. Refreeze to render it again." } else { "Frozen: its rendered video plays instead of its clips. Unfreeze to edit them." }).small().color(if stale { T.warn } else { T.dim }));
        }
        ui.horizontal(|ui| {
            let stale = frozen && commands::freeze::freeze_stale(&s.project, &tid).unwrap_or(false);
            let label = if !frozen { "Freeze" } else if stale { "Refreeze" } else { "Unfreeze" };
            let tip = if !frozen { "Render this track to a video and play that instead of its clips, to save time while you work on the others. Mute, solo, blend and opacity stay live" } else if stale { "Render it again: something it depended on changed since" } else { "Play its clips again" };
            if !ret && ui.button(label).on_hover_text(tip).clicked() {
                actions.push(Action::Freeze(tid.clone()));
            }
            if frozen && ui.button("Flatten").on_hover_text("The rendered video becomes the track's one clip; its clips, transitions and insert go (Ctrl+Z brings them back)").clicked() {
                actions.push(Action::AskFlatten(tid.clone()));
            }
        });
        let chain = t["chain"].as_array().cloned().unwrap_or_default();
        self.chain(ui, s, &chain, &format!("track:{tid}"), 1, actions);
        let returns: Vec<&Value> = s.comp["tracks"].as_array().into_iter().flatten().filter(|r| r["return"] == true && r["id"] != t["id"]).collect();
        if !returns.is_empty() {
            ui.separator();
            theme::heading(ui, "Sends");
            for r in returns {
                let rid = r["id"].as_str().unwrap_or("");
                let mut level = t["sends"][rid].as_f64().unwrap_or(0.0);
                let resp = ui.add(egui::Slider::new(&mut level, 0.0..=1.0).text(r["name"].as_str().unwrap_or("return"))).on_hover_text("How much of this track's picture (after its insert) the return shows. Double-click: 0. Right-click to automate it");
                let target = json!({ "track": tid, "prop": "send", "to": rid });
                automate_menu(&resp, s, target, None, actions);
                let key = format!("send:{tid}:{rid}");
                if resp.double_clicked() {
                    actions.push(Action::Run("track.send".into(), json!({ "track": tid, "to": rid, "level": 0.0 })));
                } else if resp.changed() {
                    actions.push(Action::Merged("track.send".into(), json!({ "track": tid, "to": rid, "level": level }), key));
                }
                if resp.drag_stopped() {
                    actions.push(Action::EndMerge);
                }
            }
        }
    }

    /// A graph node's own settings for the node editor's side panel: a stack's chain, or a mix node's base mix
    /// (linked nodes are the clip itself and stay in the rack).
    pub fn node_settings(&mut self, ui: &mut egui::Ui, s: &Snap, node: &Value, sources: usize, actions: &mut Vec<Action>) {
        let nid = node["id"].as_str().unwrap_or("").to_string();
        let linked = node["linked"] == true;
        if node["kind"] == "stack" && ui.small_button("Join with the stack it feeds").on_hover_text("One stack from this one and the stack wired after it (only that one, on its image port)").clicked() {
            actions.push(Action::Run("node.join".into(), json!({ "node": nid })));
        }
        match node["kind"].as_str().unwrap_or("") {
            "stack" if linked => {
                ui.label(RichText::new("The clip's own chain: edit it on the rack's Clip tab (Split there cuts it in two).").small().color(T.dim));
            }
            "stack" => {
                let chain = node["chain"].as_array().cloned().unwrap_or_default();
                self.chain(ui, s, &chain, &format!("node:{nid}"), sources, actions);
            }
            "mix" if linked => {
                ui.label(RichText::new("The clip's sources and base mix: edit them on the rack's Clip tab.").small().color(T.dim));
            }
            "mix" => {
                let base = &node["base"];
                let resolved = crate::visible::with_defaults(engine::basemix::base_params(), base);
                for d in engine::basemix::base_params().iter() {
                    if !crate::visible::visible("base", d.key, &resolved) {
                        continue;
                    }
                    let e = param_ui(ui, d, &base[d.key], sources);
                    help_tip(&e, "base", d.key);
                    if let Some(r) = &e.resp {
                        automate_menu(r, s, json!({ "base": nid, "param": d.key }), None, actions);
                    }
                    push(actions, e, "base.set", json!({ "clip": nid, "key": d.key }), format!("base:{nid}:{}", d.key));
                }
            }
            _ => {}
        }
    }

    fn chain(&mut self, ui: &mut egui::Ui, s: &Snap, chain: &[Value], target: &str, sources: usize, actions: &mut Vec<Action>) {
        // A solo whose effect has gone (removed, or another chain shown) is forgotten.
        if let Some((id, _)) = self.solo.get(target) {
            if !chain.iter().any(|f| f["id"] == id.as_str()) {
                self.solo.remove(target);
            }
        }
        let mut solo = std::mem::take(&mut self.solo);
        // A stack node's chain (a graph's own stack, or a graph clip's linked one) splits in two at an effect.
        let stack_node: Option<String> = target.strip_prefix("node:").map(str::to_string).or_else(|| {
            let k = s.comp["tracks"].as_array()?.iter().find_map(|t| t["clips"].as_array()?.iter().find(|k| k["id"] == target))?;
            k["graph"]["nodes"].as_array()?.iter().find(|n| n["kind"] == "stack" && n["linked"] == true)?["id"].as_str().map(str::to_string)
        });
        for (i, fx) in chain.iter().enumerate() {
            let fid = fx["id"].as_str().unwrap_or("").to_string();
            let Some(def) = engine::effects::effect(fx["type"].as_str().unwrap_or("")) else {
                ui.label(RichText::new(format!("{} (unknown effect)", fx["type"])).color(T.warn));
                continue;
            };
            let id = ui.make_persistent_id(("fx", &fid));
            // An effect with LFOs starts open (its animators show under their settings) and says how many it has.
            let lfos = fx["anim"].as_object().map_or(0, |m| m.values().filter(|v| v.is_object()).count());
            egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), id, lfos > 0 || fx["params"]["maskOn"] == true)
                .show_header(ui, |ui| {
                    let mut on = fx["on"].as_bool().unwrap_or(true);
                    if ui.checkbox(&mut on, "").on_hover_text("On / off").changed() {
                        actions.push(Action::Run("effect.set".into(), json!({ "effect": fid, "on": on })));
                    }
                    // The name: drag it onto another effect's name to move it there.
                    let l = ui.add(egui::Label::new(RichText::new(def.label).strong().color(if on { T.text } else { T.dim })).sense(egui::Sense::drag()));
                    l.dnd_set_drag_payload((target.to_string(), i));
                    if l.dragged() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                    } else if l.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
                    }
                    if let Some(p) = l.dnd_hover_payload::<(String, usize)>().filter(|p| p.0 == target && p.1 != i) {
                        let y = if p.1 < i { l.rect.bottom() } else { l.rect.top() };
                        ui.painter().hline(l.rect.left()..=ui.max_rect().right(), y, egui::Stroke::new(2.0, T.accent));
                    }
                    if let Some(p) = l.dnd_release_payload::<(String, usize)>().filter(|p| p.0 == target && p.1 != i) {
                        let moved = chain[p.1]["id"].clone();
                        actions.push(Action::Run("effect.move".into(), json!({ "effect": moved, "delta": i as i64 - p.1 as i64 })));
                    }
                    l.context_menu(|ui| {
                        if ui.button("Copy").on_hover_text("Copy this effect with its settings, LFOs and seed: paste it on any clip, track insert or final chain").clicked() {
                            self.fx_clip = vec![fx.clone()];
                            ui.ctx().copy_text(crate::timeline::effects_to_text(&self.fx_clip));
                            actions.push(Action::Status(format!("Copied {} (Ctrl+V pastes it onto the selected clip).", def.label)));
                            ui.close();
                        }
                        if ui.add_enabled(!self.fx_clip.is_empty(), egui::Button::new(format!("Paste after ({})", self.fx_clip.len()))).clicked() {
                            actions.push(Action::Run("effect.paste".into(), json!({ "target": target, "effects": self.fx_clip, "index": i + 1 })));
                            ui.close();
                        }
                        if ui.button("Duplicate").clicked() {
                            actions.push(Action::Run("effect.duplicate".into(), json!({ "effect": fid })));
                            ui.close();
                        }
                        if ui.button("Reset settings").on_hover_text("Every setting back to its default (double-click a slider resets just that one)").clicked() {
                            actions.push(Action::Run("effect.reset".into(), json!({ "effect": fid })));
                            ui.close();
                        }
                        ui.separator();
                        if ui.button("Remove").clicked() {
                            actions.push(Action::Run("effect.remove".into(), json!({ "effect": fid })));
                            ui.close();
                        }
                    });
                    let tip = crate::help::effect(fx["type"].as_str().unwrap_or("")).unwrap_or("");
                    l.on_hover_text(format!("{tip}{}Drag onto another effect to move it; right-click to copy, paste or reset.", if tip.is_empty() { "" } else { " " }));
                    // Its render time (the last frames, smoothed); orange over 25 ms, as in the Electron rack.
                    if let Some(ms) = engine::timing::ms(&fid).filter(|_| on) {
                        ui.label(RichText::new(format!("{ms:.0} ms")).small().color(if ms > 25.0 { T.warn } else { T.dim })).on_hover_text("How long this effect took on the last frames");
                    }
                    if lfos > 0 {
                        ui.label(RichText::new(format!("LFO {lfos}")).small().color(T.accent)).on_hover_text("Settings swept by an LFO");
                    }
                    if fx["params"]["maskOn"] == true && fx["type"] != engine::mask::CUT {
                        ui.label(RichText::new("M").small().strong().color(T.accent)).on_hover_text("This effect applies only inside its mask (the Mask section below its settings)");
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button("x").on_hover_text("Remove").clicked() {
                            actions.push(Action::Run("effect.remove".into(), json!({ "effect": fid })));
                        }
                        // Solo: only this effect of the chain plays; again, the others come back as they were. One
                        // undo step each way.
                        let soloed = solo.get(target).is_some_and(|(id, _)| *id == fid);
                        if ui.selectable_label(soloed, "S").on_hover_text("Solo: hear only this effect of the chain (again: back as it was)").clicked() {
                            let key = format!("solo:{target}");
                            let ids: Vec<String> = chain.iter().map(|f| f["id"].as_str().unwrap_or("").to_string()).collect();
                            let is_on = |id: &str| chain.iter().any(|f| f["id"] == id && f["on"].as_bool().unwrap_or(true));
                            if soloed {
                                let (_, were) = solo.remove(target).unwrap_or_default();
                                for id in were.iter().filter(|id| ids.contains(id) && !is_on(id)) {
                                    actions.push(Action::Merged("effect.set".into(), json!({ "effect": id, "on": true }), key.clone()));
                                }
                            } else {
                                // Soloing another while one is soloed keeps the first set of "were on".
                                let were: Vec<String> = match solo.get(target) {
                                    Some((prev, were)) => were.iter().cloned().chain(std::iter::once(prev.clone())).filter(|id| *id != fid).collect(),
                                    None => ids.iter().filter(|id| **id != fid && is_on(id)).cloned().collect(),
                                };
                                for id in ids.iter().filter(|id| **id != fid && is_on(id)) {
                                    actions.push(Action::Merged("effect.set".into(), json!({ "effect": id, "on": false }), key.clone()));
                                }
                                if !on {
                                    actions.push(Action::Merged("effect.set".into(), json!({ "effect": fid, "on": true }), key.clone()));
                                }
                                solo.insert(target.to_string(), (fid.clone(), were));
                            }
                            actions.push(Action::EndMerge);
                        }
                        if i + 1 < chain.len() && ui.small_button("v").clicked() {
                            actions.push(Action::Run("effect.move".into(), json!({ "effect": fid, "delta": 1 })));
                        }
                        if i > 0 && ui.small_button("^").clicked() {
                            actions.push(Action::Run("effect.move".into(), json!({ "effect": fid, "delta": -1 })));
                        }
                        if let Some(n) = stack_node.as_ref().filter(|_| i > 0)
                            && ui.small_button("Split").on_hover_text("Split the stack here: this effect and the ones after it go to a new stack wired after it").clicked()
                        {
                            actions.push(Action::Run("node.split".into(), json!({ "node": n, "at": i })));
                        }
                        if ui.small_button("Dup").on_hover_text("Duplicate").clicked() {
                            actions.push(Action::Run("effect.duplicate".into(), json!({ "effect": fid })));
                        }
                        if ui.small_button("Reseed").on_hover_text("A new random look for this effect only").clicked() {
                            actions.push(Action::Run("effect.reseed".into(), json!({ "effect": fid })));
                        }
                    });
                })
                .body(|ui| {
                    seed_mode(ui, fx, &fid, actions);
                    let resolved = crate::visible::with_defaults(&def.params, &fx["params"]);
                    let kind = fx["type"].as_str().unwrap_or("");
                    for d in &def.params {
                        if !crate::visible::visible(kind, d.key, &resolved) {
                            continue;
                        }
                        let e = param_ui(ui, d, &fx["params"][d.key], sources);
                        help_tip(&e, kind, d.key);
                        mod_badge(ui, s, &json!({ "effect": fid, "param": d.key }), fx["anim"].get(d.key).is_some_and(|l| l.is_object()));
                        let lfo = fx["anim"].get(d.key).filter(|l| l.is_object());
                        let can = d.animatable && matches!(d.kind, Kind::Number { .. } | Kind::Enum { .. } | Kind::Bool { .. });
                        if let Some(r) = &e.resp {
                            automate_menu(r, s, json!({ "effect": fid, "param": d.key }), can.then_some(lfo.is_some()), actions);
                        }
                        push(actions, e, "param.set", json!({ "effect": fid, "key": d.key }), format!("param:{fid}:{}", d.key));
                        if let Some(l) = lfo {
                            lfo_panel(ui, &json!({ "effect": fid, "param": d.key }), l, actions);
                        }
                    }
                    mask_section(ui, s, fx, &fid, sources, actions);
                });
        }
        // Add effect: the effects in folders; a click adds one to the end of the chain. Beside it, the chain copied
        // whole and copied effects pasted at its end.
        ui.horizontal(|ui| {
        if ui.add_enabled(!chain.is_empty(), egui::Button::new("Copy all").small()).on_hover_text("Copy this whole chain: paste it on another clip, a track insert or the final chain (Ctrl+V pastes onto the selected clip)").clicked() {
            self.fx_clip = chain.to_vec();
            ui.ctx().copy_text(crate::timeline::effects_to_text(&self.fx_clip));
            actions.push(Action::Status(format!("Copied {} effect{}.", chain.len(), if chain.len() == 1 { "" } else { "s" })));
        }
        if ui.add_enabled(!self.fx_clip.is_empty(), egui::Button::new(format!("Paste ({})", self.fx_clip.len())).small()).on_hover_text("The copied effects at the end of this chain").clicked() {
            actions.push(Action::Run("effect.paste".into(), json!({ "target": target, "effects": self.fx_clip })));
        }
        // The menu stays open on a click inside (the find box, a pin); adding an effect closes it.
        let cfg = egui::containers::menu::MenuConfig::new().close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
        // (A rack shows several chains, each with this menu: the find box belongs to the one that is open.)
        let mine = self.find.0 == target;
        let mut find = if mine { std::mem::take(&mut self.find.1) } else { String::new() };
        let mut favs = std::mem::take(&mut self.favs);
        let (_, open) = egui::containers::menu::MenuButton::new("Add effect").config(cfg).ui(ui, |ui| {
            let r = ui.add(egui::TextEdit::singleline(&mut find).hint_text("find an effect…").desired_width(170.0));
            let hits = found(&find);
            if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                if let Some(kind) = hits.first() {
                    actions.push(Action::Run("effect.add".into(), json!({ "target": target, "type": kind })));
                    ui.close();
                }
            } else if !r.has_focus() {
                // Typing goes to the find box for as long as the menu is open (never to the timeline's keys).
                r.request_focus();
            }
            if !find.trim().is_empty() {
                if hits.is_empty() {
                    ui.label(RichText::new("No effect by that name.").small().color(T.dim));
                }
                for kind in hits {
                    if effect_row(ui, kind, &mut favs, target, actions) {
                        ui.close();
                    }
                }
                return;
            }
            if !favs.is_empty() {
                ui.label(RichText::new("Pinned").small().color(T.dim));
                for kind in favs.clone() {
                    if effect_row(ui, &kind, &mut favs, target, actions) {
                        ui.close();
                    }
                }
                ui.separator();
            }
            for (folder, kinds) in folders() {
                ui.menu_button(folder, |ui| {
                    for kind in kinds {
                        if effect_row(ui, kind, &mut favs, target, actions) {
                            ui.close();
                        }
                    }
                });
            }
        });
        // Closed: the next opening starts with an empty find box.
        if open.is_some() {
            self.find = (target.to_string(), find);
        } else if mine {
            self.find = Default::default();
        }
        self.favs = favs;
        });
        self.solo = solo;
    }
}

//! The rack: the selected clip's sources, base mix and effect chain, or (nothing selected) the comp's settings and
//! final chain. Every control is generated from the param schemas; each edit is a command (a slider drag is one
//! undo step).

use crate::theme::{self, T};
use crate::{Action, Snap};
use eframe::egui::{self, RichText};
use engine::params::{Kind, ParamDef};
use serde_json::{Value, json};

#[derive(Default)]
pub struct View {
    add_effect: String,
}

const FIT_KEYS: [&str; 5] = ["fit", "px", "py", "scale", "turn"];

/// One param's edit: the new value, whether it merges with the edits before it (a drag, typing), and whether a drag
/// (or typing) just ended.
struct Edit {
    value: Option<Value>,
    merge: bool,
    ended: bool,
}

fn edit(value: Option<Value>, merge: bool, ended: bool) -> Edit {
    Edit { value, merge, ended }
}

/// One param's control.
fn param_ui(ui: &mut egui::Ui, d: &ParamDef, v: &Value, sources: usize) -> Edit {
    let label = d.label;
    match &d.kind {
        Kind::Number { min, max, step, default, .. } => {
            let old = v.as_f64().unwrap_or(*default);
            let mut x = old;
            let r = ui.add(egui::Slider::new(&mut x, *min..=*max).step_by(*step).text(label).clamping(egui::SliderClamping::Edits));
            let ended = r.drag_stopped() || r.lost_focus();
            // Rounded to the step's decimals (0.7, not 0.7000000000000001), and only what the user did.
            let decimals = (-step.log10().floor()).max(0.0).min(9.0) as i32;
            let x = (x * 10f64.powi(decimals)).round() / 10f64.powi(decimals);
            edit((by_user(&r) && x != old).then(|| engine::params::num_value(x)), true, ended)
        }
        Kind::Enum { options, default } => {
            let cur = v.as_str().unwrap_or(default).to_string();
            let mut out = None;
            egui::ComboBox::from_label(label).selected_text(&cur).show_ui(ui, |ui| {
                for o in options {
                    if ui.selectable_label(cur == *o, *o).clicked() && cur != *o {
                        out = Some(json!(o));
                    }
                }
            });
            edit(out, false, false)
        }
        Kind::Bool { default } => {
            let mut b = v.as_bool().unwrap_or(*default);
            let r = ui.checkbox(&mut b, label);
            edit((r.clicked() && r.changed()).then(|| json!(b)), false, false)
        }
        Kind::Color { default } => {
            let mut text = v.as_str().unwrap_or(default).to_string();
            let mut out = None;
            ui.horizontal(|ui| {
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
            edit(out, true, false)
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

/// Queue an edit: `args` plus the value, merged (a drag) or as one step.
fn push(actions: &mut Vec<Action>, e: Edit, name: &str, mut args: Value, key: String) {
    if let Some(v) = e.value {
        args["value"] = v;
        actions.push(if e.merge { Action::Merged(name.into(), args, key) } else { Action::Run(name.into(), args) });
    }
    if e.ended {
        actions.push(Action::EndMerge);
    }
}

/// A seed for "New": 0–999998, as the Electron app's randomSeed.
fn random_seed() -> i64 {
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
fn by_user(r: &egui::Response) -> bool {
    r.changed() && (r.dragged() || r.drag_stopped() || r.has_focus() || r.lost_focus() || r.clicked())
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
    pub fn show(&mut self, ui: &mut egui::Ui, s: &Snap, actions: &mut Vec<Action>) {
        egui::ScrollArea::vertical().id_salt("rack").auto_shrink([false, false]).show(ui, |ui| match s.selected_clip() {
            Some((_, clip)) => self.clip(ui, s, clip, actions),
            None => self.comp(ui, s, actions),
        });
    }

    fn comp(&mut self, ui: &mut egui::Ui, s: &Snap, actions: &mut Vec<Action>) {
        let c = &s.comp;
        let cid = c["id"].clone();
        theme::heading(ui, &format!("Comp · {}", c["name"].as_str().unwrap_or("")));
        ui.label(RichText::new("Select a clip on the timeline to edit its look.").color(T.dim));
        let mut fps = c["fps"].as_f64().unwrap_or(30.0);
        let mut frames = c["frames"].as_f64().unwrap_or(1.0) as i64;
        let mut long = c["longSide"].as_f64().unwrap_or(1024.0) as i64;
        let mut seed = c["seed"].as_f64().unwrap_or(0.0) as i64;
        let mut aspect = c["aspect"].as_str().unwrap_or("first image").to_string();
        egui::Grid::new("comp").num_columns(2).show(ui, |ui| {
            ui.label("Frame rate");
            if ui.add(egui::DragValue::new(&mut fps).range(1.0..=240.0).speed(0.1)).changed() {
                actions.push(Action::Merged("comp.set".into(), json!({ "comp": cid, "fps": fps }), "comp.fps".into()));
            }
            ui.end_row();
            ui.label("Length (frames)");
            if ui.add(egui::DragValue::new(&mut frames).range(1..=1_000_000)).changed() {
                actions.push(Action::Merged("comp.set".into(), json!({ "comp": cid, "frames": frames }), "comp.frames".into()));
            }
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
        theme::heading(ui, "Final chain (on the whole comp)");
        let chain = c["finalChain"].as_array().cloned().unwrap_or_default();
        self.chain(ui, &chain, &format!("final:{}", cid.as_str().unwrap_or("")), 0, actions);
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
        // The clip's seed: the comp's, or its own (a take), which only this clip's effects follow.
        ui.horizontal(|ui| {
            let comp_seed = s.comp["seed"].as_i64().unwrap_or(0);
            let own = clip.get("seed").and_then(Value::as_i64);
            ui.label("Seed").on_hover_text("This clip's own seed (its effects' randomness); the comp seed when it has none");
            ui.monospace(format!("{}", own.unwrap_or(comp_seed)));
            if ui.button("New").on_hover_text("A new seed for this clip only (kept in its takes)").clicked() {
                actions.push(Action::Run("clip.take".into(), json!({ "clip": kid, "seed": random_seed() })));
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
                if ui.selectable_label(false, "Tracks below").clicked() {
                    actions.push(Action::Run("source.add".into(), json!({ "clip": kid, "source": { "below": true } })));
                }
            });
        }

        ui.separator();
        theme::heading(ui, if mosh { "Base mix" } else { "Fit" });
        let base = &clip["base"];
        for d in engine::basemix::base_params().iter() {
            if !mosh && !FIT_KEYS.contains(&d.key) {
                continue;
            }
            let e = param_ui(ui, d, &base[d.key], sources.len());
            push(actions, e, "base.set", json!({ "clip": kid, "key": d.key }), format!("base:{kid}:{}", d.key));
        }

        ui.separator();
        theme::heading(ui, "Effects");
        let chain = clip["chain"].as_array().cloned().unwrap_or_default();
        self.chain(ui, &chain, &kid, sources.len(), actions);
    }

    fn chain(&mut self, ui: &mut egui::Ui, chain: &[Value], target: &str, sources: usize, actions: &mut Vec<Action>) {
        for (i, fx) in chain.iter().enumerate() {
            let fid = fx["id"].as_str().unwrap_or("").to_string();
            let Some(def) = engine::effects::effect(fx["type"].as_str().unwrap_or("")) else {
                ui.label(RichText::new(format!("{} (unknown effect)", fx["type"])).color(T.warn));
                continue;
            };
            let id = ui.make_persistent_id(("fx", &fid));
            egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), id, false)
                .show_header(ui, |ui| {
                    let mut on = fx["on"].as_bool().unwrap_or(true);
                    if ui.checkbox(&mut on, "").on_hover_text("On / off").changed() {
                        actions.push(Action::Run("effect.set".into(), json!({ "effect": fid, "on": on })));
                    }
                    ui.label(RichText::new(def.label).strong().color(if on { T.text } else { T.dim }));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button("x").on_hover_text("Remove").clicked() {
                            actions.push(Action::Run("effect.remove".into(), json!({ "effect": fid })));
                        }
                        if i + 1 < chain.len() && ui.small_button("v").clicked() {
                            actions.push(Action::Run("effect.move".into(), json!({ "effect": fid, "delta": 1 })));
                        }
                        if i > 0 && ui.small_button("^").clicked() {
                            actions.push(Action::Run("effect.move".into(), json!({ "effect": fid, "delta": -1 })));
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
                    for d in &def.params {
                        let e = param_ui(ui, d, &fx["params"][d.key], sources);
                        push(actions, e, "param.set", json!({ "effect": fid, "key": d.key }), format!("param:{fid}:{}", d.key));
                    }
                });
        }
        ui.horizontal(|ui| {
            let effects = engine::effects::effects();
            if self.add_effect.is_empty() {
                self.add_effect = effects[0].kind.to_string();
            }
            let label = engine::effects::effect(&self.add_effect).map_or("", |e| e.label);
            egui::ComboBox::from_id_salt(("add", target)).selected_text(label).height(400.0).show_ui(ui, |ui| {
                for e in effects {
                    ui.selectable_value(&mut self.add_effect, e.kind.to_string(), e.label);
                }
            });
            if ui.button("Add effect").clicked() {
                actions.push(Action::Run("effect.add".into(), json!({ "target": target, "type": self.add_effect })));
            }
        });
    }
}

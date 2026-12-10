//! Changing keyboard shortcuts. Each shortcut in `DEFS` has a default key; a changed one is kept in the settings.
//! The app's code only ever looks for the defaults: before a frame, a key press bound to a shortcut is rewritten
//! as that shortcut's default key, and a default key that was given away is dropped (`Keys::apply`, from the raw
//! input hook). With nothing changed the input is not touched. While a text field has the keyboard nothing is
//! rewritten, so typing and the field's own keys work as ever.

use crate::theme::T;
use eframe::egui::{self, Event, Key, Modifiers, RichText};
use std::collections::BTreeMap;

pub struct Def {
    pub id: &'static str,
    pub group: &'static str,
    pub label: &'static str,
    pub default: &'static str,
}

const fn d(id: &'static str, group: &'static str, label: &'static str, default: &'static str) -> Def {
    Def { id, group, label, default }
}

pub const DEFS: &[Def] = &[
    d("new", "Project", "New project", "Ctrl+N"),
    d("open", "Project", "Open", "Ctrl+O"),
    d("save", "Project", "Save", "Ctrl+S"),
    d("saveAs", "Project", "Save as", "Ctrl+Shift+S"),
    d("saveVersion", "Project", "Save a new version", "Ctrl+Alt+S"),
    d("export", "Project", "Export", "Ctrl+E"),
    d("undo", "Project", "Undo", "Ctrl+Z"),
    d("redo", "Project", "Redo", "Ctrl+Shift+Z"),
    d("redo2", "Project", "Redo (second key)", "Ctrl+Y"),
    d("guide", "Project", "Quick guide", "F1"),
    d("play", "Transport", "Play / stop", "Space"),
    d("back", "Transport", "Back a frame", "Left"),
    d("forward", "Transport", "Forward a frame", "Right"),
    d("back10", "Transport", "Back 10 frames", "Shift+Left"),
    d("forward10", "Transport", "Forward 10 frames", "Shift+Right"),
    d("start", "Transport", "To the start", "Home"),
    d("end", "Transport", "To the end", "End"),
    d("shuttleBack", "Transport", "Play backwards / faster", "J"),
    d("shuttleStop", "Transport", "Stop", "K"),
    d("shuttleOn", "Transport", "Play forwards / faster", "L"),
    d("prevEdit", "Transport", "Previous edit point", "Up"),
    d("nextEdit", "Transport", "Next edit point", "Down"),
    d("loopIn", "Transport", "Loop start at the playhead", "I"),
    d("loopOut", "Transport", "Loop end at the playhead", "O"),
    d("marker", "Transport", "Add a marker", "M"),
    d("before", "Monitor", "Before / after", "Backslash"),
    d("alone", "Monitor", "The monitor alone", "Backtick"),
    d("variations", "Look", "Variations", "V"),
    d("resample", "Look", "Resample this frame", "S"),
    d("consolidate", "Look", "Consolidate", "Ctrl+J"),
    d("seed", "Look", "New seed", "R"),
    d("take", "Look", "Next take", "Shift+R"),
    d("rollEffects", "Look", "Roll effects", "X"),
    d("rollLook", "Look", "Roll look", "Shift+X"),
    d("ab", "Look", "A/B", "Q"),
    d("toolSelect", "Timeline", "Selection tool", "A"),
    d("toolTrim", "Timeline", "Trim tool", "T"),
    d("toolBlade", "Timeline", "Blade tool", "B"),
    d("toolPencil", "Timeline", "Pencil tool", "P"),
    d("snap", "Timeline", "Next snap setting", "N"),
    d("fit", "Timeline", "Zoom to fit", "Shift+Z"),
    d("selectAll", "Timeline", "Select all", "Ctrl+A"),
    d("selectOn", "Timeline", "Select from the playhead on", "Y"),
    d("selectOnAll", "Timeline", "Select from the playhead on, every track", "Alt+Y"),
    d("delete", "Timeline", "Delete", "Delete"),
    d("rippleDelete", "Timeline", "Ripple delete", "Shift+Delete"),
    d("split", "Timeline", "Split at the playhead", "Ctrl+B"),
    d("split2", "Timeline", "Split (second key)", "Ctrl+K"),
    d("duplicate", "Timeline", "Duplicate", "Ctrl+D"),
    d("disable", "Timeline", "Disable / enable clips", "D"),
    d("nudgeBack", "Timeline", "Nudge back a frame", "Comma"),
    d("nudgeOn", "Timeline", "Nudge on a frame", "Period"),
    d("nudgeBack5", "Timeline", "Nudge back 5 frames", "Shift+Comma"),
    d("nudgeOn5", "Timeline", "Nudge on 5 frames", "Shift+Period"),
    d("group", "Timeline", "Group tracks / combine clips", "Ctrl+G"),
    d("link", "Timeline", "Link / unlink picture and sound", "Ctrl+L"),
    d("transition", "Timeline", "Dissolve on the cut", "Ctrl+T"),
    d("insert", "Timeline", "Insert the bin item", "F9"),
    d("overwrite", "Timeline", "Overwrite with the bin item", "F10"),
    d("replace", "Timeline", "Replace with the bin item", "F11"),
    d("onTop", "Timeline", "Bin item on top", "F12"),
    d("append", "Timeline", "Append the bin item", "Shift+F12"),
];

/// A key with the modifiers held.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Combo {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    pub key: Key,
}

impl Combo {
    pub fn of(m: Modifiers, key: Key) -> Combo {
        Combo { ctrl: m.ctrl || m.command || m.mac_cmd, shift: m.shift, alt: m.alt, key }
    }

    /// "Ctrl+Shift+S": modifiers in that order, then egui's name of the key.
    pub fn parse(s: &str) -> Option<Combo> {
        let mut c = Combo { ctrl: false, shift: false, alt: false, key: Key::Space };
        let mut key = None;
        for part in s.split('+').map(str::trim) {
            match part {
                "Ctrl" => c.ctrl = true,
                "Shift" => c.shift = true,
                "Alt" => c.alt = true,
                k => key = Some(Key::from_name(k)?),
            }
        }
        c.key = key?;
        Some(c)
    }

    pub fn name(self) -> String {
        format!("{}{}{}{}", if self.ctrl { "Ctrl+" } else { "" }, if self.shift { "Shift+" } else { "" }, if self.alt { "Alt+" } else { "" }, self.key.name())
    }

    fn mods(self) -> Modifiers {
        Modifiers { alt: self.alt, ctrl: self.ctrl, shift: self.shift, mac_cmd: false, command: self.ctrl }
    }
}

#[derive(Debug, PartialEq)]
enum To {
    Pass,
    Drop,
    Key(Combo),
}

#[derive(Default)]
pub struct Keys {
    /// Changed shortcuts: id → key ("" for none).
    pub over: BTreeMap<String, String>,
    /// The shortcut waiting for its new key.
    pub capturing: Option<String>,
    /// The window is open.
    pub open: bool,
    /// What the last change did, for the window.
    note: String,
    /// The modifiers really held, and whether they must be put back after a rewritten press.
    real: Modifiers,
    restore: bool,
    /// The key just taken for a shortcut: its release reaches nothing either.
    taken: Option<Key>,
}

impl Keys {
    pub fn with(over: BTreeMap<String, String>) -> Keys {
        Keys { over, ..Default::default() }
    }

    /// A shortcut's key now (None: it has none).
    pub fn binding(&self, def: &Def) -> Option<Combo> {
        match self.over.get(def.id) {
            Some(k) => Combo::parse(k),
            None => Combo::parse(def.default),
        }
    }

    fn translate(&self, c: Combo) -> To {
        if let Some(def) = DEFS.iter().find(|d| self.binding(d) == Some(c)) {
            let own = Combo::parse(def.default);
            return if own == Some(c) { To::Pass } else { own.map_or(To::Pass, To::Key) };
        }
        // Some shortcut's default, given away: it does nothing now.
        if DEFS.iter().any(|d| Combo::parse(d.default) == Some(c)) { To::Drop } else { To::Pass }
    }

    /// Give shortcut `id` the key `c` (None: no key). Another shortcut on that key loses it.
    pub fn bind(&mut self, id: &str, c: Option<Combo>) -> Result<(), String> {
        let def = DEFS.iter().find(|d| d.id == id).ok_or_else(|| format!("No shortcut {id}."))?;
        self.note.clear();
        if let Some(c) = c {
            for other in DEFS.iter().filter(|o| o.id != id) {
                if self.binding(other) == Some(c) {
                    self.over.insert(other.id.to_string(), String::new());
                    self.note = format!("{} was on {}: it has no key now.", other.label, c.name());
                }
            }
        }
        match c {
            Some(c) if Combo::parse(def.default) == Some(c) => {
                self.over.remove(id);
            }
            Some(c) => {
                self.over.insert(id.to_string(), c.name());
            }
            None => {
                self.over.insert(id.to_string(), String::new());
            }
        }
        Ok(())
    }

    /// Back to a shortcut's own key (taking it from whichever shortcut was given it).
    pub fn reset(&mut self, id: &str) -> Result<(), String> {
        let def = DEFS.iter().find(|d| d.id == id).ok_or_else(|| format!("No shortcut {id}."))?;
        self.bind(id, Combo::parse(def.default))
    }

    /// Rewrite this frame's key events (see the module's note). `typing`: a text field has the keyboard.
    /// True when another frame is needed (to put the modifiers back).
    pub fn apply(&mut self, raw: &mut egui::RawInput, typing: bool) -> bool {
        if self.over.is_empty() && self.capturing.is_none() && !self.restore {
            // Nothing to rewrite: only follow the modifiers held.
            for e in &raw.events {
                if let Event::ModifiersChanged(m) = e {
                    self.real = *m;
                }
            }
            return false;
        }
        let mut out = Vec::with_capacity(raw.events.len() + 2);
        if std::mem::take(&mut self.restore) {
            out.push(Event::ModifiersChanged(self.real));
        }
        let mut forced = None;
        for e in raw.events.drain(..) {
            match e {
                Event::ModifiersChanged(m) => {
                    self.real = m;
                    out.push(e);
                }
                Event::Key { key, pressed, repeat, modifiers, .. } => {
                    // The modifiers held count as well as the event's own (a scripted key carries none).
                    let c = Combo::of(modifiers | self.real, key);
                    if let Some(id) = self.capturing.clone() {
                        if pressed && !repeat {
                            self.capturing = None;
                            self.taken = Some(key);
                            if key != Key::Escape {
                                let _ = self.bind(&id, Some(c));
                            }
                        }
                        continue;
                    }
                    if self.taken == Some(key) {
                        if !pressed {
                            self.taken = None;
                        }
                        continue;
                    }
                    if typing {
                        out.push(e);
                        continue;
                    }
                    match self.translate(c) {
                        To::Pass => out.push(e),
                        To::Drop => {}
                        To::Key(t) => {
                            out.push(Event::Key { key: t.key, physical_key: None, pressed, repeat, modifiers: t.mods() });
                            if pressed {
                                forced = Some(t.mods());
                            }
                        }
                    }
                }
                e => out.push(e),
            }
        }
        // The app reads the modifiers held as well as the key: for this frame they are the default's.
        if let Some(m) = forced {
            out.push(Event::ModifiersChanged(m));
            self.restore = true;
        }
        raw.events = out;
        self.restore
    }

    /// Every shortcut's key, for the control API: {id: key | null}.
    pub fn listed(&self) -> serde_json::Value {
        serde_json::Value::Object(DEFS.iter().map(|d| (d.id.to_string(), self.binding(d).map_or(serde_json::Value::Null, |c| c.name().into()))).collect())
    }

    /// Help > Change shortcuts.
    pub fn window(&mut self, ctx: &egui::Context) {
        if !self.open {
            self.capturing = None;
            return;
        }
        let mut open = true;
        egui::Window::new("Change shortcuts").open(&mut open).collapsible(false).default_width(470.0).show(ctx, |ui| {
            ui.label(RichText::new("Click a key, then press the new one (Esc leaves it). A key already in use moves here, and the shortcut it came from has none. Mouse moves and the keys inside text fields stay as they are.").small().color(T.dim));
            if !self.note.is_empty() {
                ui.label(RichText::new(&self.note).small().color(T.warn));
            }
            ui.horizontal(|ui| {
                if ui.add_enabled(!self.over.is_empty(), egui::Button::new("Reset all")).clicked() {
                    self.over.clear();
                    self.note.clear();
                }
                ui.label(RichText::new(format!("{} changed", self.over.len())).small().color(T.dim));
            });
            egui::ScrollArea::vertical().max_height(480.0).show(ui, |ui| {
                let mut group = "";
                for def in DEFS {
                    if def.group != group {
                        group = def.group;
                        ui.add_space(4.0);
                        ui.label(RichText::new(group).strong());
                    }
                    ui.horizontal(|ui| {
                        let waiting = self.capturing.as_deref() == Some(def.id);
                        let changed = self.over.contains_key(def.id);
                        let text = if waiting { "press a key…".to_string() } else { self.binding(def).map_or("none".to_string(), |c| c.name()) };
                        let text = RichText::new(text).monospace();
                        if ui.add_sized([150.0, 18.0], egui::Button::new(if changed { text.color(T.accent) } else { text }).selected(waiting)).clicked() {
                            self.capturing = if waiting { None } else { Some(def.id.to_string()) };
                        }
                        ui.label(def.label);
                        if changed {
                            if ui.small_button("reset").on_hover_text(format!("Back to {}", def.default)).clicked() {
                                let _ = self.reset(def.id);
                            }
                        } else if self.binding(def).is_some() && ui.small_button("none").on_hover_text("Take its key away").clicked() {
                            let _ = self.bind(def.id, None);
                        }
                    });
                }
            });
        });
        self.open = open;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(s: &str) -> Combo {
        Combo::parse(s).unwrap()
    }

    #[test]
    fn every_default_is_a_key_of_its_own() {
        for (i, a) in DEFS.iter().enumerate() {
            let ca = Combo::parse(a.default).unwrap_or_else(|| panic!("{}: {}", a.id, a.default));
            assert_eq!(ca.name(), a.default, "{}", a.id);
            for b in &DEFS[i + 1..] {
                assert!(a.id != b.id && Combo::parse(b.default) != Some(ca), "{} and {}", a.id, b.id);
            }
        }
    }

    #[test]
    fn a_changed_key_is_rewritten_and_the_old_one_dropped() {
        let mut k = Keys::default();
        assert_eq!(k.translate(c("Ctrl+B")), To::Pass);
        k.bind("split", Some(c("C"))).unwrap();
        assert_eq!(k.translate(c("C")), To::Key(c("Ctrl+B")));
        assert_eq!(k.translate(c("Ctrl+B")), To::Drop);
        // A key nothing uses passes; another shortcut's key is untouched.
        assert_eq!(k.translate(c("Ctrl+Shift+C")), To::Pass);
        assert_eq!(k.translate(c("Ctrl+K")), To::Pass);
        // Taking another shortcut's key leaves that one with none; its default then does nothing.
        k.bind("split", Some(c("M"))).unwrap();
        assert_eq!(k.translate(c("M")), To::Key(c("Ctrl+B")));
        assert_eq!(k.binding(DEFS.iter().find(|d| d.id == "marker").unwrap()), None);
        assert_eq!(k.translate(c("C")), To::Pass);
        // Resetting split gives M back to nothing: marker stays without a key until it is reset too.
        k.reset("split").unwrap();
        assert_eq!(k.translate(c("Ctrl+B")), To::Pass);
        assert_eq!(k.translate(c("M")), To::Drop);
        k.reset("marker").unwrap();
        assert!(k.over.is_empty());
        // Two shortcuts swapped.
        k.bind("loopIn", Some(c("O"))).unwrap();
        k.bind("loopOut", Some(c("I"))).unwrap();
        assert_eq!((k.translate(c("O")), k.translate(c("I"))), (To::Key(c("I")), To::Key(c("O"))));
        assert!(k.bind("nope", None).is_err());
    }

    #[test]
    fn events_are_rewritten_with_their_modifiers() {
        let key = |k: &str, pressed| {
            let k = c(k);
            Event::Key { key: k.key, physical_key: None, pressed, repeat: false, modifiers: k.mods() }
        };
        let mut k = Keys::default();
        let mut raw = egui::RawInput { events: vec![key("C", true)], ..Default::default() };
        assert!(!k.apply(&mut raw, false));
        assert_eq!(raw.events, [key("C", true)]);
        k.bind("split", Some(c("C"))).unwrap();
        raw.events = vec![key("C", true), key("C", false), key("Ctrl+B", true)];
        assert!(k.apply(&mut raw, false));
        assert_eq!(raw.events, [key("Ctrl+B", true), key("Ctrl+B", false), Event::ModifiersChanged(c("Ctrl+B").mods())]);
        // The next frame starts with the modifiers really held.
        raw.events = vec![];
        assert!(!k.apply(&mut raw, false));
        assert_eq!(raw.events, [Event::ModifiersChanged(Modifiers::NONE)]);
        // A key event without modifiers of its own takes the ones held.
        k.bind("before", Some(c("Ctrl+H"))).unwrap();
        raw.events = vec![Event::ModifiersChanged(c("Ctrl+H").mods()), key("H", true)];
        assert!(k.apply(&mut raw, false));
        assert_eq!(raw.events, [Event::ModifiersChanged(c("Ctrl+H").mods()), key("Backslash", true), Event::ModifiersChanged(Modifiers::NONE)]);
        raw.events = vec![Event::ModifiersChanged(Modifiers::NONE)];
        k.apply(&mut raw, false);
        k.reset("before").unwrap();
        // Typing: nothing is rewritten.
        raw.events = vec![key("C", true)];
        k.apply(&mut raw, true);
        assert_eq!(raw.events, [key("C", true)]);
        // Capturing: the next press is the shortcut's key and reaches nothing; Esc leaves it.
        k.capturing = Some("play".into());
        raw.events = vec![key("Shift+P", true), key("Shift+P", false)];
        k.apply(&mut raw, false);
        assert!(raw.events.is_empty());
        assert_eq!(k.over["play"], "Shift+P");
        k.capturing = Some("play".into());
        raw.events = vec![key("Escape", true)];
        k.apply(&mut raw, false);
        assert_eq!((k.capturing.clone(), k.over["play"].as_str()), (None, "Shift+P"));
    }
}

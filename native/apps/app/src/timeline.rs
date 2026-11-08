//! The timeline: a ruler (with markers), picture tracks (top first, as they composite last), audio tracks and
//! automation lanes. Click a clip to select it, drag it to move it (to another track of the same kind too), drag an
//! edge to trim it; click or drag the ruler (or empty space) to scrub. Wheel or middle-drag scrolls, Ctrl+wheel
//! zooms. S splits at the playhead, Delete removes, Shift+Delete ripple-deletes, Ctrl+D duplicates; right-click a
//! clip for the rest. The lane holding the selected curve clip opens up as its curve editor: click to add a point,
//! drag one to move it, right-click or double-click it to delete it; drag the clip by its top strip.

use crate::theme::T;
use crate::{Action, Snap};
use commands::timing::{self, SnapMode};
use eframe::egui::{self, Color32, Key, Pos2, Rect, Sense, Stroke, StrokeKind, pos2, vec2};
use serde_json::{Value, json};

/// What clip moves and trims snap to (the Electron app's snap setting; beats by default, N cycles).
#[derive(Clone, Copy, PartialEq)]
pub struct Snapping(pub SnapMode);

impl Default for Snapping {
    fn default() -> Self {
        Snapping(SnapMode::Beats)
    }
}

const SNAPS: [(SnapMode, &str); 4] = [(SnapMode::Off, "off"), (SnapMode::Frames, "frames"), (SnapMode::Beats, "beats"), (SnapMode::Bars, "bars")];

impl Snapping {
    pub fn name(self) -> &'static str {
        SNAPS.iter().find(|(m, _)| *m == self.0).map_or("off", |x| x.1)
    }
    pub fn next(self) -> Snapping {
        let i = SNAPS.iter().position(|(m, _)| *m == self.0).unwrap_or(0);
        Snapping(SNAPS[(i + 1) % SNAPS.len()].0)
    }
}

/// Where a moved or trimmed clip lands: snapped (`snap(frame, the clip's own id)`). A move snaps whichever edge
/// lands nearer a target.
fn placed(d: &Drag, snap: &dyn Fn(f64, &str) -> f64) -> (f64, f64) {
    let delta = d.now - d.grab;
    match d.kind {
        DragKind::Move => {
            let raw = (d.start + delta).max(0.0);
            let a = snap(raw, &d.clip);
            let b = snap(raw + d.length, &d.clip) - d.length;
            ((if (a - raw).abs() <= (b - raw).abs() { a } else { b }).max(0.0), d.length)
        }
        DragKind::TrimStart => {
            let ns = snap(d.start + delta, &d.clip).clamp(0.0, d.start + d.length - 1.0);
            (ns, d.start + d.length - ns)
        }
        DragKind::TrimEnd => {
            let ne = snap(d.start + d.length + delta, &d.clip).max(d.start + 1.0);
            (d.start, ne - d.start)
        }
        _ => (d.start, d.length),
    }
}

const HEADER: f32 = 150.0;
const RULER: f32 = 22.0;
const EDGE: f32 = 8.0;
/// The top strip of an open curve clip, which moves it.
const STRIP: f32 = 14.0;
/// Pick radius of a curve point.
const POINT: f32 = 6.0;

/// What kind of row a clip sits in.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Lane {
    Picture,
    Sound,
    Auto,
}

impl Lane {
    fn key(self) -> &'static str {
        match self {
            Lane::Picture => "tracks",
            Lane::Sound => "audio",
            Lane::Auto => "automation",
        }
    }
    fn cmd(self, what: &str) -> String {
        match (self, what) {
            (Lane::Picture, w) => format!("clip.{w}"),
            (Lane::Sound, "move") => "audio.moveClip".into(),
            (Lane::Sound, "trim") => "audio.trimClip".into(),
            (Lane::Sound, "split") => "audio.splitClip".into(),
            (Lane::Sound, _) => "audio.removeClip".into(),
            (Lane::Auto, "move") => "auto.moveClip".into(),
            (Lane::Auto, "trim") => "auto.trimClip".into(),
            (Lane::Auto, "split") => "auto.splitClip".into(),
            (Lane::Auto, _) => "auto.removeClip".into(),
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum DragKind {
    Move,
    TrimStart,
    TrimEnd,
    Scrub,
    /// The loop region on the ruler: its in, its out, or the whole band.
    LoopIn,
    LoopOut,
    LoopMove,
    /// A curve point: its index in the pattern.
    Point(usize),
}

struct Drag {
    kind: DragKind,
    clip: String,
    lane: Lane,
    start: f64,
    length: f64,
    track: usize,
    grab: f64,
    now: f64,
    to_track: usize,
    /// A point drag works on its own copy of the curve.
    points: Vec<Value>,
}

#[derive(Default)]
pub struct View {
    /// Pixels per frame (0: fit the comp).
    ppf: f32,
    /// First frame shown.
    scroll: f64,
    /// Rows scrolled off the top, in pixels, and how far they can go.
    vscroll: f32,
    overflow: f32,
    /// The selection the view last brought into sight.
    seen: Option<String>,
    drag: Option<Drag>,
    menu: Option<(String, Lane)>,
    /// The mixer shows in place of the lanes.
    pub mixer: bool,
    /// Tap-tempo times, and whether a tempo detection is running.
    pub taps: Vec<f64>,
    pub detecting: bool,
    pub snap: Snapping,
    /// The loop region (in, out exclusive), as the Electron app keeps it: in the session, not the project.
    pub loop_range: Option<(f64, f64)>,
    /// The comp length and lane width the view was fitted to, while it stays fitted (no zoom since): a change
    /// refits it.
    fitted: Option<(f64, f32)>,
}

impl View {
    /// Set the loop's in or out at the playhead (player.ts setLoop): In keeps the out (at least a frame later), Out
    /// keeps the in (at most at the playhead).
    pub fn set_loop(&mut self, s: &Snap, edge: &str) {
        let (a, b) = s.play_range();
        let f = s.frame.round();
        self.loop_range = match edge {
            "in" => Some((f, b.max(f + 1.0))),
            "out" => Some((a.min(f), f + 1.0)),
            _ => None,
        };
    }
}

/// A clip as drawn: where, and what.
struct Hit {
    rect: Rect,
    id: String,
    lane: Lane,
    track: usize,
    start: f64,
    length: f64,
}

fn clips(t: &Value) -> Vec<Value> {
    t["clips"].as_array().cloned().unwrap_or_default()
}

fn label(s: &Snap, k: &Value, lane: Lane) -> String {
    if lane == Lane::Auto {
        let what = if k["kind"] == "audio" { format!("follows {}", k["audio"]["feature"].as_str().unwrap_or("audio")) } else { "curve".into() };
        return format!("{what} > {}", crate::rack::target_label(s, &k["target"]));
    }
    let mid = if lane == Lane::Sound { k["media"].as_str() } else { k["sources"].get(0).and_then(|x| x["media"].as_str()) };
    if let Some(n) = mid.and_then(|m| s.media(m)).and_then(|m| m["name"].as_str()) {
        return n.to_string();
    }
    if lane == Lane::Picture && k["sources"].get(0).is_some_and(|x| x.get("comp").is_some()) {
        return "Comp".into();
    }
    if lane == Lane::Picture && k["sources"].as_array().is_none_or(|a| a.is_empty()) {
        return "(no source)".into();
    }
    "Tracks below".into()
}

/// Which kind of lane clip `id` is in.
pub fn lane_of(s: &Snap, id: &str) -> Lane {
    for lane in [Lane::Sound, Lane::Auto] {
        if s.comp[lane.key()].as_array().into_iter().flatten().any(|t| clips(t).iter().any(|k| k["id"] == id)) {
            return lane;
        }
    }
    Lane::Picture
}

/// A curve clip's pattern points, length and where its first cycle starts on the comp (its start less its offset).
fn curve(s: &Snap, k: &Value) -> Option<(Vec<Value>, f64, f64)> {
    let pat = &s.project["patterns"][k["pattern"].as_str()?];
    let pts = pat["points"].as_array()?.clone();
    let len = pat["length"].as_f64().unwrap_or(1.0).max(1.0);
    Some((pts, len, k["start"].as_f64().unwrap_or(0.0) - k["offset"].as_f64().unwrap_or(0.0)))
}

/// The pattern frame a comp frame plays in a curve clip (clipPatternFrame).
fn pattern_x(k: &Value, len: f64, f: f64) -> f64 {
    let x = f - k["start"].as_f64().unwrap_or(0.0) + k["offset"].as_f64().unwrap_or(0.0);
    if k["loop"] == true { x.rem_euclid(len) } else { x }
}

impl View {
    pub fn shortcuts(&mut self, ctx: &egui::Context, s: &Snap, actions: &mut Vec<Action>) {
        let Some(sel) = s.selected.clone() else { return };
        let lane = lane_of(s, &sel);
        ctx.input(|i| {
            let split = (i.key_pressed(Key::S) && i.modifiers.is_none()) || (i.key_pressed(Key::B) && i.modifiers.command);
            if split {
                actions.push(Action::Run(lane.cmd("split"), json!({ "clip": sel, "frame": s.frame })));
            }
            if i.key_pressed(Key::Delete) || i.key_pressed(Key::Backspace) {
                if i.modifiers.shift && lane == Lane::Picture {
                    actions.push(Action::Run("clip.rippleDelete".into(), json!({ "clip": sel })));
                } else {
                    actions.push(Action::Run(lane.cmd("remove"), json!({ "clip": sel })));
                }
                actions.push(Action::Select(None));
            }
            if i.key_pressed(Key::D) && i.modifiers.command {
                match lane {
                    Lane::Picture => actions.push(Action::Run("clip.duplicate".into(), json!({ "clip": sel }))),
                    Lane::Auto => actions.push(Action::Run("auto.duplicateClip".into(), json!({ "clip": sel }))),
                    Lane::Sound => {}
                }
            }
            if i.key_pressed(Key::Escape) {
                actions.push(Action::Select(None));
            }
        });
    }

    pub fn show(&mut self, ui: &mut egui::Ui, s: &Snap, actions: &mut Vec<Action>) {
        let comp = &s.comp;
        let cid = comp["id"].clone();
        let frames = comp["frames"].as_f64().unwrap_or(1.0).max(1.0);
        let lists: Vec<(Lane, Vec<Value>)> = [Lane::Picture, Lane::Sound, Lane::Auto].into_iter().map(|l| (l, comp[l.key()].as_array().cloned().unwrap_or_default())).collect();
        let sel_lane = s.selected.as_deref().map(|x| lane_of(s, x));

        // Toolbar.
        let mut mixer = self.mixer;
        ui.horizontal(|ui| {
            if ui.selectable_label(mixer, "Mixer").on_hover_text("Show the tracks as mixer strips (blend, sends, opacity, mute, solo) in place of the lanes").clicked() {
                mixer = !mixer;
            }
            ui.separator();
            if ui.button("+ Track").clicked() {
                actions.push(Action::Run("track.add".into(), json!({ "comp": cid })));
            }
            if ui.button("+ Audio track").clicked() {
                actions.push(Action::Run("audio.addTrack".into(), json!({ "comp": cid })));
            }
            if ui.button("+ Automation lane").on_hover_text("Or right-click any slider in the rack: Automate").clicked() {
                actions.push(Action::Run("auto.addTrack".into(), json!({ "comp": cid })));
            }
            ui.separator();
            let sel = s.selected.clone();
            let lane = sel_lane.unwrap_or(Lane::Picture);
            let on = sel.is_some();
            if ui.add_enabled(on, egui::Button::new("Split (S)")).clicked() {
                actions.push(Action::Run(lane.cmd("split"), json!({ "clip": sel, "frame": s.frame })));
            }
            if ui.add_enabled(on, egui::Button::new("Delete")).clicked() {
                actions.push(Action::Run(lane.cmd("remove"), json!({ "clip": sel })));
                actions.push(Action::Select(None));
            }
            if ui.add_enabled(on && lane == Lane::Picture, egui::Button::new("Ripple delete")).clicked() {
                actions.push(Action::Run("clip.rippleDelete".into(), json!({ "clip": sel })));
                actions.push(Action::Select(None));
            }
            ui.separator();
            let mut snap = self.snap;
            egui::ComboBox::from_id_salt("snap")
                .selected_text(format!("snap {}", snap.name()))
                .width(90.0)
                .show_ui(ui, |ui| {
                    for (m, name) in SNAPS {
                        ui.selectable_value(&mut snap, Snapping(m), name);
                    }
                })
                .response
                .on_hover_text("What clip moves and trims snap to (N cycles): the beat or bar grid, and always markers, clip edges and the playhead nearby");
            self.snap = snap;
            crate::tempo::controls(ui, s, &mut self.taps, self.detecting, actions);
            ui.separator();
            if ui.button("Fit").on_hover_text("Show the whole comp").clicked() {
                self.ppf = 0.0;
                self.scroll = 0.0;
            }
            ui.label(egui::RichText::new("wheel or middle-drag: scroll · Ctrl+wheel: zoom · drag a clip edge: trim").small().color(T.dim));
        });
        self.mixer = mixer;
        if mixer {
            crate::mixer::show(ui, s, actions);
            return;
        }

        let avail = ui.available_rect_before_wrap();
        let (resp, painter) = ui.allocate_painter(avail.size(), Sense::click_and_drag());
        let area = resp.rect;
        let lane_r = Rect::from_min_max(pos2(area.left() + HEADER, area.top()), area.max);
        if self.fitted.is_some_and(|f| f != (frames, lane_r.width())) {
            self.ppf = 0.0;
        }
        if self.ppf <= 0.0 {
            self.ppf = (lane_r.width() / frames as f32).max(0.02);
            self.fitted = Some((frames, lane_r.width()));
        }
        // Wheel: scroll; Ctrl+wheel: zoom around the pointer.
        if resp.hovered() {
            let (wheel, zoom, pos) = ui.input(|i| (i.smooth_scroll_delta, i.zoom_delta(), i.pointer.hover_pos()));
            if zoom != 1.0 {
                let at = pos.map_or(s.frame, |p| self.scroll + ((p.x - lane_r.left()) / self.ppf) as f64);
                self.ppf = (self.ppf * zoom).clamp(0.02, 60.0);
                self.fitted = None;
                self.scroll = at - pos.map_or(0.0, |p| ((p.x - lane_r.left()) / self.ppf) as f64);
            } else if wheel.y != 0.0 || wheel.x != 0.0 {
                let shift = ui.input(|i| i.modifiers.shift);
                if self.overflow > 0.0 && !shift && wheel.x == 0.0 {
                    self.vscroll = (self.vscroll - wheel.y).clamp(0.0, self.overflow);
                } else {
                    self.scroll -= ((wheel.x + wheel.y) / self.ppf) as f64;
                }
            }
            self.scroll = self.scroll.clamp(0.0, (frames - (lane_r.width() / self.ppf) as f64 * 0.5).max(0.0));
        }
        // Middle-drag pans the view.
        if resp.dragged_by(egui::PointerButton::Middle) {
            self.scroll = (self.scroll - (resp.drag_delta().x / self.ppf) as f64).clamp(0.0, (frames - (lane_r.width() / self.ppf) as f64 * 0.5).max(0.0));
            self.vscroll = (self.vscroll - resp.drag_delta().y).clamp(0.0, self.overflow);
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        }
        // Keep the playhead in view while playing.
        if s.playing {
            let view = (lane_r.width() / self.ppf) as f64;
            if s.frame < self.scroll || s.frame > self.scroll + view {
                self.scroll = (s.frame - view * 0.1).max(0.0);
            }
        }
        let (ppf, scroll) = (self.ppf, self.scroll);
        let x_of = |f: f64| lane_r.left() + ((f - scroll) as f32) * ppf;
        let f_of = |x: f32| scroll + ((x - lane_r.left()) / ppf) as f64;

        painter.rect_filled(area, 0.0, T.bg);
        // Rows: picture tracks, audio tracks, automation lanes; the lane with the selected curve clip opens up.
        let body = Rect::from_min_max(pos2(area.left(), area.top() + RULER), area.max);
        let open_auto = match (sel_lane, s.selected.as_deref()) {
            (Some(Lane::Auto), Some(id)) => lists[2].1.iter().position(|t| clips(t).iter().any(|k| k["id"] == id && k["kind"] == "curve")),
            _ => None,
        };
        let rows: Vec<(Lane, usize)> = lists.iter().flat_map(|(l, ts)| (0..ts.len()).map(move |i| (*l, i))).collect();
        let base_h = (body.height() / rows.len().max(1) as f32).clamp(18.0, 40.0);
        let open_h = (base_h * 4.0).clamp(90.0, 160.0);
        let total: f32 = rows.iter().map(|(l, i)| if *l == Lane::Auto && Some(*i) == open_auto { open_h } else { base_h }).sum();
        self.overflow = (total - body.height()).max(0.0);
        self.vscroll = self.vscroll.clamp(0.0, self.overflow);
        let mut tops = vec![];
        let mut y = body.top() - self.vscroll;
        for (l, i) in &rows {
            let h = if *l == Lane::Auto && Some(*i) == open_auto { open_h } else { base_h };
            tops.push((y, h));
            y += h;
        }
        // A newly selected curve clip's lane opens: bring it into sight.
        if s.selected != self.seen {
            self.seen = s.selected.clone();
            if let Some(i) = open_auto {
                let r = rows.iter().position(|x| *x == (Lane::Auto, i)).unwrap_or(0);
                let (y, h) = tops[r];
                if y + h > body.bottom() {
                    self.vscroll = (self.vscroll + y + h - body.bottom()).min(self.overflow);
                } else if y < body.top() {
                    self.vscroll = (self.vscroll - (body.top() - y)).max(0.0);
                }
                ui.ctx().request_repaint();
            }
        }
        // Rows draw under the ruler, never over it.
        let ruler_painter = painter.clone();
        let painter = painter.with_clip_rect(body);
        let row_index = |lane: Lane, i: usize| rows.iter().position(|r| *r == (lane, i)).unwrap_or(0);
        let row_rect = |r: usize| {
            let (y, h) = tops.get(r).copied().unwrap_or((body.top(), base_h));
            Rect::from_min_size(pos2(body.left(), y), vec2(body.width(), h - 2.0))
        };

        // The ruler: frame ticks, seconds, markers.
        let ruler = Rect::from_min_max(pos2(lane_r.left(), area.top()), pos2(lane_r.right(), area.top() + RULER));
        ruler_painter.rect_filled(ruler, 0.0, T.raised);
        let fps = comp["fps"].as_f64().unwrap_or(30.0);
        let every = [1.0, 2.0, 5.0, 10.0, 15.0, 30.0, 60.0, 120.0, 300.0, 600.0, 1800.0, 3600.0].into_iter().find(|n| *n as f32 * ppf >= 60.0).unwrap_or(7200.0);
        let mut f = (scroll / every).floor() * every;
        while x_of(f) < lane_r.right() {
            if f >= 0.0 && f <= frames {
                let x = x_of(f);
                ruler_painter.line_segment([pos2(x, ruler.bottom() - 6.0), pos2(x, ruler.bottom())], Stroke::new(1.0, T.dim));
                let secs = f / fps;
                let text = if every >= fps { format!("{:.0}:{:02.0}", (secs / 60.0).floor(), secs % 60.0) } else { format!("{f:.0}") };
                ruler_painter.text(pos2(x + 3.0, ruler.top() + 2.0), egui::Align2::LEFT_TOP, text, egui::FontId::proportional(10.0), T.dim);
            }
            f += every;
        }
        // The loop region: a band along the top of the ruler, and the lanes outside it dimmed.
        if let Some((a, b)) = self.loop_range {
            let (xa, xb) = (x_of(a).max(lane_r.left()), x_of(b).min(lane_r.right()));
            if xb > xa {
                ruler_painter.rect_filled(Rect::from_min_max(pos2(xa, ruler.top()), pos2(xb, ruler.top() + 6.0)), 0.0, T.playhead.gamma_multiply(0.7));
            }
            for (l, r) in [(lane_r.left(), x_of(a)), (x_of(b), lane_r.right())] {
                let (l, r) = (l.max(lane_r.left()), r.min(lane_r.right()));
                if r > l {
                    painter.rect_filled(Rect::from_min_max(pos2(l, body.top()), pos2(r, body.bottom())), 0.0, Color32::from_black_alpha(50));
                }
            }
        }
        // The beat grid: beats when they're at least 14 px apart, else bars; bar lines stronger, numbered.
        let tempo = &s.project["tempo"];
        let fpb = timing::frames_per_beat(tempo, fps);
        let per_bar = tempo["beatsPerBar"].as_f64().unwrap_or(4.0).max(1.0);
        let bar_px = (fpb * per_bar) as f32 * ppf;
        let beats = fpb as f32 * ppf >= 14.0;
        let view_to = (f_of(lane_r.right()) + 1.0).min(frames + 1.0);
        let grid = if bar_px >= 6.0 { timing::grid_lines(tempo, fps, scroll.max(0.0), view_to, !beats) } else { vec![] };
        let is_bar = |b: f64| (b / per_bar - (b / per_bar).round()).abs() < 1e-6;
        for (gf, b) in &grid {
            let x = x_of(*gf);
            let bar = is_bar(*b);
            let top = ruler.top() + if bar { 10.0 } else { 15.0 };
            ruler_painter.line_segment([pos2(x, top), pos2(x, ruler.bottom())], Stroke::new(1.0, if bar { T.text.gamma_multiply(0.5) } else { T.dim.gamma_multiply(0.6) }));
            let n = (b / per_bar).round() as i64;
            if bar && bar_px >= 24.0 && (bar_px >= 60.0 || n % 4 == 0) {
                ruler_painter.text(pos2(x + 2.0, ruler.bottom() - 1.0), egui::Align2::LEFT_BOTTOM, format!("{}", n + 1), egui::FontId::proportional(9.0), T.text.gamma_multiply(0.6));
            }
        }
        for m in s.project["markers"].as_array().into_iter().flatten() {
            let mf = m["frame"].as_f64().unwrap_or(0.0);
            let x = x_of(mf);
            if let Some(len) = m["length"].as_f64() {
                ruler_painter.rect_filled(Rect::from_min_max(pos2(x, ruler.top()), pos2(x_of(mf + len), ruler.top() + 4.0)), 0.0, T.accent.gamma_multiply(0.6));
            }
            ruler_painter.line_segment([pos2(x, ruler.top()), pos2(x, ruler.bottom())], Stroke::new(1.0, T.accent));
        }
        let end_x = x_of(frames);
        if end_x < lane_r.right() {
            painter.rect_filled(Rect::from_min_max(pos2(end_x, body.top()), pos2(lane_r.right(), body.bottom())), 0.0, Color32::from_black_alpha(90));
        }

        // Tracks and clips.
        let mut hits: Vec<Hit> = vec![];
        // The open curve clip: its rect (below the strip) and its points on screen (index, repetition, position).
        let mut editor: Option<(Value, Rect, Vec<(usize, Pos2)>)> = None;
        for (row, (lane, ti)) in rows.iter().enumerate() {
            let t = &lists.iter().find(|(l, _)| l == lane).unwrap().1[*ti];
            let r = row_rect(row);
            let head = Rect::from_min_size(r.min, vec2(HEADER - 4.0, r.height()));
            painter.rect_filled(head, 2.0, T.raised);
            // A picture track's header selects the track (the rack edits its insert); F freezes it.
            let frozen = *lane == Lane::Picture && t.get("frozen").is_some_and(|f| !f.is_null());
            if *lane == Lane::Picture && body.contains_rect(head) {
                let hr = ui.interact(head, egui::Id::unique(("head", row)), Sense::click());
                if hr.clicked() {
                    actions.push(Action::Select(Some(t["id"].as_str().unwrap_or("").to_string())));
                }
                if s.selected.as_deref() == t["id"].as_str() {
                    painter.rect_stroke(head, 2.0, Stroke::new(1.5, T.accent), egui::StrokeKind::Inside);
                }
            }
            painter.rect_filled(Rect::from_min_max(pos2(lane_r.left(), r.top()), pos2(lane_r.right(), r.bottom())), 0.0, T.panel);
            let name_color = match lane {
                Lane::Picture => T.text,
                Lane::Sound => T.sound.gamma_multiply(1.6),
                Lane::Auto => T.accent,
            };
            painter.with_clip_rect(head.shrink(2.0)).text(pos2(head.left() + 6.0, head.top() + base_h.min(r.height()) / 2.0), egui::Align2::LEFT_CENTER, t["name"].as_str().unwrap_or(""), egui::FontId::proportional(12.0), name_color);
            // Mute, solo, lock toggles.
            let tid = t["id"].clone();
            let toggles: &[(&str, &str)] = match lane {
                Lane::Picture => &[("M", "mute"), ("S", "solo"), ("L", "locked")],
                Lane::Sound => &[("M", "mute"), ("S", "solo")],
                Lane::Auto => &[("M", "mute")],
            };
            for (j, (txt, key)) in toggles.iter().enumerate() {
                let br = Rect::from_min_size(pos2(head.right() - 18.0 * (toggles.len() - j) as f32 - 2.0, head.top() + base_h.min(r.height()) / 2.0 - 8.0), vec2(16.0, 16.0));
                let on = t[*key] == true;
                if !body.contains_rect(br) {
                    continue;
                }
                let b = ui.interact(br, egui::Id::unique(("tog", row, j)), Sense::click());
                painter.rect_filled(br, 2.0, if on { T.accent } else { T.bg });
                painter.text(br.center(), egui::Align2::CENTER_CENTER, *txt, egui::FontId::proportional(10.0), if on { Color32::BLACK } else { T.dim });
                if b.clicked() {
                    let cmd = match lane {
                        Lane::Picture => "track.set",
                        Lane::Sound => "audio.setTrack",
                        Lane::Auto => "auto.setTrack",
                    };
                    actions.push(Action::Run(cmd.into(), json!({ "track": tid, *key: !on })));
                }
            }
            if *lane == Lane::Picture && t["return"] != true {
                let fr = Rect::from_min_size(pos2(head.right() - 18.0 * (toggles.len() + 1) as f32 - 2.0, head.top() + base_h.min(r.height()) / 2.0 - 8.0), vec2(16.0, 16.0));
                if body.contains_rect(fr) {
                    let tid = t["id"].as_str().unwrap_or("").to_string();
                    let stale = frozen && commands::freeze::freeze_stale(&s.project, &tid).unwrap_or(false);
                    let b = ui.interact(fr, egui::Id::unique(("frz", row)), Sense::click()).on_hover_text(crate::mixer::freeze_tip(frozen, stale));
                    painter.rect_filled(fr, 2.0, if stale { T.warn } else if frozen { T.accent } else { T.bg });
                    painter.text(fr.center(), egui::Align2::CENTER_CENTER, "F", egui::FontId::proportional(10.0), if frozen { Color32::BLACK } else { T.dim });
                    if b.clicked() {
                        actions.push(Action::Freeze(tid.clone()));
                    }
                    if b.secondary_clicked() {
                        actions.push(Action::Flatten(tid));
                    }
                }
            }
            if *lane == Lane::Auto {
                let rm = Rect::from_min_size(pos2(head.right() - 18.0 * (toggles.len() + 1) as f32 - 2.0, head.top() + base_h.min(r.height()) / 2.0 - 8.0), vec2(16.0, 16.0));
                if body.contains_rect(rm) && ui.interact(rm, egui::Id::unique(("rmlane", row)), Sense::click()).clicked() {
                    actions.push(Action::Run("auto.removeTrack".into(), json!({ "track": tid })));
                }
                painter.text(rm.center(), egui::Align2::CENTER_CENTER, "x", egui::FontId::proportional(10.0), T.dim);
            }
            for k in clips(t) {
                let (start, length) = (k["start"].as_f64().unwrap_or(0.0), k["length"].as_f64().unwrap_or(1.0));
                let cr = Rect::from_min_max(pos2(x_of(start).max(lane_r.left()), r.top() + 1.0), pos2(x_of(start + length).min(lane_r.right()), r.bottom() - 1.0));
                let id = k["id"].as_str().unwrap_or("").to_string();
                let selected = s.selected.as_deref() == Some(id.as_str());
                let dragging = self.drag.as_ref().is_some_and(|d| d.clip == id && matches!(d.kind, DragKind::Move | DragKind::TrimStart | DragKind::TrimEnd));
                if cr.width() > 0.0 {
                    let fill = match lane {
                        Lane::Sound => T.sound,
                        Lane::Auto if k["kind"] == "audio" => T.warn.gamma_multiply(0.55),
                        Lane::Auto => T.accent.gamma_multiply(0.35),
                        _ if k["kind"] == "mosh" => T.mosh,
                        _ => T.clip,
                    };
                    // Disabled clips, and the clips of a frozen track (its video plays instead), are dimmed.
                    let fill = if k["disabled"] == true || frozen { fill.gamma_multiply(0.35) } else { fill };
                    painter.rect_filled(cr, 3.0, if dragging { fill.gamma_multiply(0.4) } else { fill });
                    if selected {
                        painter.rect_stroke(cr, 3.0, Stroke::new(1.5, T.selected), StrokeKind::Inside);
                    }
                    // A curve clip draws its curve.
                    if *lane == Lane::Auto && k["kind"] == "curve" {
                        if let Some((pts, len, _)) = curve(s, &k) {
                            let pts = match &self.drag {
                                Some(d) if d.clip == id && matches!(d.kind, DragKind::Point(_)) => d.points.clone(),
                                _ => pts,
                            };
                            let open = selected && r.height() > base_h;
                            let area_r = if open { Rect::from_min_max(pos2(cr.left(), cr.top() + STRIP), cr.max - vec2(0.0, 3.0)) } else { cr.shrink2(vec2(0.0, 3.0)) };
                            let mut line = vec![];
                            let mut x = cr.left();
                            while x <= cr.right() {
                                let v = commands::pattern_value(&pts, pattern_x(&k, len, f_of(x)));
                                line.push(pos2(x, area_r.bottom() - v as f32 * area_r.height()));
                                x += 2.0;
                            }
                            painter.with_clip_rect(cr).add(egui::Shape::line(line, Stroke::new(1.5, T.text)));
                            if open {
                                painter.rect_filled(Rect::from_min_max(cr.min, pos2(cr.right(), cr.top() + STRIP)), 3.0, Color32::from_black_alpha(70));
                                // The points, in every cycle that shows.
                                let (_, _, first) = curve(s, &k).unwrap();
                                let cycles = if k["loop"] == true { ((start + length - first) / len).ceil().max(1.0) as i64 } else { 1 };
                                let mut shown = vec![];
                                for c in 0..cycles {
                                    for (i, p) in pts.iter().enumerate() {
                                        let f = first + c as f64 * len + p["t"].as_f64().unwrap_or(0.0);
                                        if f < start - 0.5 || f > start + length + 0.5 {
                                            continue;
                                        }
                                        let pos = pos2(x_of(f), area_r.bottom() - p["v"].as_f64().unwrap_or(0.0) as f32 * area_r.height());
                                        let held = self.drag.as_ref().is_some_and(|d| d.kind == DragKind::Point(i));
                                        painter.with_clip_rect(cr).circle_filled(pos, if held { 5.0 } else { 4.0 }, if p["shape"] == "hold" { T.warn } else { T.selected });
                                        shown.push((i, pos));
                                    }
                                }
                                editor = Some((k.clone(), area_r, shown));
                            }
                        }
                    }
                    let mut text = label(s, &k, *lane);
                    if k.get("link").is_some_and(|l| l.is_string()) {
                        text = format!("[link] {text}");
                    }
                    if k.get("transition").is_some_and(|t| t.is_object()) {
                        text = format!("{text}  > {}", k["transition"]["type"].as_str().unwrap_or(""));
                    }
                    painter.with_clip_rect(cr.shrink(2.0)).text(pos2(cr.left() + 5.0, cr.top() + base_h.min(cr.height()) / 2.0), egui::Align2::LEFT_CENTER, text, egui::FontId::proportional(11.0), T.text);
                }
                hits.push(Hit { rect: cr.intersect(body), id, lane: *lane, track: *ti, start, length });
            }
        }

        // The grid over the lanes, faintly.
        for (gf, b) in &grid {
            let x = x_of(*gf);
            if x > lane_r.left() {
                painter.line_segment([pos2(x, body.top()), pos2(x, body.bottom())], Stroke::new(1.0, Color32::from_white_alpha(if is_bar(*b) { 22 } else { 9 })));
            }
        }

        // Snapping: the grid in beat or bar mode; markers, other clips' edges, the playhead, 0 and the end within 8 px.
        let markers: Vec<f64> = s.project["markers"].as_array().into_iter().flatten().filter_map(|m| m["frame"].as_f64()).collect();
        let edges: Vec<(String, f64)> = lists
            .iter()
            .filter(|(l, _)| *l != Lane::Auto)
            .flat_map(|(_, ts)| ts.iter().flat_map(clips))
            .flat_map(|k| {
                let (st, len) = (k["start"].as_f64().unwrap_or(0.0), k["length"].as_f64().unwrap_or(0.0));
                let id = k["id"].as_str().unwrap_or("").to_string();
                [(id.clone(), st), (id, st + len)]
            })
            .collect();
        let mode = self.snap.0;
        let snap_to = |f: f64, ignore: &str| -> f64 {
            let others: Vec<f64> = edges.iter().filter(|(id, _)| id != ignore).map(|e| e.1).collect();
            timing::snap(f, &timing::Snap { mode, fps, frames, tempo, markers: &markers, playhead: s.frame, edges: &others, tolerance: 8.0 / ppf as f64 })
        };

        // The ghost of a clip being moved or trimmed.
        if let Some(d) = &self.drag {
            if matches!(d.kind, DragKind::Move | DragKind::TrimStart | DragKind::TrimEnd) {
                let (st, len) = placed(d, &snap_to);
                let r = row_rect(row_index(d.lane, d.to_track));
                let g = Rect::from_min_max(pos2(x_of(st), r.top() + 1.0), pos2(x_of(st + len), r.bottom() - 1.0));
                painter.rect_stroke(g, 3.0, Stroke::new(2.0, T.accent), StrokeKind::Inside);
                painter.text(g.left_top() + vec2(4.0, 2.0), egui::Align2::LEFT_TOP, format!("{st:.0} · {len:.0}"), egui::FontId::proportional(10.0), T.accent);
            }
        }

        // The playhead.
        let px = x_of(s.frame);
        if px >= lane_r.left() && px <= lane_r.right() {
            ruler_painter.line_segment([pos2(px, area.top()), pos2(px, area.bottom())], Stroke::new(1.5, T.playhead));
        }

        // Pointer: what's under it, and the cursor it gets. A clip's edges (its real ones, not where the view cuts it)
        // grab within EDGE px on either side, at most a third of a short clip each.
        let hit_at = |p: Pos2| hits.iter().find(|h| h.rect.contains(p) && p.x >= lane_r.left());
        let edge_at = |p: Pos2| -> Option<(&Hit, DragKind)> {
            hits.iter().find_map(|h| {
                if p.y < h.rect.top() || p.y > h.rect.bottom() {
                    return None;
                }
                let (l, r) = (x_of(h.start), x_of(h.start + h.length));
                let zone = EDGE.min((r - l) / 3.0).max(2.0);
                if (p.x - l).abs() <= zone && l >= lane_r.left() {
                    Some((h, DragKind::TrimStart))
                } else if (p.x - r).abs() <= zone && r <= lane_r.right() {
                    Some((h, DragKind::TrimEnd))
                } else {
                    None
                }
            })
        };
        // In the open curve editor (below its strip, away from its edges): a point, or empty curve space.
        let in_editor = |p: Pos2| editor.as_ref().filter(|(_, r, _)| r.contains(p) && edge_at(p).is_none());
        let point_at = |p: Pos2| in_editor(p).and_then(|(_, _, pts)| pts.iter().filter(|(_, q)| q.distance(p) <= POINT).min_by(|a, b| a.1.distance(p).total_cmp(&b.1.distance(p))).map(|(i, _)| *i));
        // The loop band on the ruler: its edges (within 6 px) resize it, its middle (the band's height) moves it.
        let loop_range = self.loop_range;
        let loop_part = |p: Pos2| -> Option<DragKind> {
            let (a, b) = loop_range?;
            if p.y >= body.top() || p.x < lane_r.left() {
                return None;
            }
            let (xa, xb) = (x_of(a), x_of(b));
            if (p.x - xa).abs() <= 6.0 {
                Some(DragKind::LoopIn)
            } else if (p.x - xb).abs() <= 6.0 {
                Some(DragKind::LoopOut)
            } else if p.x > xa && p.x < xb && p.y <= area.top() + 8.0 {
                Some(DragKind::LoopMove)
            } else {
                None
            }
        };
        if let Some(p) = resp.hover_pos() {
            if let Some(k) = loop_part(p) {
                ui.ctx().set_cursor_icon(if k == DragKind::LoopMove { egui::CursorIcon::Grab } else { egui::CursorIcon::ResizeHorizontal });
            } else if point_at(p).is_some() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Move);
            } else if in_editor(p).is_some() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
            } else if edge_at(p).is_some() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
            } else if hit_at(p).is_some() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
            }
        }
        let row_of = |y: f32, lane: Lane| -> usize {
            let same: Vec<(usize, usize)> = rows.iter().enumerate().filter(|(_, r)| r.0 == lane).map(|(row, r)| (row, r.1)).collect();
            same.iter().min_by(|a, b| {
                let da = (row_rect(a.0).center().y - y).abs();
                let db = (row_rect(b.0).center().y - y).abs();
                da.total_cmp(&db)
            }).map_or(0, |x| x.1)
        };
        // A point's (t, v) from a position in the editor, in the first cycle.
        let point_tv = |p: Pos2| -> Option<(f64, f64)> {
            let (k, r, _) = editor.as_ref()?;
            let (_, len, first) = curve(s, k)?;
            let mut t = f_of(p.x) - first;
            if k["loop"] == true {
                t = t.rem_euclid(len);
            }
            let v = ((r.bottom() - p.y) / r.height()).clamp(0.0, 1.0) as f64;
            Some((t.clamp(0.0, len).round(), (v * 100.0).round() / 100.0))
        };
        if resp.drag_started_by(egui::PointerButton::Primary) {
            // Where the button went down, not where the pointer is once the drag registers (a few pixels on).
            if let Some(p) = ui.input(|i| i.pointer.press_origin()).or_else(|| resp.interact_pointer_pos()) {
                let f = f_of(p.x);
                let on_lane = p.y >= body.top() && p.x >= lane_r.left();
                let blank = |kind, f| Drag { kind, clip: String::new(), lane: Lane::Picture, start: 0.0, length: 0.0, track: 0, grab: f, now: f, to_track: 0, points: vec![] };
                self.drag = if let (Some(i), Some((k, _, _))) = (point_at(p), editor.as_ref()) {
                    let pts = curve(s, k).map(|c| c.0).unwrap_or_default();
                    Some(Drag { kind: DragKind::Point(i), clip: k["id"].as_str().unwrap_or("").into(), lane: Lane::Auto, points: pts, ..blank(DragKind::Scrub, f) })
                } else if in_editor(p).is_some() {
                    None
                } else if let Some(kind) = loop_part(p) {
                    let (a, b) = self.loop_range.unwrap_or((0.0, 1.0));
                    Some(Drag { start: a, length: b - a, ..blank(kind, f) })
                } else {
                    let grab = if on_lane { edge_at(p).or_else(|| hit_at(p).map(|h| (h, DragKind::Move))) } else { None };
                    match grab {
                        Some((h, kind)) => {
                            actions.push(Action::Select(Some(h.id.clone())));
                            Some(Drag { kind, clip: h.id.clone(), lane: h.lane, start: h.start, length: h.length, track: h.track, grab: f, now: f, to_track: h.track, points: vec![] })
                        }
                        None => Some(blank(DragKind::Scrub, f)),
                    }
                };
            }
        }
        let mut point_edit = None;
        let mut new_loop = None;
        if let Some(d) = &mut self.drag {
            if let Some(p) = resp.interact_pointer_pos() {
                d.now = f_of(p.x);
                let (a, b, df) = (d.start, d.start + d.length, d.now - d.grab);
                match d.kind {
                    DragKind::LoopIn => new_loop = Some((snap_to(a + df, "").clamp(0.0, b - 1.0), b)),
                    DragKind::LoopOut => new_loop = Some((a, snap_to(b + df, "").clamp(a + 1.0, frames))),
                    DragKind::LoopMove => {
                        let na = snap_to(a + df, "").clamp(0.0, (frames - d.length).max(0.0));
                        new_loop = Some((na, na + d.length));
                    }
                    DragKind::Move => d.to_track = row_of(p.y, d.lane),
                    DragKind::Scrub => actions.push(Action::Seek(d.now.clamp(0.0, frames - 1.0))),
                    DragKind::Point(i) => {
                        if let Some((t, v)) = point_tv(p) {
                            if let Some(pt) = d.points.get_mut(i) {
                                pt["t"] = json!(t);
                                pt["v"] = json!(v);
                            }
                            point_edit = Some((d.clip.clone(), d.points.clone()));
                        }
                    }
                    _ => {}
                }
            }
        }
        if let Some((clip, pts)) = point_edit {
            actions.push(Action::Merged("auto.setPoints".into(), json!({ "clip": clip, "points": pts }), format!("points:{clip}")));
        }
        if new_loop.is_some() {
            self.loop_range = new_loop;
        }
        if resp.drag_stopped_by(egui::PointerButton::Primary) {
            if let Some(d) = self.drag.take() {
                let (st, len) = placed(&d, &snap_to);
                let lists_for = &lists.iter().find(|(l, _)| *l == d.lane).unwrap().1;
                match d.kind {
                    DragKind::Move if st != d.start || d.to_track != d.track => {
                        let mut args = json!({ "clip": d.clip, "start": st });
                        if d.to_track != d.track {
                            args["track"] = lists_for[d.to_track]["id"].clone();
                        }
                        actions.push(Action::Run(d.lane.cmd("move"), args));
                    }
                    DragKind::TrimStart if st != d.start => {
                        actions.push(Action::Run(d.lane.cmd("trim"), json!({ "clip": d.clip, "edge": "start", "frame": st })));
                    }
                    DragKind::TrimEnd if len != d.length => {
                        actions.push(Action::Run(d.lane.cmd("trim"), json!({ "clip": d.clip, "edge": "end", "frame": st + len })));
                    }
                    DragKind::Point(_) => actions.push(Action::EndMerge),
                    _ => {}
                }
            }
        }
        if resp.clicked() {
            if let Some(p) = resp.interact_pointer_pos() {
                if let (true, Some((k, _, _))) = (in_editor(p).is_some() && point_at(p).is_none(), editor.as_ref()) {
                    // Click on the curve: a new point there.
                    if let (Some((t, v)), Some((mut pts, _, _))) = (point_tv(p), curve(s, k)) {
                        pts.push(json!({ "t": t, "v": v, "shape": "linear", "tension": 0 }));
                        actions.push(Action::Run("auto.setPoints".into(), json!({ "clip": k["id"], "points": pts })));
                    }
                } else if point_at(p).is_none() {
                    match hit_at(p) {
                        Some(h) if p.y >= body.top() => actions.push(Action::Select(Some(h.id.clone()))),
                        _ => {
                            if p.y >= body.top() {
                                actions.push(Action::Select(None));
                            }
                            if p.x >= lane_r.left() {
                                actions.push(Action::Seek(f_of(p.x).clamp(0.0, frames - 1.0)));
                            }
                        }
                    }
                }
            }
        }
        // Right-click or double-click a curve point: delete it (a curve keeps one).
        let delete_point = resp.secondary_clicked() || resp.double_clicked();
        let mut point_deleted = false;
        if delete_point {
            if let Some(p) = resp.interact_pointer_pos() {
                if let (Some(i), Some((k, _, _))) = (point_at(p), editor.as_ref()) {
                    if let Some((mut pts, _, _)) = curve(s, k) {
                        if pts.len() > 1 && i < pts.len() {
                            pts.remove(i);
                            actions.push(Action::Run("auto.setPoints".into(), json!({ "clip": k["id"], "points": pts })));
                        }
                    }
                    point_deleted = true;
                }
            }
        }
        if resp.secondary_clicked() && !point_deleted {
            self.menu = resp.interact_pointer_pos().and_then(|p| hit_at(p)).map(|h| (h.id.clone(), h.lane));
            if let Some((id, _)) = &self.menu {
                actions.push(Action::Select(Some(id.clone())));
            }
        }
        if point_deleted {
            return;
        }
        let menu = self.menu.clone();
        resp.context_menu(|ui| {
            let Some((id, lane)) = &menu else {
                if ui.button("Add a marker at the playhead").clicked() {
                    actions.push(Action::Run("marker.add".into(), json!({ "frame": s.frame })));
                    ui.close();
                }
                return;
            };
            let clip = json!({ "clip": id });
            if ui.button("Split at the playhead (S)").clicked() {
                actions.push(Action::Run(lane.cmd("split"), json!({ "clip": id, "frame": s.frame })));
                ui.close();
            }
            if *lane == Lane::Auto {
                if ui.button("Linked copy after it (Ctrl+D)").clicked() {
                    actions.push(Action::Run("auto.duplicateClip".into(), clip.clone()));
                    ui.close();
                }
                if ui.button("Copy after it").clicked() {
                    actions.push(Action::Run("auto.duplicateClip".into(), json!({ "clip": id, "linked": false })));
                    ui.close();
                }
            }
            if *lane == Lane::Picture {
                if ui.button("Duplicate (Ctrl+D)").clicked() {
                    actions.push(Action::Run("clip.duplicate".into(), clip.clone()));
                    ui.close();
                }
                let disabled = s.comp["tracks"].as_array().into_iter().flatten().flat_map(clips).any(|k| k["id"] == *id && k["disabled"] == true);
                if ui.button(if disabled { "Enable" } else { "Disable" }).clicked() {
                    actions.push(Action::Run("clip.set".into(), json!({ "clip": id, "disabled": !disabled })));
                    ui.close();
                }
                ui.menu_button("Transition into the next clip", |ui| {
                    for t in ["none", "dissolve", "wipe", "bleed", "stutter", "slitscan"] {
                        if ui.button(t).clicked() {
                            actions.push(Action::Run("clip.transition".into(), json!({ "clip": id, "type": t })));
                            ui.close();
                        }
                    }
                });
                if ui.button("Ripple delete (Shift+Delete)").clicked() {
                    actions.push(Action::Run("clip.rippleDelete".into(), clip.clone()));
                    actions.push(Action::Select(None));
                    ui.close();
                }
            }
            if ui.button("Delete (Delete)").clicked() {
                actions.push(Action::Run(lane.cmd("remove"), clip.clone()));
                actions.push(Action::Select(None));
                ui.close();
            }
        });
    }
}

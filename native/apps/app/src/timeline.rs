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
        DragKind::Move | DragKind::Copy => {
            let raw = (d.start + delta).max(0.0);
            let a = snap(raw, &d.clip);
            let b = snap(raw + d.length, &d.clip) - d.length;
            ((if (a - raw).abs() <= (b - raw).abs() { a } else { b }).max(0.0), d.length)
        }
        // An edge stops where the clip's sources do (`room`: how far each can still go).
        DragKind::TrimStart => {
            let ns = snap(d.start + delta, &d.clip).max(d.start - d.room.0).clamp(0.0, d.start + d.length - 1.0);
            (ns, d.start + d.length - ns)
        }
        DragKind::TrimEnd => {
            let ne = snap(d.start + d.length + delta, &d.clip).min(d.start + d.length + d.room.1).max(d.start + 1.0);
            (d.start, ne - d.start)
        }
        // A stretch goes as far as the speed's range (0.05× to 16×) lets it.
        DragKind::StretchStart | DragKind::StretchEnd => {
            let (least, most) = ((d.length * d.speed / 16.0).ceil().max(1.0), (d.length * d.speed / 0.05).floor().max(1.0));
            if d.kind == DragKind::StretchEnd {
                let len = (snap(d.start + d.length + delta, &d.clip) - d.start).clamp(least, most);
                (d.start, len)
            } else {
                let e = d.start + d.length;
                let len = (e - snap(d.start + delta, &d.clip)).clamp(least, most).min(e);
                (e - len, len)
            }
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
            (Lane::Sound, "stretch") => "audio.stretch".into(),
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
    /// A curve segment's tension (Alt-drag between points): the segment's first point and where the drag began.
    Tension(usize, f32),
    /// The Pencil drawing hold steps over a curve.
    Pencil,
    /// Picture clips only: the content under the clip (Alt-drag, or the Trim tool's top half), the clip between its
    /// neighbours (the Trim tool's bottom half), an edge that ripples the clips after it (Trim tool), an edit point
    /// rolled with the neighbour (Alt on an edge with the Trim tool), and a copy (Ctrl-drag).
    Slip,
    Slide,
    RippleStart,
    RippleEnd,
    RollStart,
    RollEnd,
    Copy,
    /// Shift on an edge: the clip is stretched or squeezed in time (its speed changes, its content doesn't).
    StretchStart,
    StretchEnd,
}

/// A copied clip: how many frames after the first copied clip it starts, how many tracks below the top copied one
/// of its kind it sits, and (curve clips) the curve it plays.
#[derive(Clone, Debug, PartialEq)]
pub struct Copied {
    off: f64,
    dt: usize,
    lane: Lane,
    clip: Value,
    pattern: Option<Value>,
}

/// Copied clips as clipboard text: `{"moshpit": "clips", "clips": [[frames after the first, tracks below, clip,
/// "tracks" | "audio" | "automation", the curve]…]}`.
fn clips_to_text(clips: &[Copied]) -> String {
    json!({ "moshpit": "clips", "clips": clips.iter().map(|c| json!([c.off, c.dt, c.clip, c.lane.key(), c.pattern])).collect::<Vec<_>>() }).to_string()
}

/// Clips from clipboard text written by `clips_to_text` (None for any other text).
fn clips_from_text(text: &str) -> Option<Vec<Copied>> {
    let v: Value = serde_json::from_str(text.trim()).ok()?;
    if v["moshpit"] != "clips" {
        return None;
    }
    let out: Vec<Copied> = v["clips"]
        .as_array()?
        .iter()
        .filter_map(|c| {
            let lane = [Lane::Picture, Lane::Sound, Lane::Auto].into_iter().find(|l| c[3] == l.key()).unwrap_or(Lane::Picture);
            Some(Copied { off: c[0].as_f64()?, dt: c[1].as_u64()? as usize, lane, clip: c.get(2)?.clone(), pattern: c.get(4).filter(|p| p.is_object()).cloned() })
        })
        .filter(|c| c.clip.is_object())
        .collect();
    (!out.is_empty()).then_some(out)
}

/// Copied effects as clipboard text: `{"moshpit": "effects", "effects": […]}`.
pub fn effects_to_text(effects: &[Value]) -> String {
    json!({ "moshpit": "effects", "effects": effects }).to_string()
}

/// Effects from clipboard text written by `effects_to_text` (None for any other text).
pub fn effects_from_text(text: &str) -> Option<Vec<Value>> {
    let v: Value = serde_json::from_str(text.trim()).ok()?;
    if v["moshpit"] != "effects" {
        return None;
    }
    let out: Vec<Value> = v["effects"].as_array()?.iter().filter(|f| f["type"].is_string()).cloned().collect();
    (!out.is_empty()).then_some(out)
}

/// An Edit menu choice, done on the next frame as its key would be.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum MenuEdit {
    Delete,
    RippleDelete,
    Duplicate,
    SelectAll,
    Deselect,
}

/// The command a picture clip's trim-like drag (trim, ripple, roll, slip, slide) runs when it ends, and whether it
/// works on the clip's end (the frame the monitor shows while dragging is that edge's). None while it changes
/// nothing. `st` and `len` are `placed`'s, `at` snaps an edge moved by the drag.
fn edge_edit(d: &Drag, st: f64, len: f64, at: &dyn Fn(f64) -> f64) -> Option<(String, Value, bool)> {
    let df = (d.now - d.grab).round();
    let end = matches!(d.kind, DragKind::TrimEnd | DragKind::RippleEnd | DragKind::RollEnd | DragKind::StretchEnd);
    let edit = match d.kind {
        DragKind::Slip if df != 0.0 => ("clip.slip".to_string(), json!({ "clip": d.clip, "delta": -df })),
        DragKind::Slide => {
            let fr = (at(d.start) - d.start).round();
            (fr != 0.0).then(|| ("clip.slide".to_string(), json!({ "clip": d.clip, "frames": fr })))?
        }
        DragKind::RippleStart if df != 0.0 => ("clip.rippleTrim".to_string(), json!({ "clip": d.clip, "edge": "start", "frames": df })),
        DragKind::RippleEnd => {
            let e = d.start + d.length;
            let to = at(e).max(d.start + 1.0);
            (to != e).then(|| ("clip.rippleTrim".to_string(), json!({ "clip": d.clip, "edge": "end", "frames": e - to })))?
        }
        DragKind::RollStart | DragKind::RollEnd => {
            let e = if end { d.start + d.length } else { d.start };
            let fr = (at(e) - e).round();
            (fr != 0.0).then(|| ("clip.roll".to_string(), json!({ "clip": d.clip, "edge": if end { "end" } else { "start" }, "frames": fr })))?
        }
        DragKind::StretchStart if st != d.start => (d.lane.cmd("stretch"), json!({ "clip": d.clip, "edge": "start", "frame": st })),
        DragKind::StretchEnd if len != d.length => (d.lane.cmd("stretch"), json!({ "clip": d.clip, "edge": "end", "frame": st + len })),
        DragKind::TrimStart if st != d.start => (d.lane.cmd("trim"), json!({ "clip": d.clip, "edge": "start", "frame": st })),
        DragKind::TrimEnd if len != d.length => (d.lane.cmd("trim"), json!({ "clip": d.clip, "edge": "end", "frame": st + len })),
        _ => return None,
    };
    Some((edit.0, edit.1, end))
}

/// Whether a drag is trim-like (it changes what a picture clip shows at an edge, so the monitor follows it).
fn trims(d: &Drag) -> bool {
    d.lane == Lane::Picture && matches!(d.kind, DragKind::StretchStart | DragKind::StretchEnd | DragKind::TrimStart | DragKind::TrimEnd | DragKind::Slip | DragKind::Slide | DragKind::RippleStart | DragKind::RippleEnd | DragKind::RollStart | DragKind::RollEnd)
}

/// What a Trim-tool drag (or a slip) will do, shown by the pointer while dragging.
fn trim_tool_label(d: &Drag) -> Option<String> {
    let df = (d.now - d.grab).round();
    let what = match d.kind {
        DragKind::Slip => "slip",
        DragKind::Slide => "slide",
        DragKind::RippleStart | DragKind::RippleEnd => "ripple",
        DragKind::RollStart | DragKind::RollEnd => "roll",
        _ => return None,
    };
    Some(format!("{what} {df:+}"))
}

/// The timeline's tools (as in Resolve): Selection (A) moves and trims, Trim (T) ripples, rolls, slips and slides,
/// Blade (B) cuts where you click.
#[derive(Clone, Copy, PartialEq, Default, Debug)]
pub enum Tool {
    #[default]
    Select,
    Trim,
    Blade,
    /// Draws hold steps at the grid size over a curve clip (P).
    Pencil,
}

/// What a drag on a picture clip does, by tool, modifiers and where it was grabbed (Timeline.tsx dragKind).
fn picture_drag(tool: Tool, edge: Option<DragKind>, top_half: bool, alt: bool, copy: bool, shift: bool) -> DragKind {
    match (tool, edge) {
        // Shift on an edge stretches the clip in time, whatever the tool.
        (Tool::Select | Tool::Trim, Some(DragKind::TrimStart)) if shift => DragKind::StretchStart,
        (Tool::Select | Tool::Trim, Some(_)) if shift => DragKind::StretchEnd,
        (Tool::Trim, Some(DragKind::TrimStart)) => if alt { DragKind::RollStart } else { DragKind::RippleStart },
        (Tool::Trim, Some(_)) => if alt { DragKind::RollEnd } else { DragKind::RippleEnd },
        (Tool::Trim, None) => if top_half { DragKind::Slip } else { DragKind::Slide },
        (_, Some(e)) => e,
        (_, None) if alt => DragKind::Slip,
        (_, None) if copy => DragKind::Copy,
        _ => DragKind::Move,
    }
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
    /// A picture clip: how far its start and its end can still be dragged out before it runs past its sources
    /// (commands::edge_room), and its speed.
    room: (f64, f64),
    speed: f64,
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
    pub tool: Tool,
    /// Clips selected along with the document's selection (Shift/Ctrl-click, Y).
    pub also: Vec<String>,
    /// Copied picture clips: frames after the first one's start, tracks below the first one's, and the clip.
    clipboard: Vec<Copied>,
    /// An Edit menu choice waiting for the next frame.
    pub edit: Option<MenuEdit>,
    /// A selection was just made that the document hasn't taken yet (its first clip becomes the document's
    /// selection on the next frame): the rest are kept until then.
    selecting: bool,
    /// The monitor is showing a trim's edge (cleared when the drag ends).
    previewing: bool,
    /// A track being renamed on its header: its id, lane, and the text so far.
    renaming: Option<(String, Lane, String)>,
    /// The last frame's layout (clip rectangles, frame to x), for the control API.
    pub geometry: Value,
    /// Group clips unfolded on the timeline (their tracks shown inside them).
    pub unfolded: Vec<String>,
    /// Automation lanes at the bottom, rather than under the tracks they drive.
    pub lanes_bottom: bool,
    /// The Pencil's steps drawn in this drag (step index, value).
    pencil: Vec<(i64, f64)>,
    /// A curve point whose menu is open: its clip and index.
    point_menu: Option<(String, usize)>,
    /// Picture tracks selected together (Shift/Ctrl-click on headers).
    pub tracks: Vec<String>,
    /// The marker whose menu is open, and its name as typed.
    marker_name: (String, String),
    /// Where the empty-space menu opened: the track and the frame (for Close gap).
    spot: Option<(String, f64)>,
    /// Track height (0: fit the rows to the panel), not following the playhead, and the lanes' width last frame.
    pub row_h: f32,
    pub no_follow: bool,
    /// Where a drop would land (the picture track and frame under the pointer), this frame.
    pub drop_spot: Option<crate::drops::Spot>,
    /// Filmstrips on picture clips and waveforms on sound clips are off.
    pub no_strips: bool,
    pub no_waves: bool,
    /// The beat grid and transients on sound clips are off.
    pub no_beats: bool,
    width: f32,
    /// The grid snapping was on before the magnet turned it off.
    snap_was: Option<SnapMode>,
    /// The monitor's volume (dB), muted, and dimmed by 20 dB.
    pub vol_db: f32,
    pub vol_mute: bool,
    pub dim: bool,
}

impl View {
    /// Whether the playhead is being dragged (scrubbing).
    pub fn scrubbing(&self) -> bool {
        self.drag.as_ref().is_some_and(|d| d.kind == DragKind::Scrub)
    }

    /// The tracks Ctrl+G groups: the ones Shift/Ctrl-clicked, else the selected track (top first).
    fn grouped(&self, s: &Snap) -> Vec<String> {
        let mut ids: Vec<String> = self.tracks.clone();
        if ids.len() < 2 {
            ids = s.selected.clone().into_iter().collect();
        }
        s.comp["tracks"].as_array().into_iter().flatten().filter_map(|t| t["id"].as_str()).filter(|t| ids.iter().any(|x| x == t)).map(str::to_string).collect()
    }

    /// Markers and sections on the ruler: click a section to loop it; right-click either to rename, recolour, turn
    /// into a section (a bar long) or back, or remove (the Electron app's marker menu).
    fn marker_ui(&mut self, ui: &mut egui::Ui, ruler: Rect, hits: &[(Rect, Value)], bar: f64, actions: &mut Vec<Action>) {
        for (i, (r, m)) in hits.iter().enumerate() {
            let r = r.intersect(ruler);
            if r.width() <= 0.0 {
                continue;
            }
            let id = m["id"].as_str().unwrap_or("").to_string();
            let len = m["length"].as_f64().filter(|l| *l > 0.0);
            let f = m["frame"].as_f64().unwrap_or(0.0);
            let name = m["name"].as_str().unwrap_or("").to_string();
            let tip = if len.is_some() { format!("{name}: click to loop this section; right-click to edit") } else { format!("{name} (right-click to edit)") };
            let resp = ui.interact(r, ui.scope_id().with(("marker", i)), Sense::click()).on_hover_text(tip);
            if resp.clicked() {
                match len {
                    Some(l) => actions.push(Action::Loop(Some((f, f + l)))),
                    None => actions.push(Action::Seek(f)),
                }
            }
            if resp.secondary_clicked() {
                self.marker_name = (id.clone(), name.clone());
            }
            resp.context_menu(|ui| {
                if self.marker_name.0 != id {
                    self.marker_name = (id.clone(), name.clone());
                }
                ui.horizontal(|ui| {
                    ui.label("Name");
                    let t = ui.add(egui::TextEdit::singleline(&mut self.marker_name.1).desired_width(140.0));
                    if t.lost_focus() && self.marker_name.1 != name {
                        actions.push(Action::Run("marker.set".into(), json!({ "marker": id, "name": self.marker_name.1 })));
                    }
                });
                ui.label("Colour");
                if let Some(c) = crate::theme::swatches(ui) {
                    actions.push(Action::Run("marker.set".into(), json!({ "marker": id, "color": c })));
                    ui.close();
                }
                match len {
                    None => {
                        if ui.button("Make a section (a bar long)").clicked() {
                            actions.push(Action::Run("marker.set".into(), json!({ "marker": id, "length": bar.round().max(1.0) })));
                            ui.close();
                        }
                    }
                    Some(l) => {
                        if ui.button("Loop this section").clicked() {
                            actions.push(Action::Loop(Some((f, f + l))));
                            ui.close();
                        }
                        if ui.button("Make a plain marker").clicked() {
                            actions.push(Action::Run("marker.set".into(), json!({ "marker": id, "length": 0 })));
                            ui.close();
                        }
                    }
                }
                if ui.button("Remove").clicked() {
                    actions.push(Action::Run("marker.remove".into(), json!({ "marker": id })));
                    ui.close();
                }
            });
        }
    }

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
    if let Some(c) = k["sources"].get(0).and_then(|x| x["comp"].as_str()).filter(|_| lane == Lane::Picture) {
        let name = s.project["comps"].as_array().into_iter().flatten().find(|x| x["id"] == c).and_then(|x| x["name"].as_str()).unwrap_or("?");
        return format!("comp: {name}");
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
pub(crate) fn curve(s: &Snap, k: &Value) -> Option<(Vec<Value>, f64, f64)> {
    let pat = &s.project["patterns"][k["pattern"].as_str()?];
    let pts = pat["points"].as_array()?.clone();
    let len = pat["length"].as_f64().unwrap_or(1.0).max(1.0);
    Some((pts, len, k["start"].as_f64().unwrap_or(0.0) - k["offset"].as_f64().unwrap_or(0.0)))
}

/// The pattern frame a comp frame plays in a curve clip (clipPatternFrame).
pub(crate) fn pattern_x(k: &Value, len: f64, f: f64) -> f64 {
    let x = f - k["start"].as_f64().unwrap_or(0.0) + k["offset"].as_f64().unwrap_or(0.0);
    if k["loop"] == true { x.rem_euclid(len) } else { x }
}

impl View {
    /// A track header's right-click menu: rename, add a track above, move, auto-select, blend and opacity, delete.
    #[allow(clippy::too_many_arguments)]
    fn header_menu(&mut self, hr: &egui::Response, t: &Value, lane: Lane, ti: usize, count: usize, cid: &Value, actions: &mut Vec<Action>) {
        let tid = t["id"].clone();
        let (set, remove) = match lane {
            Lane::Picture => ("track.set", "track.remove"),
            Lane::Sound => ("audio.setTrack", "audio.removeTrack"),
            Lane::Auto => ("auto.setTrack", "auto.removeTrack"),
        };
        hr.context_menu(|ui| {
            if ui.button("Rename (double-click)").clicked() {
                self.renaming = Some((tid.as_str().unwrap_or("").to_string(), lane, t["name"].as_str().unwrap_or("").to_string()));
                ui.close();
            }
            // "+ setting…" (the Electron lane bar's): a curve lane for any setting of an effect on this track.
            if lane == Lane::Picture {
                ui.menu_button("Automate a setting…", |ui| {
                    let mut any = false;
                    for k in t["clips"].as_array().into_iter().flatten() {
                        for fx in commands::doc::clip_chains(k).into_iter().flatten() {
                            let Some(def) = engine::effects::effect(fx["type"].as_str().unwrap_or("")) else { continue };
                            any = true;
                            ui.menu_button(format!("{} (frames {}–{})", def.label, k["start"], k["start"].as_f64().unwrap_or(0.0) + k["length"].as_f64().unwrap_or(0.0)), |ui| {
                                for d in def.params.iter().filter(|d| d.animatable && matches!(d.kind, engine::params::Kind::Number { .. } | engine::params::Kind::Enum { .. } | engine::params::Kind::Bool { .. })) {
                                    if ui.button(d.label).clicked() {
                                        actions.push(Action::Automate(json!({ "effect": fx["id"], "param": d.key }), "curve".into()));
                                        ui.close();
                                    }
                                }
                            });
                        }
                    }
                    if !any {
                        ui.label(egui::RichText::new("No effects on this track's clips yet.").small().color(T.dim));
                    }
                    if ui.button("Opacity").on_hover_text("The track's opacity").clicked() {
                        actions.push(Action::Automate(json!({ "track": tid, "prop": "opacity" }), "curve".into()));
                        ui.close();
                    }
                });
            }
            if lane == Lane::Picture {
                if ui.button("Add a track above").clicked() {
                    actions.push(Action::Run("track.add".into(), json!({ "comp": cid, "index": ti })));
                    ui.close();
                }
                if ui.add_enabled(ti > 0, egui::Button::new("Move up")).clicked() {
                    actions.push(Action::Run("track.move".into(), json!({ "track": tid, "delta": -1 })));
                    ui.close();
                }
                if ui.add_enabled(ti + 1 < count, egui::Button::new("Move down")).clicked() {
                    actions.push(Action::Run("track.move".into(), json!({ "track": tid, "delta": 1 })));
                    ui.close();
                }
                ui.menu_button("Blend", |ui| {
                    for b in crate::mixer::BLENDS {
                        if ui.selectable_label(t["blend"].as_str().unwrap_or("normal") == b, b).clicked() {
                            actions.push(Action::Run(set.into(), json!({ "track": tid, "blend": b })));
                            ui.close();
                        }
                    }
                });
                let mut op = t["opacity"].as_f64().unwrap_or(1.0);
                let r = ui.add(egui::Slider::new(&mut op, 0.0..=1.0).text("opacity"));
                if r.changed() {
                    actions.push(Action::Merged(set.into(), json!({ "track": tid, "opacity": (op * 100.0).round() / 100.0 }), format!("op:{tid}")));
                }
                if r.drag_stopped() || r.lost_focus() {
                    actions.push(Action::EndMerge);
                }
            }
            if lane != Lane::Auto {
                let on = t["autoSelect"] == true;
                if ui.checkbox(&mut on.clone(), "Auto-select (ripple edits act on it too)").clicked() {
                    actions.push(Action::Run(set.into(), json!({ "track": tid, "autoSelect": !on })));
                    ui.close();
                }
            }
            ui.separator();
            if ui.button("Delete track").clicked() {
                actions.push(Action::Run(remove.into(), json!({ "track": tid })));
                ui.close();
            }
        });
    }
}

/// A clip of the comp in any lane, with its lane and track index.
/// The picture track an automation lane drives (through its first clip's target): the track of the clip whose
/// effect, base mix or track it names.
fn auto_home(s: &Snap, lane: &Value) -> Option<usize> {
    let target = lane["clips"].as_array()?.first()?.get("target")?;
    let tracks = s.comp["tracks"].as_array()?;
    if let Some(t) = target["track"].as_str() {
        return tracks.iter().position(|x| x["id"] == t);
    }
    tracks.iter().position(|t| {
        t["clips"].as_array().into_iter().flatten().any(|k| {
            k["id"] == target["base"] || (target.get("effect").is_some() && commands::doc::clip_chains(k).into_iter().flatten().any(|f| f["id"] == target["effect"]))
        })
    })
}

fn find_clip<'a>(s: &'a Snap, id: &str) -> Option<(Lane, usize, &'a Value)> {
    [Lane::Picture, Lane::Sound, Lane::Auto].into_iter().find_map(|l| {
        s.comp[l.key()].as_array()?.iter().enumerate().find_map(|(ti, t)| t["clips"].as_array()?.iter().find(|k| k["id"] == id).map(|k| (l, ti, k)))
    })
}

/// Every edit point of the comp (picture and sound clips' starts and ends, 0 and the end), sorted.
fn edit_points(s: &Snap) -> Vec<f64> {
    let mut v = vec![0.0, s.comp["frames"].as_f64().unwrap_or(1.0)];
    for l in [Lane::Picture, Lane::Sound] {
        for t in s.comp[l.key()].as_array().into_iter().flatten() {
            for k in clips(t) {
                let st = k["start"].as_f64().unwrap_or(0.0);
                v.push(st);
                v.push(st + k["length"].as_f64().unwrap_or(0.0));
            }
        }
    }
    v.sort_by(f64::total_cmp);
    v.dedup();
    v
}

/// The next edit point after `f` (dir 1) or before it (dir -1).
pub fn jump(points: &[f64], f: f64, dir: i32) -> Option<f64> {
    if dir > 0 { points.iter().copied().find(|p| *p > f + 0.5) } else { points.iter().rev().copied().find(|p| *p < f - 0.5) }
}

impl View {
    /// The selected clips: the document's selection first, then the ones selected with it.
    pub fn selection(&self, s: &Snap) -> Vec<String> {
        let mut v: Vec<String> = s.selected.iter().filter(|x| find_clip(s, x).is_some()).cloned().collect();
        for a in &self.also {
            if !v.contains(a) && find_clip(s, a).is_some() {
                v.push(a.clone());
            }
        }
        v
    }

    /// Select clips: the first as the document's selection, the rest with it.
    fn select_all(&mut self, ids: Vec<String>, actions: &mut Vec<Action>) {
        actions.push(Action::Select(ids.first().cloned()));
        self.also = ids.into_iter().skip(1).collect();
        self.selecting = !self.also.is_empty();
    }

    pub fn shortcuts(&mut self, ctx: &egui::Context, s: &Snap, actions: &mut Vec<Action>) {
        let key = format!("keys:{}", s.rev);
        let one_step = |actions: &mut Vec<Action>, runs: Vec<(String, Value)>| {
            for (name, args) in runs {
                actions.push(Action::Merged(name, args, key.clone()));
            }
            actions.push(Action::EndMerge);
        };
        // Copy and paste come as events (Ctrl+C / Ctrl+V), not key presses. Ctrl+V only becomes a Paste event when
        // the system clipboard holds text (an image comes as PasteImage, an empty clipboard as nothing at all), so
        // copied clips are also put there, as text: pasting used to work only when some other text happened to be
        // on the clipboard. The text carries the clips, so they paste into another window too.
        let (copy, pasted, image) = ctx.input(|i| {
            let pasted = i.events.iter().find_map(|e| if let egui::Event::Paste(t) = e { Some(t.clone()) } else { None });
            (i.events.iter().any(|e| matches!(e, egui::Event::Copy)), pasted, i.events.iter().any(|e| matches!(e, egui::Event::PasteImage(_))))
        });
        let cut = ctx.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Cut)));
        let copy = copy || cut;
        let menu = self.edit.take();
        if let Some(clips) = pasted.as_deref().and_then(clips_from_text) {
            self.clipboard = clips;
        }
        // Copied effects: onto the selected clip (or the comp's final chain).
        if let Some(fx) = pasted.as_deref().and_then(effects_from_text) {
            actions.push(Action::PasteEffects(fx, None));
            return;
        }
        let paste = pasted.is_some();
        // An image on the clipboard (or text, with no clips copied): into the bin and onto the timeline.
        if image || (paste && self.clipboard.is_empty()) {
            actions.push(Action::PasteImage);
        }
        let sel = self.selection(s);
        ctx.input(|i| {
            let plain = i.modifiers.is_none();
            for (k, tool, name) in [(Key::A, Tool::Select, "Selection: drag moves, edges trim, Alt slips, Ctrl copies"), (Key::T, Tool::Trim, "Trim: edges ripple (Alt rolls), the top half slips, the bottom half slides"), (Key::B, Tool::Blade, "Blade: click a clip to cut it there"), (Key::P, Tool::Pencil, "Pencil: draw steps over a curve clip, at the grid size")] {
                if plain && i.key_pressed(k) {
                    self.tool = tool;
                    actions.push(Action::Status(format!("Tool: {name}.")));
                }
            }
            // Up / down: the previous or next edit point.
            for (k, dir) in [(Key::ArrowUp, -1), (Key::ArrowDown, 1)] {
                if plain && i.key_pressed(k) {
                    if let Some(f) = jump(&edit_points(s), s.frame, dir) {
                        actions.push(Action::Seek(f));
                    }
                }
            }
            if i.key_pressed(Key::Z) && i.modifiers.shift && !i.modifiers.command {
                self.ppf = 0.0;
                self.scroll = 0.0;
            }
            // Y: the selected clip's track from the playhead on; Alt+Y: every track.
            if i.key_pressed(Key::Y) && !i.modifiers.command {
                let track = s.selected_track().and_then(|t| t["id"].as_str()).map(str::to_string);
                let mut found: Vec<(f64, String)> = vec![];
                for t in s.comp["tracks"].as_array().into_iter().flatten() {
                    if !i.modifiers.alt && track.as_deref().is_some_and(|tid| t["id"] != tid) {
                        continue;
                    }
                    for k in clips(t) {
                        let (st, len) = (k["start"].as_f64().unwrap_or(0.0), k["length"].as_f64().unwrap_or(0.0));
                        if st + len > s.frame {
                            found.push((st, k["id"].as_str().unwrap_or("").to_string()));
                        }
                    }
                }
                found.sort_by(|a, b| a.0.total_cmp(&b.0));
                let n = found.len();
                self.select_all(found.into_iter().map(|x| x.1).collect(), actions);
                actions.push(Action::Status(format!("Selected {n} clip{} from the playhead on.", if n == 1 { "" } else { "s" })));
            }
        });
        // Ctrl+A (or the menu): every clip of the comp.
        if menu == Some(MenuEdit::SelectAll) || ctx.input(|i| i.key_pressed(Key::A) && i.modifiers.command && !i.modifiers.shift && !i.modifiers.alt) {
            let mut all: Vec<(f64, String)> = vec![];
            for l in [Lane::Picture, Lane::Sound, Lane::Auto] {
                for t in s.comp[l.key()].as_array().into_iter().flatten() {
                    all.extend(clips(t).iter().map(|k| (k["start"].as_f64().unwrap_or(0.0), k["id"].as_str().unwrap_or("").to_string())));
                }
            }
            all.sort_by(|a, b| a.0.total_cmp(&b.0));
            let n = all.len();
            self.select_all(all.into_iter().map(|x| x.1).collect(), actions);
            actions.push(Action::Status(format!("Selected {n} clip{}.", if n == 1 { "" } else { "s" })));
            return;
        }
        // Paste: the copied clips at the playhead, each kind from its selected track down (one undo step).
        if paste && !image && !self.clipboard.is_empty() {
            let mut runs = vec![];
            let mut skipped = 0;
            for l in [Lane::Picture, Lane::Sound, Lane::Auto] {
                let tracks = s.comp[l.key()].as_array().cloned().unwrap_or_default();
                // The selected picture track (or the selected picture clip's); for sound and automation, the track of
                // the selected clip of that kind.
                let of_sel = sel.iter().filter_map(|id| find_clip(s, id)).find(|(kl, _, _)| *kl == l).map(|(_, ti, _)| ti);
                let picked = if l == Lane::Picture { s.selected_track().and_then(|t| tracks.iter().position(|x| x["id"] == t["id"])) } else { None };
                let top = picked.or(of_sel).unwrap_or(0);
                for c in self.clipboard.iter().filter(|c| c.lane == l) {
                    let Some(t) = tracks.get(top + c.dt) else {
                        skipped += 1;
                        continue;
                    };
                    let mut args = json!({ "track": t["id"], "start": (s.frame + c.off).round(), "clip": c.clip });
                    if let Some(p) = &c.pattern {
                        args["pattern"] = p.clone();
                    }
                    runs.push((match l { Lane::Picture => "clip.paste", Lane::Sound => "audio.pasteClip", Lane::Auto => "auto.pasteClip" }.to_string(), args));
                }
            }
            if skipped > 0 {
                actions.push(Action::Status(format!("{skipped} copied clip{} had no track to go on.", if skipped == 1 { "" } else { "s" })));
            }
            one_step(actions, runs);
        }
        if sel.is_empty() {
            return;
        }
        let primary = sel[0].clone();
        let lane = lane_of(s, &primary);
        if copy {
            let picked: Vec<(Lane, usize, &Value)> = sel.iter().filter_map(|id| find_clip(s, id)).collect();
            let first = picked.iter().map(|(_, _, k)| k["start"].as_f64().unwrap_or(0.0)).fold(f64::INFINITY, f64::min);
            // Tracks below the top copied one, per kind of track.
            let top = |l: Lane| picked.iter().filter(|(kl, _, _)| *kl == l).map(|(_, ti, _)| *ti).min().unwrap_or(0);
            self.clipboard = picked
                .iter()
                .map(|(l, ti, k)| Copied {
                    off: k["start"].as_f64().unwrap_or(0.0) - first,
                    dt: ti - top(*l),
                    lane: *l,
                    clip: (*k).clone(),
                    pattern: k["pattern"].as_str().and_then(|p| s.project["patterns"].get(p)).filter(|p| p.is_object()).cloned(),
                })
                .collect();
            if !self.clipboard.is_empty() {
                ctx.copy_text(clips_to_text(&self.clipboard));
            }
            let n = self.clipboard.len();
            actions.push(Action::Status(format!("{} {n} clip{} (Ctrl+V pastes at the playhead).", if cut { "Cut" } else { "Copied" }, if n == 1 { "" } else { "s" })));
        }
        // Cut, Delete and Ripple delete (keys or the menu): the selected clips go, in one undo step.
        let (del, ripple) = ctx.input(|i| {
            let key = i.key_pressed(Key::Delete) || i.key_pressed(Key::Backspace);
            (cut || key || matches!(menu, Some(MenuEdit::Delete | MenuEdit::RippleDelete)), (key && i.modifiers.shift) || menu == Some(MenuEdit::RippleDelete))
        });
        if del {
            let runs = sel
                .iter()
                .map(|id| {
                    let l = lane_of(s, id);
                    if ripple && l == Lane::Picture { ("clip.rippleDelete".to_string(), json!({ "clip": id })) } else { (l.cmd("remove"), json!({ "clip": id })) }
                })
                .collect();
            one_step(actions, runs);
            self.select_all(vec![], actions);
            return;
        }
        if menu == Some(MenuEdit::Deselect) {
            self.select_all(vec![], actions);
            return;
        }
        ctx.input(|i| {
            let plain = i.modifiers.is_none();
            // S resamples (the Electron app's key); Ctrl+K and Ctrl+B split.
            let split = (i.key_pressed(Key::B) || i.key_pressed(Key::K)) && i.modifiers.command;
            if split {
                actions.push(Action::Split);
            }
            if (i.key_pressed(Key::D) && i.modifiers.command) || menu == Some(MenuEdit::Duplicate) {
                match lane {
                    Lane::Picture => actions.push(Action::Run("clip.duplicate".into(), json!({ "clip": primary }))),
                    Lane::Auto => actions.push(Action::Run("auto.duplicateClip".into(), json!({ "clip": primary }))),
                    Lane::Sound => {}
                }
            }
            // D: disable (or enable) the selected picture clips.
            if i.key_pressed(Key::D) && plain {
                let on = find_clip(s, &primary).is_some_and(|(_, _, k)| k["disabled"] == true);
                let runs = sel.iter().filter(|id| lane_of(s, id) == Lane::Picture).map(|id| ("clip.set".to_string(), json!({ "clip": id, "disabled": !on }))).collect();
                one_step(actions, runs);
            }
            // , and . nudge the selected clips a frame (Shift: 5).
            let n = if i.modifiers.shift { 5.0 } else { 1.0 };
            for (k, dir) in [(Key::Comma, -1.0), (Key::Period, 1.0)] {
                if i.key_pressed(k) && !i.modifiers.command && !i.modifiers.alt {
                    let runs = sel
                        .iter()
                        .filter_map(|id| find_clip(s, id))
                        .map(|(l, _, k)| (l.cmd("move"), json!({ "clip": k["id"], "start": (k["start"].as_f64().unwrap_or(0.0) + dir * n).max(0.0) })))
                        .collect();
                    one_step(actions, runs);
                }
            }
            // Ctrl+G: selected tracks into a group; else the selected picture clips combined into one mosh clip.
            if i.key_pressed(Key::G) && i.modifiers.command && !i.modifiers.shift {
                let ids: Vec<&String> = sel.iter().filter(|id| lane_of(s, id) == Lane::Picture && find_clip(s, id).is_some()).collect();
                if s.track_selected() || self.tracks.len() > 1 {
                    actions.push(Action::GroupTracks(self.grouped(s)));
                    self.tracks.clear();
                } else if !ids.is_empty() {
                    actions.push(Action::Run("clip.combine".into(), json!({ "clips": ids })));
                }
            }
            if i.key_pressed(Key::Escape) {
                self.select_all(vec![], actions);
            }
        });
    }

    pub fn show(&mut self, ui: &mut egui::Ui, s: &Snap, thumbs: &mut crate::thumbs::Thumbs, actions: &mut Vec<Action>) {
        // The toolbar wraps within the panel (a row that grew the panel would push the lanes past the window).
        ui.set_max_width(ui.available_width());
        let comp = &s.comp;
        let cid = comp["id"].clone();
        let frames = comp["frames"].as_f64().unwrap_or(1.0).max(1.0);
        let lists: Vec<(Lane, Vec<Value>)> = [Lane::Picture, Lane::Sound, Lane::Auto].into_iter().map(|l| (l, comp[l.key()].as_array().cloned().unwrap_or_default())).collect();
        let sel_lane = s.selected.as_deref().map(|x| lane_of(s, x));
        // The clips selected with the document's selection: none once it's cleared, never the selection itself.
        let fresh = std::mem::take(&mut self.selecting);
        if s.selected.is_none() && !fresh {
            self.also.clear();
        }
        self.also.retain(|a| (fresh || Some(a) != s.selected.as_ref()) && find_clip(s, a).is_some());
        let multi = self.selection(s);

        // Toolbar: icon groups in a row (it wraps on a narrow window): view and add on the left; the tools, edits,
        // snap, link, lock and marker; tempo; zoom; the monitor's volume and DIM at the right.
        let mut mixer = self.mixer;
        ui.horizontal_wrapped(|ui| {
            use crate::icons::{self, Icon};
            ui.spacing_mut().item_spacing.x = 2.0;
            if icons::button(ui, Icon::Mixer, mixer, "Mixer: the tracks as mixer strips (blend, sends, opacity, mute, solo) in place of the lanes").clicked() {
                mixer = !mixer;
            }
            let add = icons::button(ui, Icon::Add, false, "Add a track, a sound track, an automation lane or a mosh clip");
            egui::Popup::menu(&add).show(|ui| {
                if ui.button("Track").clicked() {
                    actions.push(Action::Run("track.add".into(), json!({ "comp": cid })));
                }
                if ui.button("Audio track").clicked() {
                    actions.push(Action::Run("audio.addTrack".into(), json!({ "comp": cid })));
                }
                if ui.button("Automation lane").on_hover_text("Or right-click any slider in the rack: Automate").clicked() {
                    actions.push(Action::Run("auto.addTrack".into(), json!({ "comp": cid })));
                }
                if ui.button("Mosh clip").on_hover_text("A mosh clip over the tracks below (Classic mosh), at the loop or from the playhead").clicked() {
                    actions.push(Action::AddMosh);
                }
            });
            let view = icons::button(ui, Icon::View, false, "Timeline view: track height, follow the playhead, lanes, filmstrips, waveforms");
            egui::Popup::menu(&view).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
                ui.horizontal(|ui| {
                    ui.label("Rows");
                    for (h, name) in [(0.0, "fit"), (32.0, "small"), (44.0, "medium"), (72.0, "large")] {
                        ui.selectable_value(&mut self.row_h, h, name);
                    }
                });
                if ui.checkbox(&mut !self.no_follow, "Follow the playhead").on_hover_text("Scroll to keep the playhead in view while playing").clicked() {
                    self.no_follow = !self.no_follow;
                }
                if ui.checkbox(&mut !self.lanes_bottom, "Lanes under tracks").on_hover_text("Automation lanes under the picture track they drive (Ableton); off: all at the bottom").clicked() {
                    self.lanes_bottom = !self.lanes_bottom;
                }
                if ui.checkbox(&mut !self.no_strips, "Filmstrips").on_hover_text("Filmstrips on picture clips").clicked() {
                    self.no_strips = !self.no_strips;
                }
                if ui.checkbox(&mut !self.no_waves, "Waveforms").on_hover_text("Waveforms on sound clips").clicked() {
                    self.no_waves = !self.no_waves;
                }
                if ui.checkbox(&mut !self.no_beats, "Beats & hits").on_hover_text("Each sound's detected beats (downbeats bright) and its transients along the bottom: red low (kicks), yellow mid (snares), cyan high (hats). They're also snap targets").clicked() {
                    self.no_beats = !self.no_beats;
                }
                ui.label(egui::RichText::new("wheel: scroll · Ctrl+wheel: zoom on the playhead · Up/Down: edits · , . nudge").small().color(T.dim));
            });
            icons::divider(ui);
            for (tool, icon, tip) in [
                (Tool::Select, Icon::Select, "Selection (A): drag moves, edges trim (they stop at the end of the media), Shift-drag an edge stretches the clip in time, Alt-drag slips, Ctrl-drag copies, Shift/Ctrl-click selects more"),
                (Tool::Trim, Icon::Trim, "Trim (T): edges ripple (Alt rolls the edit point), the top half slips, the bottom half slides"),
                (Tool::Blade, Icon::Blade, "Blade (B): click a clip to cut it there"),
                (Tool::Pencil, Icon::Pencil, "Pencil (P): draw hold steps over a selected curve clip, at the grid size (snap: beats or bars; otherwise quarter beats)"),
            ] {
                if icons::button(ui, icon, self.tool == tool, tip).clicked() {
                    self.tool = tool;
                }
            }
            icons::divider(ui);
            for (edit, icon, tip) in [
                (crate::edits::Edit::Insert, Icon::Insert, "Insert (F9): the bin's selection at the playhead, pushing later clips right"),
                (crate::edits::Edit::Overwrite, Icon::Overwrite, "Overwrite (F10): the bin's selection at the playhead, over what's there"),
                (crate::edits::Edit::Replace, Icon::Replace, "Replace (F11): the clip at the playhead becomes the bin's selection, same length"),
            ] {
                if icons::button(ui, icon, false, tip).clicked() {
                    actions.push(Action::BinEdit(edit));
                }
            }
            icons::divider(ui);
            let sel = s.selected.clone();
            let lane = sel_lane.unwrap_or(Lane::Picture);
            let on = sel.is_some() && sel.as_deref().is_some_and(|id| find_clip(s, id).is_some());
            if icons::button(ui, Icon::Split, false, "Split at the playhead (Ctrl+K): the selected clip, and clips on auto-selected tracks").clicked() {
                actions.push(Action::Split);
            }
            if icons::button_if(ui, on, Icon::Delete, "Delete the selected clip (Delete)").clicked() {
                actions.push(Action::Run(lane.cmd("remove"), json!({ "clip": sel })));
                actions.push(Action::Select(None));
            }
            if icons::button_if(ui, on && lane == Lane::Picture, Icon::RippleDelete, "Ripple delete (Shift+Delete): remove the clip and pull the later ones left").clicked() {
                actions.push(Action::Run("clip.rippleDelete".into(), json!({ "clip": sel })));
                actions.push(Action::Select(None));
            }
            if icons::button(ui, Icon::CloseGap, false, "Close the empty gap at the playhead on the current track (or right-click a gap)").clicked() {
                actions.push(Action::CloseGap);
            }
            icons::divider(ui);
            // Snapping: the magnet turns it on and off; the menu beside it picks the grid.
            let snapping = self.snap.0 != SnapMode::Off;
            if icons::button(ui, Icon::Magnet, snapping, "Snapping (N cycles): clip moves and trims snap to the grid, and always to markers, clip edges and the playhead nearby").clicked() {
                if snapping {
                    self.snap_was = Some(self.snap.0);
                    self.snap = Snapping(SnapMode::Off);
                } else {
                    self.snap = Snapping(self.snap_was.unwrap_or(SnapMode::Beats));
                }
            }
            let mut snap = self.snap;
            egui::ComboBox::from_id_salt("snap")
                .selected_text(snap.name())
                .width(58.0)
                .show_ui(ui, |ui| {
                    for (m, name) in SNAPS {
                        ui.selectable_value(&mut snap, Snapping(m), name);
                    }
                })
                .response
                .on_hover_text("What clips snap to: frames, the beat grid or the bar grid");
            self.snap = snap;
            let linked = sel.as_deref().and_then(|id| find_clip(s, id)).is_some_and(|(_, _, k)| k.get("link").is_some_and(|l| !l.is_null()));
            if icons::button_if(ui, on, Icon::Link, if linked { "Linked (Ctrl+L unlinks): picture and sound move, trim, split and delete together" } else { "Link the selected clip to its sound (Ctrl+L)" }).clicked() {
                if let Some(id) = &sel {
                    actions.push(Action::ToggleLink(id.clone()));
                }
            }
            let track = s.selected_track().filter(|_| lane == Lane::Picture).cloned();
            let locked = track.as_ref().is_some_and(|t| t["locked"] == true);
            let r = ui.add_enabled_ui(track.is_some(), |ui| icons::button(ui, Icon::Lock, locked, if locked { "Unlock the selected track" } else { "Lock the selected track: no edits on it" })).inner;
            if r.clicked() {
                if let Some(t) = &track {
                    actions.push(Action::Run("track.set".into(), json!({ "track": t["id"], "locked": !locked })));
                }
            }
            if icons::button(ui, Icon::Flag, false, "Add a marker at the playhead (M)").clicked() {
                actions.push(Action::Run("marker.add".into(), json!({ "frame": s.frame.round() })));
            }
            icons::divider(ui);
            ui.spacing_mut().item_spacing.x = T.gap;
            crate::tempo::controls(ui, s, &mut self.taps, self.detecting, actions);
            ui.spacing_mut().item_spacing.x = 2.0;
            icons::divider(ui);
            // Zoom: pixels per frame, on a log scale.
            if icons::button(ui, Icon::Fit, self.ppf == 0.0, "Show the whole comp (Shift+Z)").clicked() {
                self.ppf = 0.0;
                self.scroll = 0.0;
            }
            let mut z = self.ppf.max(0.02).log2();
            let mut zoom_to = None;
            if icons::button_w(ui, Icon::ZoomOut, false, "Zoom out, around the playhead (Ctrl+wheel over the timeline; with Shift, around the pointer)", 22.0).clicked() {
                zoom_to = Some(z - 0.5);
            }
            let zr = ui.add_sized([90.0, 18.0], egui::Slider::new(&mut z, -5.6..=10.0).show_value(false)).on_hover_text("Zoom (Ctrl+wheel over the timeline)");
            if icons::button_w(ui, Icon::ZoomIn, false, "Zoom in, around the playhead (Ctrl+wheel over the timeline; with Shift, around the pointer)", 22.0).clicked() {
                zoom_to = Some(z + 0.5);
            }
            // Only a move by the user (a fitted view past the slider's end would otherwise be clamped back).
            if zr.changed() && (zr.dragged() || zr.drag_stopped() || zr.clicked()) {
                zoom_to = Some(z);
            }
            if let Some(z) = zoom_to {
                let z = z.clamp(-5.6, 10.0);
                self.scroll = zoom_scroll(self.scroll, self.ppf.max(0.02), 2f32.powf(z), self.width, s.frame, None);
                self.ppf = 2f32.powf(z);
                self.fitted = None;
            }
            icons::divider(ui);
            // The monitor's volume (playback and scrub; not the export) and DIM (−20 dB while held on).
            let icon = if self.vol_mute { Icon::Mute } else { Icon::Speaker };
            if icons::button(ui, icon, false, if self.vol_mute { "Unmute the monitor" } else { "Mute the monitor (playback only: exports keep their sound)" }).clicked() {
                self.vol_mute = !self.vol_mute;
            }
            ui.add_enabled_ui(!self.vol_mute, |ui| {
                ui.add_sized([80.0, 18.0], egui::Slider::new(&mut self.vol_db, -60.0..=6.0).show_value(false)).on_hover_text(format!("Monitor volume: {:+.1} dB (double-click: 0 dB)", self.vol_db))
            })
            .inner
            .double_clicked()
            .then(|| self.vol_db = 0.0);
            let dim = egui::Button::new(egui::RichText::new("DIM").small().color(if self.dim { Color32::BLACK } else { T.text })).fill(if self.dim { T.accent } else { T.raised }).min_size(vec2(32.0, 20.0));
            if ui.add(dim).on_hover_text("Dim the monitor by 20 dB").clicked() {
                self.dim = !self.dim;
            }
            let gain = if self.vol_mute || self.vol_db <= -59.9 { 0.0 } else { 10f32.powf((self.vol_db + if self.dim { -20.0 } else { 0.0 }) / 20.0) };
            audio::clock::set_gain(gain);
        });
        self.mixer = mixer;
        if mixer {
            crate::mixer::show(ui, s, actions);
            return;
        }

        // The overview strip: every clip of the comp in miniature, and the window the lanes show; click or drag it
        // to move the view there.
        {
            let width = ui.available_width();
            let (ov, ovr) = ui.allocate_exact_size(vec2(width, 12.0), Sense::click_and_drag());
            let p = ui.painter_at(ov);
            p.rect_filled(ov, 2.0, T.bg);
            let strip = Rect::from_min_max(pos2(ov.left() + HEADER, ov.top()), ov.max);
            let k = strip.width() / frames.max(1.0) as f32;
            let lists_all = [("tracks", T.clip), ("audio", T.sound), ("automation", T.accent.gamma_multiply(0.5))];
            let rows: Vec<(&Value, Color32)> = lists_all.iter().flat_map(|(key, c)| s.comp[*key].as_array().into_iter().flatten().map(move |t| (t, *c))).collect();
            let rh = (strip.height() / rows.len().max(1) as f32).max(1.0);
            for (i, (t, c)) in rows.iter().enumerate() {
                for k2 in t["clips"].as_array().into_iter().flatten() {
                    let a = k2["start"].as_f64().unwrap_or(0.0) as f32;
                    let b = a + k2["length"].as_f64().unwrap_or(0.0) as f32;
                    p.rect_filled(Rect::from_min_max(pos2(strip.left() + a * k, strip.top() + i as f32 * rh), pos2(strip.left() + b * k, strip.top() + (i + 1) as f32 * rh)), 0.0, *c);
                }
            }
            let view_w = if self.ppf > 0.0 && self.width > 0.0 { (self.width / self.ppf) as f64 } else { frames };
            let win = Rect::from_min_max(pos2(strip.left() + self.scroll as f32 * k, ov.top()), pos2(strip.left() + (self.scroll + view_w).min(frames) as f32 * k, ov.bottom()));
            p.rect_stroke(win, 1.0, Stroke::new(1.0, T.text.gamma_multiply(0.7)), StrokeKind::Inside);
            p.line_segment([pos2(strip.left() + s.frame as f32 * k, ov.top()), pos2(strip.left() + s.frame as f32 * k, ov.bottom())], Stroke::new(1.0, T.playhead));
            if let (true, Some(pt)) = (ovr.clicked() || ovr.dragged(), ovr.interact_pointer_pos()) {
                let centre = ((pt.x - strip.left()) / k) as f64;
                self.scroll = (centre - view_w / 2.0).clamp(0.0, (frames - view_w * 0.5).max(0.0));
            }
            ovr.on_hover_text("The whole comp: click or drag to move the view");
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
        // Wheel: scroll; Ctrl+wheel: zoom around the playhead (with Shift: around the pointer).
        if resp.hovered() {
            let (wheel, zoom, pos, shift) = ui.input(|i| (i.smooth_scroll_delta, i.zoom_delta(), i.pointer.hover_pos(), i.modifiers.shift));
            if zoom != 1.0 {
                let to = (self.ppf * zoom).clamp(0.02, 60.0);
                let pointer = pos.filter(|_| shift).map(|p| p.x - lane_r.left());
                self.scroll = zoom_scroll(self.scroll, self.ppf, to, lane_r.width(), s.frame, pointer);
                self.ppf = to;
                self.fitted = None;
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
        self.width = lane_r.width();
        // Keep the playhead in view while playing (unless Follow is off).
        if s.playing && !self.no_follow {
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
        // Rows: each picture track, then (Ableton-style, unless Lanes is off) the automation lanes that drive it;
        // the sound tracks; the other lanes at the bottom.
        let homes: Vec<Option<usize>> = lists[2].1.iter().map(|t| if self.lanes_bottom { None } else { auto_home(s, t) }).collect();
        let mut rows: Vec<(Lane, usize)> = vec![];
        for ti in 0..lists[0].1.len() {
            rows.push((Lane::Picture, ti));
            rows.extend(homes.iter().enumerate().filter(|(_, h)| **h == Some(ti)).map(|(ai, _)| (Lane::Auto, ai)));
        }
        rows.extend((0..lists[1].1.len()).map(|i| (Lane::Sound, i)));
        rows.extend(homes.iter().enumerate().filter(|(_, h)| h.is_none()).map(|(ai, _)| (Lane::Auto, ai)));
        let base_h = if self.row_h > 0.0 { self.row_h } else { (body.height() / rows.len().max(1) as f32).clamp(18.0, 40.0) };
        let open_h = (base_h * 4.0).clamp(90.0, 160.0);
        // An unfolded group clip makes its track taller: a strip for each of the group's tracks.
        let unfolded_rows: Vec<usize> = lists[0]
            .1
            .iter()
            .map(|t| {
                clips(t)
                    .iter()
                    .filter(|k| self.unfolded.iter().any(|u| k["id"] == u.as_str()))
                    .filter_map(|k| commands::group_of(&s.project, k["id"].as_str().unwrap_or("")).ok().flatten())
                    .filter_map(|inner| s.project["comps"].as_array()?.iter().find(|c| c["id"] == inner.as_str()).map(|c| c["tracks"].as_array().map_or(0, Vec::len)))
                    .max()
                    .unwrap_or(0)
            })
            .collect();
        let row_height = |l: &Lane, i: &usize| -> f32 {
            match l {
                Lane::Auto if Some(*i) == open_auto => open_h,
                Lane::Picture if unfolded_rows.get(*i).is_some_and(|n| *n > 0) => base_h + unfolded_rows[*i].min(8) as f32 * (base_h * 0.5).max(10.0),
                _ => base_h,
            }
        };
        let total: f32 = rows.iter().map(|(l, i)| row_height(l, i)).sum();
        self.overflow = (total - body.height()).max(0.0);
        self.vscroll = self.vscroll.clamp(0.0, self.overflow);
        let mut tops = vec![];
        let mut y = body.top() - self.vscroll;
        for (l, i) in &rows {
            let h = row_height(l, i);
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
        // Markers, and sections (markers with a length): a coloured band with the name; click a band to loop it,
        // right-click a marker or band to rename, recolour, resize or remove it.
        let mut marker_hits: Vec<(Rect, Value)> = vec![];
        for m in s.project["markers"].as_array().into_iter().flatten() {
            let mf = m["frame"].as_f64().unwrap_or(0.0);
            let x = x_of(mf);
            let c = crate::theme::label(m["color"].as_str()).unwrap_or(T.accent);
            let name = m["name"].as_str().unwrap_or("");
            match m["length"].as_f64().filter(|l| *l > 0.0) {
                Some(len) => {
                    let band = Rect::from_min_max(pos2(x, ruler.top()), pos2(x_of(mf + len).max(x + 2.0), ruler.top() + 11.0));
                    ruler_painter.rect_filled(band, 0.0, c.gamma_multiply(0.6));
                    ruler_painter.line_segment([band.left_top(), band.left_bottom()], Stroke::new(2.0, c));
                    if band.width() > 20.0 {
                        ruler_painter.with_clip_rect(band.intersect(ruler)).text(pos2(band.left() + 4.0, band.center().y), egui::Align2::LEFT_CENTER, name, egui::FontId::monospace(8.0), Color32::WHITE);
                    }
                    marker_hits.push((band, m.clone()));
                }
                None => {
                    ruler_painter.line_segment([pos2(x, ruler.top()), pos2(x, ruler.bottom())], Stroke::new(1.0, c));
                    if !name.is_empty() {
                        ruler_painter.text(pos2(x + 2.0, ruler.top() + 1.0), egui::Align2::LEFT_TOP, name, egui::FontId::proportional(9.0), c);
                    }
                    marker_hits.push((Rect::from_center_size(pos2(x, ruler.center().y), vec2(8.0, ruler.height())), m.clone()));
                }
            }
        }
        self.marker_ui(ui, ruler, &marker_hits, fpb * per_bar, actions);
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
            if body.contains_rect(head) {
                let hr = ui.interact(head, egui::Id::unique(("head", row)), Sense::click());
                if *lane == Lane::Picture && hr.clicked() {
                    let tid = t["id"].as_str().unwrap_or("").to_string();
                    // Shift/Ctrl-click: more tracks (Ctrl+G groups them).
                    if ui.input(|i| i.modifiers.shift || i.modifiers.command) {
                        if let Some(at) = self.tracks.iter().position(|x| *x == tid) {
                            self.tracks.remove(at);
                        } else {
                            if self.tracks.is_empty() && s.track_selected() {
                                self.tracks.push(s.selected.clone().unwrap_or_default());
                            }
                            self.tracks.push(tid.clone());
                        }
                    } else {
                        self.tracks = vec![tid.clone()];
                    }
                    actions.push(Action::Select(Some(tid)));
                }
                if hr.double_clicked() {
                    self.renaming = Some((t["id"].as_str().unwrap_or("").to_string(), *lane, t["name"].as_str().unwrap_or("").to_string()));
                }
                if s.selected.as_deref() == t["id"].as_str() || (*lane == Lane::Picture && self.tracks.len() > 1 && self.tracks.iter().any(|x| t["id"] == x.as_str())) {
                    painter.rect_stroke(head, 2.0, Stroke::new(1.5, T.accent), egui::StrokeKind::Inside);
                }
                let count = lists.iter().find(|(l, _)| l == lane).map_or(0, |x| x.1.len());
                self.header_menu(&hr, t, *lane, *ti, count, &cid, actions);
            }
            painter.rect_filled(Rect::from_min_max(pos2(lane_r.left(), r.top()), pos2(lane_r.right(), r.bottom())), 0.0, T.panel);
            let name_color = match lane {
                Lane::Picture => T.text,
                Lane::Sound => T.sound.gamma_multiply(1.6),
                Lane::Auto => T.accent,
            };
            let editing = self.renaming.as_ref().is_some_and(|(id, l, _)| t["id"] == id.as_str() && l == lane);
            if editing && body.contains_rect(head) {
                // Renaming: a field over the name; Enter or clicking away keeps it, Esc drops it.
                let field = Rect::from_min_size(pos2(head.left() + 2.0, head.top() + base_h.min(r.height()) / 2.0 - 10.0), vec2(HEADER - 70.0, 20.0));
                let (_, _, text) = self.renaming.as_mut().unwrap();
                let fr = ui.put(field, egui::TextEdit::singleline(text));
                fr.request_focus();
                let (enter, esc) = ui.input(|i| (i.key_pressed(Key::Enter), i.key_pressed(Key::Escape)));
                if esc {
                    self.renaming = None;
                } else if enter || fr.lost_focus() {
                    let (id, l, text) = self.renaming.take().unwrap();
                    let cmd = match l {
                        Lane::Picture => "track.set",
                        Lane::Sound => "audio.setTrack",
                        Lane::Auto => "auto.setTrack",
                    };
                    if !text.trim().is_empty() {
                        actions.push(Action::Run(cmd.into(), json!({ "track": id, "name": text.trim() })));
                    }
                }
            } else {
                painter.with_clip_rect(head.shrink(2.0)).text(pos2(head.left() + 6.0, head.top() + base_h.min(r.height()) / 2.0), egui::Align2::LEFT_CENTER, t["name"].as_str().unwrap_or(""), egui::FontId::proportional(12.0), name_color);
            }
            // Mute, solo, lock toggles.
            let tid = t["id"].clone();
            let toggles: &[(&str, &str)] = match lane {
                Lane::Picture => &[("A", "autoSelect"), ("M", "mute"), ("S", "solo"), ("L", "locked")],
                Lane::Sound => &[("A", "autoSelect"), ("M", "mute"), ("S", "solo")],
                Lane::Auto => &[("M", "mute")],
            };
            for (j, (txt, key)) in toggles.iter().enumerate() {
                let br = Rect::from_min_size(pos2(head.right() - 18.0 * (toggles.len() - j) as f32 - 2.0, head.top() + base_h.min(r.height()) / 2.0 - 8.0), vec2(16.0, 16.0));
                let on = t[*key] == true;
                if !body.contains_rect(br) {
                    continue;
                }
                let tip = match *key {
                    "autoSelect" => "Auto-select: ripple edits, inserts and the cut at the playhead act on this track too",
                    "mute" => "Mute",
                    "solo" => "Solo",
                    _ => "Lock: no edits on this track",
                };
                let b = ui.interact(br, egui::Id::unique(("tog", row, j)), Sense::click()).on_hover_text(tip);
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
                        actions.push(Action::AskFlatten(tid));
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
                let selected = multi.contains(&id);
                let dragging = self.drag.as_ref().is_some_and(|d| (d.clip == id || (d.kind == DragKind::Move && selected && multi.contains(&d.clip))) && matches!(d.kind, DragKind::Move | DragKind::TrimStart | DragKind::TrimEnd));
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
                    // Filmstrips on picture clips (frames along the clip), waveforms on sound clips.
                    let fps = s.comp["fps"].as_f64().unwrap_or(30.0);
                    if *lane == Lane::Picture && !self.no_strips && cr.width() > 8.0 {
                        let src = k["sources"].as_array().and_then(|xs| xs.first()).cloned().unwrap_or_default();
                        if let Some(m) = src["media"].as_str().and_then(|mid| s.media(mid)) {
                            let speed = k["speed"].as_f64().unwrap_or(1.0);
                            let inn = src["in"].as_f64().unwrap_or(0.0);
                            let strip = cr.shrink2(vec2(1.0, 4.0));
                            let aspect = (m["width"].as_f64().unwrap_or(16.0) / m["height"].as_f64().unwrap_or(9.0).max(1.0)) as f32;
                            let tw = (strip.height() * aspect).max(8.0);
                            let sp = painter.with_clip_rect(strip.intersect(painter.clip_rect()));
                            let mut x = strip.left() - ((strip.left() - x_of(start)) % tw);
                            while x < strip.right() {
                                let f = f_of(x + tw / 2.0).clamp(start, start + length - 1.0);
                                let secs = inn + (f - start) / fps * speed;
                                if let Some(tex) = thumbs.picture(ui.ctx(), m, secs) {
                                    sp.image(tex.id(), Rect::from_min_size(pos2(x, strip.top()), vec2(tw, strip.height())), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::from_white_alpha(170));
                                }
                                x += tw;
                            }
                        }
                    }
                    // A group: + / - unfolds it, showing the group's tracks and their clips inside it (Electron's fold).
                    if *lane == Lane::Picture
                        && let Some(inner) = commands::group_of(&s.project, &id).ok().flatten()
                        && let Some(ic) = s.project["comps"].as_array().and_then(|cs| cs.iter().find(|c| c["id"] == inner.as_str()))
                    {
                        let open = self.unfolded.contains(&id);
                        let br = Rect::from_min_size(pos2(cr.right() - 18.0, cr.top() + 3.0), vec2(14.0, 14.0));
                        if cr.width() > 40.0 {
                            painter.rect_filled(br, 2.0, Color32::from_black_alpha(150));
                            painter.text(br.center(), egui::Align2::CENTER_CENTER, if open { "-" } else { "+" }, egui::FontId::monospace(11.0), Color32::WHITE);
                            if ui.interact(br, ui.scope_id().with(("fold", &id)), Sense::click()).on_hover_text(if open { "Fold the group" } else { "Unfold the group: its tracks inside it (right-click > Open comp to edit them)" }).clicked() {
                                if open {
                                    self.unfolded.retain(|u| *u != id);
                                } else {
                                    self.unfolded.push(id.clone());
                                }
                            }
                        }
                        if open {
                            let inner_tracks = ic["tracks"].as_array().cloned().unwrap_or_default();
                            let sub = ((cr.height() - base_h) / inner_tracks.len().max(1) as f32).max(4.0);
                            let offset = k["sources"][0]["in"].as_f64().unwrap_or(0.0);
                            let ip = painter.with_clip_rect(cr);
                            for (j, it) in inner_tracks.iter().enumerate() {
                                let y = cr.top() + base_h + j as f32 * sub;
                                ip.text(pos2(cr.left() + 3.0, y + sub / 2.0), egui::Align2::LEFT_CENTER, it["name"].as_str().unwrap_or(""), egui::FontId::proportional(9.0), T.text.gamma_multiply(0.7));
                                for ik in it["clips"].as_array().into_iter().flatten() {
                                    let a = start + ik["start"].as_f64().unwrap_or(0.0) - offset;
                                    let b = a + ik["length"].as_f64().unwrap_or(0.0);
                                    let r2 = Rect::from_min_max(pos2(x_of(a).max(cr.left() + 60.0), y + 1.0), pos2(x_of(b).min(cr.right()), y + sub - 1.0));
                                    if r2.width() > 0.0 {
                                        ip.rect_filled(r2, 2.0, if ik["kind"] == "mosh" { T.mosh } else { T.clip }.gamma_multiply(0.8));
                                    }
                                }
                            }
                        }
                    }
                    // Modulation: a clip's first LFO drawn as a band along its bottom (the Electron lanes' LFO display).
                    if *lane == Lane::Picture && cr.width() > 12.0 && cr.height() > 16.0 {
                        let lfo = k["baseAnim"].as_object().into_iter().flatten().map(|(_, l)| l).chain(commands::doc::clip_chains(&k).into_iter().flatten().flat_map(|f| f["anim"].as_object().into_iter().flatten().map(|(_, l)| l))).find(|l| l.is_object()).cloned();
                        if let (Some(l), Ok(tempo)) = (lfo.and_then(|l| serde_json::from_value::<modulate::Lfo>(l).ok()), serde_json::from_value::<modulate::Tempo>(s.project["tempo"].clone())) {
                            let band = Rect::from_min_max(pos2(cr.left(), cr.bottom() - 9.0), pos2(cr.right(), cr.bottom() - 1.0));
                            painter.rect_filled(band, 0.0, Color32::from_black_alpha(90));
                            let mut line = vec![];
                            let mut x = band.left();
                            while x <= band.right() {
                                let f = f_of(x);
                                let t = modulate::lfo::LfoTime { local: f - start, length, fps, frame: f, tempo: &tempo };
                                if let Some(v) = modulate::lfo::lfo_value(&l, &t, "") {
                                    line.push(pos2(x, band.bottom() - v.clamp(0.0, 1.0) as f32 * band.height()));
                                }
                                x += 2.0;
                            }
                            painter.with_clip_rect(band).add(egui::Shape::line(line, Stroke::new(1.0, Color32::from_rgb(130, 220, 255))));
                        }
                    }
                    let sound_media = match lane {
                        Lane::Sound => k["media"].as_str(),
                        _ => None,
                    };
                    if let Some(m) = sound_media.and_then(|mid| s.media(mid)).filter(|_| !self.no_waves && cr.width() > 4.0) {
                        if let Some(w) = thumbs.wave(ui.ctx(), m) {
                            let inn = k["in"].as_f64().unwrap_or(0.0);
                            let speed = k["speed"].as_f64().unwrap_or(1.0);
                            let (a, b) = (inn + (f_of(cr.left()) - start) / fps * speed, inn + (f_of(cr.right()) - start) / fps * speed);
                            crate::thumbs::draw_wave(&painter, cr.shrink2(vec2(0.0, 2.0)), &w, a, b, Color32::from_white_alpha(120));
                        }
                        // The sound's beat grid (downbeats bright, beats faint) and its transients, ticks along the
                        // bottom coloured by band (low red, mid yellow, high cyan), as DJ software shows them.
                        if !self.no_beats
                            && let Some(an) = thumbs.analysis(ui.ctx(), m)
                        {
                            let inn = k["in"].as_f64().unwrap_or(0.0);
                            let speed = k["speed"].as_f64().unwrap_or(1.0).max(1e-6);
                            let x_at = |sec: f64| x_of(start + (sec - inn) * fps / speed);
                            let clip = painter.with_clip_rect(cr);
                            let px_per_s = (x_at(inn + 1.0) - x_at(inn)).abs();
                            if px_per_s * 60.0 / an.tempo.bpm.max(1.0) as f32 > 4.0 {
                                for b in &an.beats {
                                    let x = x_at(*b);
                                    if x >= cr.left() && x <= cr.right() {
                                        clip.line_segment([pos2(x, cr.top() + 2.0), pos2(x, cr.bottom() - 2.0)], Stroke::new(1.0, Color32::from_white_alpha(28)));
                                    }
                                }
                            }
                            for d in &an.downbeats {
                                let x = x_at(*d);
                                if x >= cr.left() && x <= cr.right() {
                                    clip.line_segment([pos2(x, cr.top() + 1.0), pos2(x, cr.bottom() - 1.0)], Stroke::new(1.5, Color32::from_rgba_unmultiplied(255, 140, 60, 150)));
                                }
                            }
                            if px_per_s > 30.0 {
                                for tr in &an.transients {
                                    let x = x_at(tr.t);
                                    if x < cr.left() || x > cr.right() {
                                        continue;
                                    }
                                    let col = match tr.band.as_str() {
                                        "low" => Color32::from_rgb(255, 80, 80),
                                        "high" => Color32::from_rgb(80, 220, 255),
                                        _ => Color32::from_rgb(255, 214, 80),
                                    };
                                    let len = 3.0 + 7.0 * tr.strength as f32;
                                    clip.line_segment([pos2(x, cr.bottom() - 1.0), pos2(x, cr.bottom() - 1.0 - len)], Stroke::new(1.5, col));
                                }
                            }
                        }
                    }
                    // A sound clip's gain line (dragged up and down) and fade handles (dragged along the top).
                    if *lane == Lane::Sound && cr.width() > 30.0 && cr.height() > 14.0 {
                        let gain = k["gain"].as_f64().unwrap_or(1.0);
                        let (fi, fo) = (k["fadeIn"].as_f64().unwrap_or(0.0), k["fadeOut"].as_f64().unwrap_or(0.0));
                        let gy = |g: f64| cr.bottom() - 2.0 - (g / 2.0).clamp(0.0, 1.0) as f32 * (cr.height() - 4.0);
                        let (xi, xo) = (x_of(start + fi), x_of(start + length - fo));
                        let line = Stroke::new(1.5, Color32::from_rgb(255, 214, 102));
                        // From the clip's real ends (they may be scrolled out of view), drawn only inside its visible box.
                        let (x0, x1) = (x_of(start), x_of(start + length));
                        let gp = painter.with_clip_rect(cr);
                        let (ci, co) = (k["fadeInCurve"].as_f64().unwrap_or(0.0), k["fadeOutCurve"].as_f64().unwrap_or(0.0));
                        // Each fade as its curve (media::mix::fade_gain): 16 steps from silence to the gain line.
                        let ramp = |xa: f32, xb: f32, curve: f64| -> Vec<Pos2> { (0..=16).map(|i| i as f64 / 16.0).map(|u| pos2(xa + (xb - xa) * u as f32, gy(gain * media::mix::fade_gain(u, curve)))).collect() };
                        gp.add(egui::Shape::line(ramp(x0, xi, ci), line));
                        gp.line_segment([pos2(xi, gy(gain)), pos2(xo, gy(gain))], line);
                        gp.add(egui::Shape::line(ramp(x1, xo, co), line));
                        let key = format!("sound:{id}");
                        // Alt held over a fade, or pressed while its handle is held: dragging up or down bends it
                        // (up: louder sooner). Double-click with Alt: straight again.
                        let alt = ui.input(|i| i.modifiers.alt);
                        let bend = |ui: &mut egui::Ui, r: &egui::Response, by: &str, which: &str, curve: f64, actions: &mut Vec<Action>| {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);
                            // From where the bend began (the pointer's height and the curve then): 60 points a unit.
                            let anchor = ui.scope_id().with(("fadeBend", by, which, &id));
                            let Some(y) = r.interact_pointer_pos().map(|p| p.y as f64).filter(|_| r.dragged()) else {
                                ui.data_mut(|d| d.remove::<(f64, f64)>(anchor));
                                return;
                            };
                            let (y0, c0) = ui.data_mut(|d| *d.get_temp_mut_or_insert_with(anchor, || (y, curve)));
                            let v = ((c0 - (y - y0) / 60.0).clamp(-1.0, 1.0) * 100.0).round() / 100.0;
                            if v != curve {
                                actions.push(Action::Merged("audio.fadeCurve".into(), json!({ "clip": id, which: v }), key.clone()));
                            }
                        };
                        for (which, xa, xb, curve) in [("in", x0, xi, ci), ("out", xo, x1, co)] {
                            let area = Rect::from_min_max(pos2(xa, cr.top() + 10.0), pos2(xb, cr.bottom())).intersect(cr);
                            if !alt || area.width() < 4.0 {
                                ui.data_mut(|d| d.remove::<(f64, f64)>(ui.scope_id().with(("fadeBend", "area", which, &id))));
                                continue;
                            }
                            let r = ui.interact(area, ui.scope_id().with(("fadeCurve", which, &id)), Sense::click_and_drag()).on_hover_text("Fade curve: drag up or down (double-click: straight)");
                            if r.hovered() || r.dragged() {
                                ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);
                            }
                            if r.dragged() || r.drag_stopped() {
                                bend(ui, &r, "area", which, curve, actions);
                            }
                            if r.double_clicked() {
                                actions.push(Action::Run("audio.fadeCurve".into(), json!({ "clip": id, which: 0.0 })));
                            }
                            if r.drag_stopped() {
                                actions.push(Action::EndMerge);
                            }
                        }
                        // The gain line: a band along it.
                        let band = Rect::from_min_max(pos2(xi + 6.0, gy(gain) - 4.0), pos2(xo - 6.0, gy(gain) + 4.0)).intersect(cr);
                        if band.width() > 4.0 {
                            let g = ui.interact(band, ui.scope_id().with(("gain", &id)), Sense::drag()).on_hover_text(format!("Gain ×{gain:.2} ({:.1} dB): drag up or down", 20.0 * gain.max(1e-4).log10()));
                            if g.hovered() || g.dragged() {
                                ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);
                            }
                            if let (true, Some(p)) = (g.dragged(), g.interact_pointer_pos()) {
                                let v = (((cr.bottom() - 2.0 - p.y) / (cr.height() - 4.0)).clamp(0.0, 1.0) * 2.0) as f64;
                                actions.push(Action::Merged("audio.setClip".into(), json!({ "clip": id, "gain": (v * 100.0).round() / 100.0 }), key.clone()));
                            }
                            if g.drag_stopped() {
                                actions.push(Action::EndMerge);
                            }
                        }
                        // Fade handles at the top corners of the fades.
                        for (which, x) in [("fadeIn", xi), ("fadeOut", xo)] {
                            // Only where the clip is in view.
                            if x < cr.left() || x > cr.right() {
                                continue;
                            }
                            let hr = Rect::from_center_size(pos2(x, cr.top() + 5.0), vec2(9.0, 9.0));
                            painter.rect_filled(hr, 1.0, Color32::from_rgb(255, 214, 102));
                            let h = ui.interact(hr, ui.scope_id().with((which, &id)), Sense::drag()).on_hover_text(if which == "fadeIn" { "Fade in: drag (hold Alt and drag up or down: its curve)" } else { "Fade out: drag (hold Alt and drag up or down: its curve)" });
                            if h.hovered() || h.dragged() {
                                ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
                            }
                            let (side, curve) = if which == "fadeIn" { ("in", ci) } else { ("out", co) };
                            if !alt || !h.dragged() {
                                // Alt let go (or the drag over): the next bend starts afresh.
                                ui.data_mut(|d| d.remove::<(f64, f64)>(ui.scope_id().with(("fadeBend", "handle", side, &id))));
                            }
                            if alt && h.dragged() {
                                bend(ui, &h, "handle", side, curve, actions);
                            } else if let (true, Some(p)) = (h.dragged(), h.interact_pointer_pos()) {
                                let f = f_of(p.x).round();
                                let frames = if which == "fadeIn" { f - start } else { start + length - f };
                                actions.push(Action::Merged("audio.setClip".into(), json!({ "clip": id, which: frames.clamp(0.0, length) }), key.clone()));
                            }
                            if h.drag_stopped() {
                                actions.push(Action::EndMerge);
                            }
                        }
                    }
                    // A label colour: a band along the top and the outline.
                    if let Some(c) = crate::theme::label(k["color"].as_str()) {
                        painter.rect_filled(Rect::from_min_size(cr.min, vec2(cr.width(), 3.0)), 2.0, c);
                        painter.rect_stroke(cr, 3.0, Stroke::new(1.0, c), StrokeKind::Inside);
                    }
                    if selected {
                        painter.rect_stroke(cr, 3.0, Stroke::new(1.5, T.selected), StrokeKind::Inside);
                    }
                    // Takes (Resolve's take selector): on the selected clip a strip of chips along the bottom (c is
                    // the comp seed; click to use, right-click forgets); elsewhere an n/m badge.
                    if let Some(takes) = k["takes"].as_array().filter(|t| !t.is_empty() && *lane == Lane::Picture) {
                        let on = takes.iter().position(|t| *t == k["seed"]);
                        let chip = 14.0;
                        let primary = s.selected.as_deref() == Some(id.as_str());
                        if primary && cr.width() >= (chip + 2.0) * (takes.len() + 1) as f32 && cr.height() >= 26.0 {
                            for i in 0..=takes.len() {
                                let rr = Rect::from_min_size(pos2(cr.left() + 2.0 + i as f32 * (chip + 2.0), cr.bottom() - chip - 2.0), vec2(chip, chip));
                                let active = if i == 0 { on.is_none() } else { on == Some(i - 1) };
                                painter.rect_filled(rr, 2.0, if active { T.accent } else { Color32::from_black_alpha(140) });
                                painter.text(rr.center(), egui::Align2::CENTER_CENTER, if i == 0 { "c".to_string() } else { i.to_string() }, egui::FontId::monospace(9.0), Color32::WHITE);
                                let cresp = ui.interact(rr, ui.scope_id().with(("take", &id, i)), Sense::click()).on_hover_text("The clip's takes: click one to use it (c is the comp seed), right-click forgets it. Shift+R steps to the next");
                                if cresp.clicked() {
                                    actions.push(Action::Run("clip.take".into(), if i == 0 { json!({ "clip": id, "clear": true }) } else { json!({ "clip": id, "seed": takes[i - 1] }) }));
                                }
                                if i > 0 && cresp.secondary_clicked() {
                                    actions.push(Action::Run("clip.take".into(), json!({ "clip": id, "forget": takes[i - 1] })));
                                }
                            }
                        } else if cr.width() > 40.0 {
                            let badge = format!("{}/{}", on.map_or("–".to_string(), |o| (o + 1).to_string()), takes.len());
                            painter.text(pos2(cr.right() - 3.0, cr.bottom() - 2.0), egui::Align2::RIGHT_BOTTOM, badge, egui::FontId::monospace(9.0), T.text.gamma_multiply(0.8));
                        }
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
        // Where things are, for scripts (app.input answers it): each clip's rectangle, and frame to x.
        self.geometry = json!({
            "laneLeft": lane_r.left(), "ppf": ppf, "scroll": scroll, "ruler": [area.top(), area.top() + RULER],
            "clips": hits.iter().map(|h| (h.id.clone(), json!([h.rect.left(), h.rect.top(), h.rect.right(), h.rect.bottom()]))).collect::<serde_json::Map<_, _>>(),
            "tool": format!("{:?}", self.tool), "selection": multi,
            "rows": rows.iter().zip(tops.iter()).map(|((l, i), (y, h))| json!({ "lane": l.key(), "track": lists.iter().find(|(x, _)| x == l).map(|x| x.1[*i]["id"].clone()), "top": y, "bottom": y + h })).collect::<Vec<_>>(),
        });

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
        // Sounds' downbeats and stronger transients snap too (not to the clip being dragged itself).
        let mut edges = edges;
        if !self.no_beats {
            for k in lists.iter().filter(|(l, _)| *l == Lane::Sound).flat_map(|(_, ts)| ts.iter().flat_map(clips)) {
                let Some(m) = k["media"].as_str().and_then(|mid| s.media(mid)) else { continue };
                let Some(an) = thumbs.analysis(ui.ctx(), m) else { continue };
                let (st, len) = (k["start"].as_f64().unwrap_or(0.0), k["length"].as_f64().unwrap_or(0.0));
                let (inn, speed) = (k["in"].as_f64().unwrap_or(0.0), k["speed"].as_f64().unwrap_or(1.0).max(1e-6));
                let id = k["id"].as_str().unwrap_or("").to_string();
                let hits = an.downbeats.iter().copied().chain(an.transients.iter().filter(|t| t.strength >= 0.3).map(|t| t.t));
                for sec in hits {
                    let f = st + (sec - inn) * fps / speed;
                    if f >= st && f <= st + len {
                        edges.push((id.clone(), f.round()));
                    }
                }
            }
        }
        let mode = self.snap.0;
        let snap_to = |f: f64, ignore: &str| -> f64 {
            let others: Vec<f64> = edges.iter().filter(|(id, _)| id != ignore).map(|e| e.1).collect();
            timing::snap(f, &timing::Snap { mode, fps, frames, tempo, markers: &markers, playhead: s.frame, edges: &others, tolerance: 8.0 / ppf as f64 })
        };

        // The ghost of a clip being moved, copied or trimmed (and of the clips moving with it); what the Trim tool's
        // drags will do, by the pointer.
        if let Some(d) = &self.drag {
            let stretch = matches!(d.kind, DragKind::StretchStart | DragKind::StretchEnd);
            if stretch || matches!(d.kind, DragKind::Move | DragKind::TrimStart | DragKind::TrimEnd | DragKind::Copy) {
                let (st, len) = placed(d, &snap_to);
                let r = row_rect(row_index(d.lane, d.to_track));
                let g = Rect::from_min_max(pos2(x_of(st), r.top() + 1.0), pos2(x_of(st + len), r.bottom() - 1.0));
                painter.rect_stroke(g, 3.0, Stroke::new(2.0, T.accent), StrokeKind::Inside);
                let what = if d.kind == DragKind::Copy { "copy " } else { "" };
                // A stretch says the speed it leaves; a trim stopped at the end of its sources says so.
                let stopped = (d.kind == DragKind::TrimEnd && d.room.1.is_finite() && len >= d.length + d.room.1 && d.now - d.grab > d.room.1 + 0.5) || (d.kind == DragKind::TrimStart && d.room.0.is_finite() && st <= d.start - d.room.0 && d.grab - d.now > d.room.0 + 0.5);
                let more = if stretch { format!(" · {:.2}×", d.speed * d.length / len) } else if stopped { " · end of the media (Shift stretches)".to_string() } else { String::new() };
                painter.text(g.left_top() + vec2(4.0, 2.0), egui::Align2::LEFT_TOP, format!("{what}{st:.0} · {len:.0}{more}"), egui::FontId::proportional(10.0), T.accent);
                if d.kind == DragKind::Move {
                    for h in hits.iter().filter(|h| h.id != d.clip && h.lane == d.lane && multi.contains(&h.id)) {
                        let r = row_rect(row_index(h.lane, h.track));
                        let g = Rect::from_min_max(pos2(x_of(h.start + st - d.start), r.top() + 1.0), pos2(x_of(h.start + st - d.start + h.length), r.bottom() - 1.0));
                        painter.rect_stroke(g, 3.0, Stroke::new(2.0, T.accent), StrokeKind::Inside);
                    }
                }
            } else if let Some(text) = trim_tool_label(d) {
                let r = row_rect(row_index(d.lane, d.track));
                painter.text(pos2(x_of(d.now), r.top() - 2.0), egui::Align2::CENTER_BOTTOM, text, egui::FontId::proportional(11.0), T.accent);
                painter.line_segment([pos2(x_of(d.now), r.top()), pos2(x_of(d.now), r.bottom())], Stroke::new(1.5, T.accent));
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
        // Where two clips touch, both edges are under the pointer: the selected clip's is taken, else the clip the
        // pointer is over (the left clip's end always won, so the selected clip on the right couldn't be trimmed).
        let edge_at = |p: Pos2| -> Option<(&Hit, DragKind)> {
            let found: Vec<(&Hit, DragKind)> = hits
                .iter()
                .filter_map(|h| {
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
                .collect();
            found
                .iter()
                .find(|(h, _)| multi.contains(&h.id))
                .or_else(|| found.iter().find(|(h, _)| h.rect.contains(p)))
                .or_else(|| found.first())
                .copied()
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
            } else if hit_at(p).is_some() && self.tool == Tool::Blade {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
                painter.line_segment([pos2(p.x, body.top()), pos2(p.x, body.bottom())], Stroke::new(1.0, T.accent));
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
        // A point's (t, v) from a position in the editor, in the first cycle. Times snap to quarter beats (as the
        // Electron editor's points do); Shift places them freely, on frames.
        let fps_c = s.comp["fps"].as_f64().unwrap_or(30.0);
        let quarter = timing::frames_per_beat(&s.project["tempo"], fps_c) / 4.0;
        let beat_off = s.project["tempo"]["offset"].as_f64().unwrap_or(0.0) * fps_c;
        let free = ui.input(|i| i.modifiers.shift);
        let point_tv = |p: Pos2| -> Option<(f64, f64)> {
            let (k, r, _) = editor.as_ref()?;
            let (_, len, first) = curve(s, k)?;
            let mut abs = f_of(p.x);
            if !free && quarter > 0.0 {
                abs = beat_off + ((abs - beat_off) / quarter).round() * quarter;
            }
            let mut t = abs - first;
            if k["loop"] == true {
                t = t.rem_euclid(len);
            }
            let v = ((r.bottom() - p.y) / r.height()).clamp(0.0, 1.0) as f64;
            Some((t.clamp(0.0, len).round(), (v * 100.0).round() / 100.0))
        };
        // The Pencil's step size: the grid (a beat or a bar), else a quarter beat.
        let pencil_q = match self.snap.0 {
            timing::SnapMode::Bars => timing::frames_per_beat(&s.project["tempo"], fps_c) * s.project["tempo"]["beatsPerBar"].as_f64().unwrap_or(4.0),
            timing::SnapMode::Beats => timing::frames_per_beat(&s.project["tempo"], fps_c),
            _ => quarter,
        }
        .max(1.0);
        if resp.drag_started_by(egui::PointerButton::Primary) {
            // Where the button went down, not where the pointer is once the drag registers (a few pixels on).
            if let Some(p) = ui.input(|i| i.pointer.press_origin()).or_else(|| resp.interact_pointer_pos()) {
                let f = f_of(p.x);
                let on_lane = p.y >= body.top() && p.x >= lane_r.left();
                let blank = |kind, f| Drag { kind, clip: String::new(), lane: Lane::Picture, start: 0.0, length: 0.0, track: 0, grab: f, now: f, to_track: 0, points: vec![], room: (f64::INFINITY, f64::INFINITY), speed: 1.0 };
                self.drag = if let (Some(i), Some((k, _, _))) = (point_at(p), editor.as_ref()) {
                    let pts = curve(s, k).map(|c| c.0).unwrap_or_default();
                    Some(Drag { kind: DragKind::Point(i), clip: k["id"].as_str().unwrap_or("").into(), lane: Lane::Auto, points: pts, ..blank(DragKind::Scrub, f) })
                } else if let (Some(_), Some((k, _, _))) = (in_editor(p), editor.as_ref()) {
                    let pts = curve(s, k).map(|c| c.0).unwrap_or_default();
                    let cid: String = k["id"].as_str().unwrap_or("").into();
                    let alt = ui.input(|i| i.modifiers.alt);
                    if self.tool == Tool::Pencil {
                        self.pencil.clear();
                        Some(Drag { kind: DragKind::Pencil, clip: cid, lane: Lane::Auto, points: pts, ..blank(DragKind::Scrub, f) })
                    } else if alt {
                        // The segment under the pointer: its first point.
                        point_tv(p).and_then(|(t, _)| pts.iter().rposition(|q| q["t"].as_f64().unwrap_or(0.0) <= t)).map(|i| {
                            let t0 = pts[i]["tension"].as_f64().unwrap_or(0.0);
                            Drag { kind: DragKind::Tension(i, p.y), clip: cid, lane: Lane::Auto, start: t0, points: pts.clone(), ..blank(DragKind::Scrub, f) }
                        })
                    } else {
                        None
                    }
                } else if let Some(kind) = loop_part(p) {
                    let (a, b) = self.loop_range.unwrap_or((0.0, 1.0));
                    Some(Drag { start: a, length: b - a, ..blank(kind, f) })
                } else {
                    let grab = if on_lane { edge_at(p).or_else(|| hit_at(p).map(|h| (h, DragKind::Move))) } else { None };
                    let mods = ui.input(|i| i.modifiers);
                    let grab = grab.map(|(h, kind)| {
                        // Alt-drag on a sound clip slips its sound under it.
                        if h.lane == Lane::Sound && kind == DragKind::Move && mods.alt {
                            return (h, DragKind::Slip);
                        }
                        // Shift on a sound clip's edge stretches it, as on a picture's.
                        if h.lane == Lane::Sound && mods.shift && matches!(kind, DragKind::TrimStart | DragKind::TrimEnd) {
                            return (h, if kind == DragKind::TrimStart { DragKind::StretchStart } else { DragKind::StretchEnd });
                        }
                        if h.lane != Lane::Picture {
                            return (h, kind);
                        }
                        let edge = matches!(kind, DragKind::TrimStart | DragKind::TrimEnd).then_some(kind);
                        (h, picture_drag(self.tool, edge, p.y < h.rect.center().y, mods.alt, mods.command, mods.shift))
                    });
                    match grab {
                        Some(_) if self.tool == Tool::Blade => None,
                        Some((h, kind)) => {
                            // A drag on a clip of the selection moves the selection; on another, selects that one.
                            if !multi.contains(&h.id) || kind != DragKind::Move {
                                self.also.clear();
                                actions.push(Action::Select(Some(h.id.clone())));
                            }
                            let mut d = Drag { kind, clip: h.id.clone(), lane: h.lane, start: h.start, length: h.length, track: h.track, grab: f, now: f, to_track: h.track, ..blank(kind, f) };
                            if h.lane == Lane::Picture
                                && let Some(k) = s.comp["tracks"].as_array().and_then(|ts| ts.iter().flat_map(clips).find(|k| k["id"] == h.id.as_str()))
                            {
                                let fps = s.comp["fps"].as_f64().unwrap_or(30.0);
                                let room = |start| commands::edge_room(&s.project["media"], &s.project["comps"], &k, fps, start);
                                d.room = (room(true), room(false));
                                d.speed = k["speed"].as_f64().unwrap_or(1.0);
                            }
                            // A sound clip's edges stop where its audio does.
                            if h.lane == Lane::Sound
                                && let Some(k) = s.comp["audio"].as_array().and_then(|ts| ts.iter().flat_map(|t| t["clips"].as_array().into_iter().flatten()).find(|k| k["id"] == h.id.as_str()))
                            {
                                let fps = s.comp["fps"].as_f64().unwrap_or(30.0);
                                d.room = (commands::sound_room(&s.project, k, fps, true), commands::sound_room(&s.project, k, fps, false));
                                d.speed = k["speed"].as_f64().unwrap_or(1.0);
                            }
                            Some(d)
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
                    DragKind::Move | DragKind::Copy => d.to_track = row_of(p.y, d.lane),
                    DragKind::Scrub => actions.push(Action::Seek(d.now.clamp(0.0, frames - 1.0))),
                    DragKind::Tension(i, y0) => {
                        // Up bends the segment one way, down the other (Electron's tension drag).
                        let t = (d.start - ((p.y - y0) / 80.0) as f64).clamp(-1.0, 1.0);
                        if let Some(pt) = d.points.get_mut(i) {
                            pt["shape"] = json!("curve");
                            pt["tension"] = json!((t * 100.0).round() / 100.0);
                        }
                        point_edit = Some((d.clip.clone(), d.points.clone()));
                    }
                    DragKind::Pencil => {
                        if let (Some((t, v)), Some(k)) = (point_tv(p), lists[2].1.iter().flat_map(clips).find(|k| k["id"] == d.clip.as_str())) {
                            if let Some((_, len, _)) = curve(s, &k) {
                                let idx = (t / pencil_q).floor() as i64;
                                self.pencil.retain(|(i, _)| *i != idx);
                                self.pencil.push((idx, v));
                                let pts = commands::draw_steps(&d.points, &self.pencil, pencil_q, len, k["loop"] == true);
                                point_edit = Some((d.clip.clone(), pts));
                            }
                        }
                    }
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
        // Trimming a picture clip: the monitor shows the frame at the edge being dragged, as the edit would leave
        // it (the first frame for a start edge, the last for an end), until the drag ends.
        let peek = self.drag.as_ref().filter(|d| trims(d) && !resp.drag_stopped_by(egui::PointerButton::Primary)).and_then(|d| {
            let (st, len) = placed(d, &snap_to);
            let at = |e: f64| snap_to(e + d.now - d.grab, &d.clip);
            let (project, end, sig) = match edge_edit(d, st, len, &at) {
                Some((name, args, end)) => (commands::run_command(&s.project, &name, &args).ok()?.0, end, format!("{name}{args}")),
                None => (s.project.clone(), matches!(d.kind, DragKind::TrimEnd | DragKind::RippleEnd | DragKind::RollEnd), "none".to_string()),
            };
            let comp = project["comps"].as_array()?.iter().find(|c| c["id"] == s.comp["id"])?;
            let k = comp["tracks"].as_array()?.iter().flat_map(clips).find(|k| k["id"] == d.clip.as_str())?;
            let (a, n) = (k["start"].as_f64()?, k["length"].as_f64()?);
            let frame = if end { a + n - 1.0 } else { a };
            Some((project, frame.max(0.0), sig))
        });
        if let Some(p) = peek {
            self.previewing = true;
            actions.push(Action::Preview(Some(p)));
        } else if self.previewing {
            self.previewing = false;
            actions.push(Action::Preview(None));
        }
        if resp.drag_stopped_by(egui::PointerButton::Primary) {
            if let Some(d) = self.drag.take() {
                let (st, len) = placed(&d, &snap_to);
                let lists_for = &lists.iter().find(|(l, _)| *l == d.lane).unwrap().1;
                let df = (d.now - d.grab).round();
                let key = format!("drag:{}:{}", d.clip, s.rev);
                let at = |e: f64| snap_to(e + d.now - d.grab, &d.clip);
                match d.kind {
                    DragKind::Move if st != d.start || d.to_track != d.track => {
                        let mut args = json!({ "clip": d.clip, "start": st });
                        if d.to_track != d.track {
                            args["track"] = lists_for[d.to_track]["id"].clone();
                        }
                        // The rest of the selection in the same lane moves by as much, on its own tracks: one step.
                        actions.push(Action::Merged(d.lane.cmd("move"), args, key.clone()));
                        for h in hits.iter().filter(|h| h.id != d.clip && h.lane == d.lane && multi.contains(&h.id)) {
                            actions.push(Action::Merged(d.lane.cmd("move"), json!({ "clip": h.id, "start": (h.start + st - d.start).max(0.0) }), key.clone()));
                        }
                        actions.push(Action::EndMerge);
                    }
                    DragKind::Copy => {
                        if let Some(k) = clips(&lists_for[d.track]).into_iter().find(|k| k["id"] == d.clip.as_str()) {
                            actions.push(Action::Run("clip.paste".into(), json!({ "track": lists_for[d.to_track]["id"], "start": st, "clip": k })));
                        }
                    }
                    DragKind::Slip if df != 0.0 && d.lane == Lane::Sound => {
                        // The sound's in-point moves against the drag (seconds), never before its start.
                        let k = clips(&lists_for[d.track]).into_iter().find(|k| k["id"] == d.clip.as_str()).unwrap_or_default();
                        let fps = s.comp["fps"].as_f64().unwrap_or(30.0);
                        let inn = (k["in"].as_f64().unwrap_or(0.0) - df / fps * k["speed"].as_f64().unwrap_or(1.0)).max(0.0);
                        actions.push(Action::Run("audio.setClip".into(), json!({ "clip": d.clip, "in": (inn * 1000.0).round() / 1000.0 })));
                    }
                    DragKind::Slip | DragKind::Slide | DragKind::RippleStart | DragKind::RippleEnd | DragKind::RollStart | DragKind::RollEnd | DragKind::TrimStart | DragKind::TrimEnd | DragKind::StretchStart | DragKind::StretchEnd => {
                        if let Some((name, args, _)) = edge_edit(&d, st, len, &at) {
                            actions.push(Action::Run(name, args));
                        }
                    }
                    DragKind::Point(_) | DragKind::Tension(..) | DragKind::Pencil => actions.push(Action::EndMerge),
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
                    let mods = ui.input(|i| i.modifiers);
                    match hit_at(p) {
                        // Blade: cut the clip where clicked.
                        Some(h) if p.y >= body.top() && self.tool == Tool::Blade => {
                            let at = snap_to(f_of(p.x), "").round();
                            if at > h.start && at < h.start + h.length {
                                actions.push(Action::Run(h.lane.cmd("split"), json!({ "clip": h.id, "frame": at })));
                            }
                        }
                        // Shift/Ctrl-click: add the clip to the selection, or take it out.
                        Some(h) if p.y >= body.top() && (mods.shift || mods.command) => {
                            let mut ids = multi.clone();
                            match ids.iter().position(|x| *x == h.id) {
                                Some(i) => {
                                    ids.remove(i);
                                }
                                None => ids.push(h.id.clone()),
                            }
                            self.select_all(ids, actions);
                        }
                        Some(h) if p.y >= body.top() => {
                            self.also.clear();
                            actions.push(Action::Select(Some(h.id.clone())));
                        }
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
        // Double-click a curve point: delete it (a curve keeps one). Right-click: its menu (shape, delete).
        if resp.secondary_clicked() {
            self.point_menu = resp.interact_pointer_pos().and_then(|p| point_at(p).zip(editor.as_ref().map(|e| e.0["id"].as_str().unwrap_or("").to_string()))).map(|(i, c)| (c, i));
        }
        let delete_point = resp.double_clicked();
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
        if resp.secondary_clicked() && !point_deleted && self.point_menu.is_none() {
            let p = resp.interact_pointer_pos();
            self.menu = p.and_then(|p| hit_at(p)).map(|h| (h.id.clone(), h.lane));
            if let Some((id, _)) = &self.menu {
                actions.push(Action::Select(Some(id.clone())));
            }
            // Empty space on a picture track: remember where, for Close gap.
            self.spot = p.filter(|_| self.menu.is_none()).and_then(|p| {
                let row = tops.iter().position(|(y, h)| p.y >= *y && p.y < y + h)?;
                let (lane, ti) = rows.get(row)?;
                (*lane == Lane::Picture).then(|| (lists[0].1[*ti]["id"].as_str().unwrap_or("").to_string(), f_of(p.x).floor()))
            });
        }
        if point_deleted {
            return;
        }
        // Drops: the picture track and frame under the pointer, for bin items dragged here and files dropped
        // on the window (Alt inserts). A marker shows where while something is dragged over the lanes.
        let pointer = ui.input(|i| i.pointer.hover_pos()).filter(|p| lane_r.contains(*p) && p.y > body.top());
        self.drop_spot = pointer.and_then(|p| {
            let row = tops.iter().position(|(y, h)| p.y >= *y && p.y < y + h)?;
            let (lane, ti) = rows.get(row)?;
            (*lane == Lane::Picture).then(|| crate::drops::Spot { track: lists[0].1[*ti]["id"].as_str().unwrap_or("").to_string(), frame: f_of(p.x).floor().max(0.0), insert: ui.input(|i| i.modifiers.alt) })
        });
        let dragging_item = egui::DragAndDrop::has_payload_of_type::<crate::drops::BinItem>(ui.ctx());
        let files_over = ui.input(|i| !i.raw.hovered_files.is_empty());
        if let (Some(spot), true) = (&self.drop_spot, dragging_item || files_over) {
            let x = x_of(spot.frame);
            painter.line_segment([pos2(x, body.top()), pos2(x, body.bottom())], Stroke::new(2.0, if spot.insert { T.warn } else { T.accent }));
            painter.text(pos2(x + 4.0, body.top() + 2.0), egui::Align2::LEFT_TOP, if spot.insert { "insert" } else { "drop" }, egui::FontId::proportional(10.0), T.text);
        }
        if dragging_item && ui.input(|i| i.pointer.any_released()) {
            if let (Some(item), Some(spot)) = (egui::DragAndDrop::take_payload::<crate::drops::BinItem>(ui.ctx()), self.drop_spot.clone()) {
                actions.push(Action::DropItem((*item).clone(), spot));
            }
        }
        let menu = self.menu.clone();
        let spot = self.spot.clone();
        let point_menu = self.point_menu.clone();
        resp.context_menu(|ui| {
            // A curve point: the shape of the segment after it, or delete it.
            if let Some((cid, i)) = &point_menu {
                let k = lists[2].1.iter().flat_map(clips).find(|k| k["id"] == cid.as_str());
                if let Some((pts, _, _)) = k.as_ref().and_then(|k| curve(s, k)) {
                    let shape = pts.get(*i).and_then(|p| p["shape"].as_str()).unwrap_or("linear").to_string();
                    ui.label(egui::RichText::new("The segment after this point").small().color(T.dim));
                    for (sh, tip) in [("linear", "A straight line to the next point"), ("curve", "A bend (Alt-drag the segment to set it)"), ("hold", "Stay until the next point (a step)")] {
                        if ui.selectable_label(shape == sh, sh).on_hover_text(tip).clicked() {
                            let mut pts = pts.clone();
                            if let Some(p) = pts.get_mut(*i) {
                                p["shape"] = json!(sh);
                            }
                            actions.push(Action::Run("auto.setPoints".into(), json!({ "clip": cid, "points": pts })));
                            ui.close();
                        }
                    }
                    if pts.len() > 1 && ui.button("Delete point").clicked() {
                        let mut pts = pts.clone();
                        pts.remove(*i);
                        actions.push(Action::Run("auto.setPoints".into(), json!({ "clip": cid, "points": pts })));
                        ui.close();
                    }
                }
                return;
            }
            let Some((id, lane)) = &menu else {
                if let Some((track, f)) = &spot {
                    if ui.button("Close gap").on_hover_text("Pull the later clips left over this empty space (auto-selected tracks lose the same frames)").clicked() {
                        actions.push(Action::Run("gap.close".into(), json!({ "track": track, "frame": f })));
                        ui.close();
                    }
                }
                if ui.button("Add a marker at the playhead (M)").clicked() {
                    actions.push(Action::Run("marker.add".into(), json!({ "frame": s.frame })));
                    ui.close();
                }
                if ui.button("Add a section here (a bar long)").clicked() {
                    let bar = (timing::frames_per_beat(&s.project["tempo"], s.comp["fps"].as_f64().unwrap_or(30.0)) * s.project["tempo"]["beatsPerBar"].as_f64().unwrap_or(4.0)).round().max(1.0);
                    actions.push(Action::Run("marker.add".into(), json!({ "frame": spot.as_ref().map_or(s.frame, |x| x.1), "length": bar })));
                    ui.close();
                }
                return;
            };
            let clip = json!({ "clip": id });
            if *lane == Lane::Picture {
                ui.menu_button("Colour", |ui| {
                    if let Some(c) = crate::theme::swatches(ui) {
                        let key = format!("colour:{}", s.rev);
                        for k in self.selection(s).into_iter().filter(|k| lane_of(s, k) == Lane::Picture) {
                            actions.push(Action::Merged("clip.set".into(), json!({ "clip": k, "color": c }), key.clone()));
                        }
                        actions.push(Action::EndMerge);
                        ui.close();
                    }
                });
            }
            if matches!(lane, Lane::Picture | Lane::Sound) && ui.button("Link / unlink picture and sound (Ctrl+L)").clicked() {
                actions.push(Action::ToggleLink(id.clone()));
                ui.close();
            }
            if ui.button("Split at the playhead (Ctrl+K)").clicked() {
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
                // A nested comp: open it to edit it.
                let nested = find_clip(s, id).and_then(|(_, _, k)| k["sources"].as_array()?.iter().find_map(|x| x["comp"].as_str().map(str::to_string)));
                if let Some(c) = nested {
                    if ui.button("Open comp").clicked() {
                        actions.push(Action::OpenNested(c));
                        ui.close();
                    }
                }
                // A group (a clip of a comp nothing else uses): its tracks come back in its place.
                if commands::group_of(&s.project, id).ok().flatten().is_some() && ui.button("Ungroup").on_hover_text("Put the group's tracks back in its place (its chain goes)").clicked() {
                    actions.push(Action::Run("track.ungroup".into(), clip.clone()));
                    actions.push(Action::Select(None));
                    ui.close();
                }
                let k = find_clip(s, id).map(|(_, _, k)| k.clone()).unwrap_or_default();
                if k["kind"] == "mosh" && k["sources"].as_array().is_some_and(|x| x.len() > 1) && ui.button("Break apart").on_hover_text("One media clip per source, on this track and new tracks below; the chain stays on the first").clicked() {
                    actions.push(Action::Run("clip.breakApart".into(), clip.clone()));
                    ui.close();
                }
                // Takes: use one (or the comp seed), or forget one.
                if let Some(takes) = k["takes"].as_array().filter(|t| !t.is_empty()) {
                    ui.menu_button(format!("Takes ({})", takes.len()), |ui| {
                        if ui.selectable_label(k.get("seed").is_none_or(Value::is_null), "comp seed").clicked() {
                            actions.push(Action::Run("clip.take".into(), json!({ "clip": id, "clear": true })));
                            ui.close();
                        }
                        for (i, t) in takes.iter().enumerate() {
                            ui.horizontal(|ui| {
                                if ui.selectable_label(k["seed"] == *t, format!("take {} · seed {t}", i + 1)).clicked() {
                                    actions.push(Action::Run("clip.take".into(), json!({ "clip": id, "seed": t })));
                                    ui.close();
                                }
                                if ui.small_button("forget").clicked() {
                                    actions.push(Action::Run("clip.take".into(), json!({ "clip": id, "forget": t })));
                                    ui.close();
                                }
                            });
                        }
                    });
                }
                // Codec mosh: the video's keyframes dropped, or the next clip spliced in without its keyframe.
                if find_clip(s, id).is_some_and(|(_, _, k)| crate::codecmosh::can(s, k)) {
                    if ui.button("Codec mosh: drop keyframes").on_hover_text("Render the clip with its keyframes left out: each new shot smears the last one's pixels").clicked() {
                        actions.push(Action::CodecMosh(id.clone(), false));
                        ui.close();
                    }
                    let next = crate::codecmosh::next_of(s, id).is_some();
                    if ui.add_enabled(next, egui::Button::new("Codec mosh: into next clip")).on_hover_text("The next clip's motion moves this clip's last picture (needs a video clip right after it)").clicked() {
                        actions.push(Action::CodecMosh(id.clone(), true));
                        ui.close();
                    }
                }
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

#[cfg(test)]
mod clipboard_tests {
    use super::*;

    #[test]
    fn copied_clips_of_every_kind_survive_the_clipboard() {
        let clips = vec![
            Copied { off: 0.0, dt: 0, lane: Lane::Picture, clip: json!({ "id": "a", "start": 10, "length": 20 }), pattern: None },
            Copied { off: 5.0, dt: 1, lane: Lane::Sound, clip: json!({ "id": "b", "media": "m", "start": 15, "length": 30 }), pattern: None },
            Copied { off: 8.0, dt: 0, lane: Lane::Auto, clip: json!({ "id": "c", "pattern": "p" }), pattern: Some(json!({ "id": "p", "length": 4, "points": [] })) },
        ];
        assert_eq!(clips_from_text(&clips_to_text(&clips)), Some(clips));
    }

    #[test]
    fn clips_copied_by_an_older_build_are_picture_clips() {
        let got = clips_from_text(r#"{"moshpit":"clips","clips":[[0,0,{"id":"a"}],[12,1,{"id":"b"}]]}"#).unwrap();
        assert!(got.iter().all(|c| c.lane == Lane::Picture && c.pattern.is_none()));
        assert_eq!(got[1].off, 12.0);
        assert_eq!(got[1].dt, 1);
    }

    #[test]
    fn other_text_is_neither_clips_nor_effects() {
        for t in ["hello", "{}", r#"{"moshpit":"clips","clips":[]}"#, r#"{"moshpit":"effects","effects":[{"no":"type"}]}"#] {
            assert!(clips_from_text(t).is_none(), "{t}");
            assert!(effects_from_text(t).is_none(), "{t}");
        }
        let fx = vec![json!({ "id": "fx1", "type": "rgb", "params": { "amount": 3 } })];
        assert_eq!(effects_from_text(&effects_to_text(&fx)), Some(fx.clone()));
        // Effects aren't clips and clips aren't effects.
        assert!(clips_from_text(&effects_to_text(&fx)).is_none());
    }
}
/// The scroll after zooming from `ppf` to `to` pixels a frame in a view `width` wide: the playhead stays where it
/// is on screen (in the middle if it was out of view); `pointer` (x in the view) keeps the frame under it instead.
pub fn zoom_scroll(scroll: f64, ppf: f32, to: f32, width: f32, playhead: f64, pointer: Option<f32>) -> f64 {
    let (at, x) = match pointer {
        Some(x) => (scroll + (x / ppf) as f64, x),
        None => {
            let x = ((playhead - scroll) * ppf as f64) as f32;
            (playhead, if (0.0..=width).contains(&x) { x } else { width / 2.0 })
        }
    };
    (at - (x / to) as f64).max(0.0)
}

#[cfg(test)]
mod zoom_tests {
    use super::zoom_scroll;
    #[test]
    fn zoom_keeps_the_playhead_in_place() {
        // The playhead at frame 100, 200 px into a 1000 px view at 2 px a frame: still 200 px in at 8 px a frame.
        let s = zoom_scroll(0.0, 2.0, 8.0, 1000.0, 100.0, None);
        assert!(((100.0 - s) * 8.0 - 200.0).abs() < 1e-3);
        // Out of view: it comes to the middle.
        let s = zoom_scroll(0.0, 2.0, 4.0, 1000.0, 5000.0, None);
        assert!(((5000.0 - s) * 4.0 - 500.0).abs() < 1e-3);
        // Around the pointer: the frame under it stays.
        let s = zoom_scroll(50.0, 2.0, 4.0, 1000.0, 0.0, Some(300.0));
        assert!(((200.0 - s) * 4.0 - 300.0).abs() < 1e-3);
    }
}

//! The project as the engine reads it. Every struct keeps the fields it doesn't model in `extra`, so a file
//! loads and saves without losing anything the TypeScript app wrote (automation, triggers, graphs, transitions…).

use crate::jsnum;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

pub type Obj = Map<String, Value>;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Project {
    /// The comp the app opens on and exports by default.
    pub main_comp: String,
    pub media: Vec<MediaItem>,
    pub comps: Vec<Comp>,
    pub tempo: Tempo,
    #[serde(default)]
    pub markers: Vec<Value>,
    /// Automation curves by id (shared by linked automation clips).
    #[serde(default)]
    pub patterns: Obj,
    /// MIDI/OSC mappings.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub controls: Option<Vec<Value>>,
}

impl Project {
    pub fn comp(&self, id: &str) -> Option<&Comp> {
        self.comps.iter().find(|c| c.id == id)
    }
    pub fn media(&self, id: &str) -> Option<&MediaItem> {
        self.media.iter().find(|m| m.id == id)
    }
    pub fn main(&self) -> &Comp {
        self.comp(&self.main_comp).unwrap_or(&self.comps[0])
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Tempo {
    #[serde(serialize_with = "jsnum::ser")]
    pub bpm: f64,
    /// Seconds from frame 0 to the first downbeat.
    #[serde(serialize_with = "jsnum::ser")]
    pub offset: f64,
    #[serde(rename = "beatsPerBar", serialize_with = "jsnum::ser")]
    pub beats_per_bar: f64,
}

impl Default for Tempo {
    fn default() -> Self {
        Tempo { bpm: 120.0, offset: 0.0, beats_per_bar: 4.0 }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct MediaItem {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub hash: String,
    #[serde(default, serialize_with = "jsnum::ser")]
    pub width: f64,
    #[serde(default, serialize_with = "jsnum::ser")]
    pub height: f64,
    #[serde(default)]
    pub origin: String,
    /// Absolute in memory; project-relative in the file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// fps, duration (seconds), frames, hasAudio.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub video: Option<Obj>,
    /// audio, resample, live, generator, codecMosh…
    #[serde(flatten)]
    pub extra: Obj,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Comp {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(serialize_with = "jsnum::ser")]
    pub fps: f64,
    #[serde(serialize_with = "jsnum::ser")]
    pub frames: f64,
    #[serde(serialize_with = "jsnum::ser")]
    pub long_side: f64,
    pub aspect: String,
    pub background: String,
    #[serde(serialize_with = "jsnum::ser")]
    pub seed: f64,
    /// tracks[0] is the top track: it composites last.
    pub tracks: Vec<Track>,
    /// Runs on the composite of all tracks.
    #[serde(default)]
    pub final_chain: Vec<EffectInstance>,
    #[serde(default)]
    pub audio: Vec<Value>,
    #[serde(default)]
    pub automation: Vec<Value>,
    /// group, finalGraph, triggers, macros…
    #[serde(flatten)]
    pub extra: Obj,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Track {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default = "normal")]
    pub blend: String,
    #[serde(default = "one", serialize_with = "jsnum::ser")]
    pub opacity: f64,
    #[serde(default)]
    pub mute: bool,
    #[serde(default)]
    pub solo: bool,
    pub clips: Vec<Clip>,
    /// The track's insert (absent in older files).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chain: Option<Vec<EffectInstance>>,
    /// locked, autoSelect, frozen, return, sends…
    #[serde(flatten)]
    pub extra: Obj,
}

fn normal() -> String {
    "normal".into()
}
fn one() -> f64 {
    1.0
}
fn mosh() -> String {
    "mosh".into()
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Clip {
    pub id: String,
    /// "media" (one source and a chain) or "mosh" (several sources, a base mix, a chain).
    #[serde(default = "mosh")]
    pub kind: String,
    #[serde(serialize_with = "jsnum::ser")]
    pub start: f64,
    #[serde(serialize_with = "jsnum::ser")]
    pub length: f64,
    #[serde(default)]
    pub sources: Vec<ClipSource>,
    #[serde(default)]
    pub base: Obj,
    #[serde(default)]
    pub chain: Vec<EffectInstance>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disabled: Option<bool>,
    /// The clip's own seed (absent: the comp's).
    #[serde(default, skip_serializing_if = "Option::is_none", serialize_with = "jsnum::ser_opt")]
    pub seed: Option<f64>,
    /// graph, transition, speed, reverse, end, takes, link, color, baseAnim…
    #[serde(flatten)]
    pub extra: Obj,
}

/// A media item, another comp, or (mosh clips) the tracks below. `in` is seconds into a video, frames into a comp.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct ClipSource {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comp: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub below: Option<bool>,
    #[serde(rename = "in", default, skip_serializing_if = "Option::is_none", serialize_with = "jsnum::ser_opt")]
    pub in_: Option<f64>,
    #[serde(flatten)]
    pub extra: Obj,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct EffectInstance {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default = "yes")]
    pub on: bool,
    #[serde(default)]
    pub params: Obj,
    #[serde(default)]
    pub seed_mode: SeedMode,
    /// RNG key. Absent → id. "<index>:<type>" for instances imported from the prototype.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seed_key: Option<String>,
    /// LFO animators by param name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anim: Option<Value>,
    #[serde(flatten)]
    pub extra: Obj,
}

fn yes() -> bool {
    true
}

impl EffectInstance {
    /// The key its RNG is seeded with.
    pub fn rng_key(&self) -> &str {
        self.seed_key.as_deref().unwrap_or(&self.id)
    }
}

/// How an instance's randomness changes over time. `kind`: fixed, everyFrame, everyN (`n`), everyBeat,
/// everyBar, onset (`track`), everyLoop, index (`i`, what the musical modes resolve to for one frame).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct SeedMode {
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none", serialize_with = "jsnum::ser_opt")]
    pub n: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none", serialize_with = "jsnum::ser_opt")]
    pub i: Option<f64>,
    #[serde(flatten)]
    pub extra: Obj,
}

impl Default for SeedMode {
    fn default() -> Self {
        SeedMode::fixed()
    }
}

impl SeedMode {
    pub fn fixed() -> Self {
        SeedMode { kind: "fixed".into(), n: None, i: None, extra: Obj::new() }
    }
    pub fn of(kind: &str) -> Self {
        SeedMode { kind: kind.into(), ..SeedMode::fixed() }
    }

    /// The frame seed index that goes into the RNG at a comp frame (`seedIndexFor`). The musical modes
    /// resolve to `index` before rendering; unresolved, they hold like fixed.
    pub fn seed_index(&self, frame: f64) -> f64 {
        match self.kind.as_str() {
            "everyFrame" => frame,
            "everyN" => {
                let n = js_round(self.n.unwrap_or(1.0)).max(1.0);
                (frame / n).floor()
            }
            "index" => self.i.unwrap_or(0.0),
            _ => 0.0,
        }
    }
}

/// JavaScript's Math.round: halves round up (towards +∞).
pub fn js_round(v: f64) -> f64 {
    let r = v.floor();
    if v - r >= 0.5 { r + 1.0 } else { r }
}

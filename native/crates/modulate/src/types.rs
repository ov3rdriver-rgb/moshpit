//! The timeline as the renderer and automation read it (timeline.ts, automation.ts, graph.ts, triggers.ts):
//! every part typed, read from a loaded `model::Project`. Rendering never writes back to the file; automation
//! works on copies of these.

use model::{ClipSource, EffectInstance, Obj};
use serde::Deserialize;
use std::collections::HashMap;

pub use model::Tempo;

fn one() -> f64 {
    1.0
}
fn normal() -> String {
    "normal".into()
}
fn mosh() -> String {
    "mosh".into()
}

/// The timeline part of a project: what the engine needs to render any comp.
#[derive(Deserialize, Clone, Debug)]
pub struct Timeline {
    pub media: Vec<Media>,
    pub comps: Vec<Comp>,
    #[serde(default)]
    pub tempo: Tempo,
    #[serde(default)]
    pub markers: Vec<Marker>,
    #[serde(default)]
    pub patterns: HashMap<String, Pattern>,
}

impl Timeline {
    /// The timeline of a loaded project.
    pub fn of(p: &model::Project) -> Result<Timeline, String> {
        let v = serde_json::to_value(p).map_err(|e| e.to_string())?;
        serde_json::from_value(v).map_err(|e| format!("timeline: {e}"))
    }
    /// The timeline as the app's monitor plays it: an effect whose Show mask is ticked draws its mask
    /// (`engine::mask::view`). Every other render (exports, stills, frozen tracks, the command line) leaves it off.
    pub fn mask_views(self) -> Timeline {
        let mut tl = self;
        fn view<'a>(chain: impl Iterator<Item = &'a mut EffectInstance>) {
            for fx in chain {
                if fx.params.get("maskShow").and_then(|v| v.as_bool()) == Some(true) {
                    fx.params.insert("maskView".into(), true.into());
                }
            }
        }
        for c in &mut tl.comps {
            view(c.final_chain.iter_mut());
            if let Some(g) = &mut c.final_graph {
                view(g.chains_mut().flatten());
            }
            for t in &mut c.tracks {
                if let Some(ch) = &mut t.chain {
                    view(ch.iter_mut());
                }
                for k in &mut t.clips {
                    view(k.chain.iter_mut());
                    if let Some(g) = &mut k.graph {
                        view(g.chains_mut().flatten());
                    }
                }
            }
        }
        tl
    }
    pub fn comp(&self, id: &str) -> Option<&Comp> {
        self.comps.iter().find(|c| c.id == id)
    }
    pub fn media(&self, id: &str) -> Option<&Media> {
        self.media.iter().find(|m| m.id == id)
    }
}

#[derive(Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct VideoMeta {
    pub fps: f64,
    /// Seconds.
    pub duration: f64,
    #[serde(default)]
    pub frames: f64,
    #[serde(default)]
    pub has_audio: bool,
}

#[derive(Deserialize, Clone, Debug)]
pub struct GeneratorSpec {
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub params: Obj,
    #[serde(default)]
    pub anim: Option<serde_json::Map<String, serde_json::Value>>,
}

#[derive(Deserialize, Clone, Debug)]
pub struct Media {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub hash: String,
    #[serde(default)]
    pub width: f64,
    #[serde(default)]
    pub height: f64,
    #[serde(default)]
    pub origin: String,
    #[serde(default)]
    pub path: Option<String>,
    #[serde(default)]
    pub video: Option<VideoMeta>,
    #[serde(default)]
    pub audio: Option<serde_json::Value>,
    #[serde(default)]
    pub generator: Option<GeneratorSpec>,
    /// A motion comp's document (origin "motion"): { project: EffectCraft project JSON, dir?: folder footage paths
    /// are read from }.
    #[serde(default)]
    pub motion: Option<serde_json::Value>,
    /// A motion comp's automation at the frame drawn (`motion_at`): what each driven property gets.
    #[serde(skip)]
    pub motion_drive: Vec<MotionDrive>,
}

/// One automated property of a motion comp at a frame: its key (`mo:layer:prop:dim`), a curve's value (0–1)
/// if one sets it, and what audio followers add.
#[derive(Clone, Debug, PartialEq)]
pub struct MotionDrive {
    pub key: String,
    pub set: Option<f64>,
    pub add: f64,
}

#[derive(Deserialize, Clone, Debug)]
pub struct Marker {
    #[serde(default)]
    pub id: String,
    pub frame: f64,
    #[serde(default)]
    pub name: String,
}

#[derive(Deserialize, Clone, Debug, PartialEq)]
pub struct CurvePoint {
    pub t: f64,
    pub v: f64,
    #[serde(default = "linear")]
    pub shape: String,
    #[serde(default)]
    pub tension: f64,
}
fn linear() -> String {
    "linear".into()
}

#[derive(Deserialize, Clone, Debug, PartialEq)]
pub struct Pattern {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub length: f64,
    #[serde(default)]
    pub points: Vec<CurvePoint>,
}

/// An LFO animator (lfo.ts); missing fields take defaultLfo's values.
#[derive(Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Lfo {
    pub shape: String,
    pub rate: f64,
    pub sync: String,
    pub min: f64,
    pub max: f64,
    pub phase: f64,
    pub chance: f64,
    pub from: f64,
    pub to: f64,
}

impl Default for Lfo {
    fn default() -> Self {
        Lfo { shape: "sine".into(), rate: 1.0, sync: "clip".into(), min: 0.0, max: 1.0, phase: 0.0, chance: 1.0, from: 0.0, to: 1.0 }
    }
}

/// LFO animators by param, in the order the file lists them.
pub type Anims = Vec<(String, Lfo)>;

/// Parse an `anim` object ({param: Lfo}) as stored on effect instances, clips and generators.
pub fn anims_of(v: Option<&serde_json::Value>) -> Anims {
    let Some(o) = v.and_then(|v| v.as_object()) else { return vec![] };
    o.iter().filter_map(|(k, l)| serde_json::from_value::<Lfo>(l.clone()).ok().map(|l| (k.clone(), l))).collect()
}

fn de_anims<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Anims, D::Error> {
    let v = Option::<serde_json::Value>::deserialize(d)?;
    Ok(anims_of(v.as_ref()))
}

#[derive(Deserialize, Clone, Debug, PartialEq)]
pub struct Transition {
    #[serde(rename = "type")]
    pub kind: String,
    pub length: f64,
    #[serde(default)]
    pub dir: Option<String>,
}

/// What a graph source node reads: a media item or comp, the tracks below, or (final graphs) the composite.
#[derive(Deserialize, Clone, Debug, Default, PartialEq)]
pub struct NodeSource {
    #[serde(default)]
    pub media: Option<String>,
    #[serde(default)]
    pub comp: Option<String>,
    #[serde(default)]
    pub below: Option<bool>,
    #[serde(default)]
    pub composite: Option<bool>,
    #[serde(rename = "in", default)]
    pub in_: Option<f64>,
}

impl NodeSource {
    pub fn of(s: &ClipSource) -> NodeSource {
        NodeSource { media: s.media.clone(), comp: s.comp.clone(), below: s.below, composite: None, in_: s.in_ }
    }
    pub fn is_below(&self) -> bool {
        self.below == Some(true)
    }
    pub fn is_composite(&self) -> bool {
        self.composite == Some(true)
    }
}

#[derive(Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct GraphNode {
    pub id: String,
    pub kind: String,
    #[serde(default)]
    pub source: Option<NodeSource>,
    #[serde(default)]
    pub linked: bool,
    #[serde(default)]
    pub base: Option<Obj>,
    #[serde(default, deserialize_with = "de_anims")]
    pub base_anim: Anims,
    #[serde(default)]
    pub chain: Option<Vec<EffectInstance>>,
    #[serde(default)]
    pub blend: Option<String>,
    #[serde(default)]
    pub opacity: Option<f64>,
    #[serde(default)]
    pub key: Option<String>,
    #[serde(default)]
    pub frames: Option<f64>,
}

#[derive(Deserialize, Clone, Debug)]
pub struct Edge {
    pub from: String,
    pub to: String,
    pub port: usize,
}

#[derive(Deserialize, Clone, Debug)]
pub struct Graph {
    pub nodes: Vec<GraphNode>,
    #[serde(default)]
    pub edges: Vec<Edge>,
}

impl Graph {
    /// Ids feeding a node, by port (holes are unconnected ports).
    pub fn inputs_of(&self, id: &str) -> Vec<Option<String>> {
        let mut out: Vec<Option<String>> = Vec::new();
        for e in self.edges.iter().filter(|e| e.to == id) {
            if out.len() <= e.port {
                out.resize(e.port + 1, None);
            }
            out[e.port] = Some(e.from.clone());
        }
        out
    }
    pub fn node(&self, id: &str) -> Option<&GraphNode> {
        self.nodes.iter().find(|n| n.id == id)
    }
    /// The chains the graph holds itself (linked stacks run the owner's chain).
    pub fn chains(&self) -> impl Iterator<Item = &Vec<EffectInstance>> {
        self.nodes.iter().filter(|n| n.kind == "stack" && !n.linked).filter_map(|n| n.chain.as_ref())
    }
    pub fn chains_mut(&mut self) -> impl Iterator<Item = &mut Vec<EffectInstance>> {
        self.nodes.iter_mut().filter(|n| n.kind == "stack" && !n.linked).map(|n| n.chain.get_or_insert_with(Vec::new))
    }
    /// The graph's source nodes' sources as clip sources (the composite left out), in node order.
    pub fn sources(&self) -> Vec<ClipSource> {
        self.nodes
            .iter()
            .filter(|n| n.kind == "source")
            .filter_map(|n| n.source.as_ref())
            .filter(|s| !s.is_composite())
            .map(|s| ClipSource { media: s.media.clone(), comp: s.comp.clone(), below: s.below, in_: s.in_, extra: Obj::new() })
            .collect()
    }
}

#[derive(Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Clip {
    pub id: String,
    #[serde(default = "mosh")]
    pub kind: String,
    pub start: f64,
    pub length: f64,
    #[serde(default)]
    pub sources: Vec<ClipSource>,
    #[serde(default)]
    pub base: Obj,
    #[serde(default)]
    pub chain: Vec<EffectInstance>,
    #[serde(default)]
    pub disabled: bool,
    #[serde(default, deserialize_with = "de_anims")]
    pub base_anim: Anims,
    #[serde(default)]
    pub graph: Option<Graph>,
    /// Set only while rendering, by a resample trigger.
    #[serde(default)]
    pub resample_from: Option<f64>,
    #[serde(default)]
    pub speed: Option<f64>,
    #[serde(default)]
    pub reverse: bool,
    #[serde(default)]
    pub end: Option<String>,
    #[serde(default)]
    pub transition: Option<Transition>,
    #[serde(default)]
    pub seed: Option<f64>,
    #[serde(default)]
    pub takes: Vec<f64>,
    /// Shared with the audio clip carrying this clip's sound.
    #[serde(default)]
    pub link: Option<String>,
}

impl Clip {
    /// The clip's sources: its own, plus any its graph's extra source nodes read.
    pub fn all_sources(&self) -> Vec<ClipSource> {
        let mut s = self.sources.clone();
        if let Some(g) = &self.graph {
            s.extend(g.sources());
        }
        s
    }
    /// Every effect chain the clip has: its own, plus its graph's stacks.
    pub fn chains(&self) -> Vec<&Vec<EffectInstance>> {
        let mut v = vec![&self.chain];
        if let Some(g) = &self.graph {
            v.extend(g.chains());
        }
        v
    }
    pub fn live_at(&self, f: f64) -> bool {
        !self.disabled && f >= self.start && f < self.start + self.length
    }
}

#[derive(Deserialize, Clone, Debug)]
pub struct Frozen {
    pub media: String,
    pub from: f64,
    pub to: f64,
}

#[derive(Deserialize, Clone, Debug)]
pub struct Track {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default = "normal")]
    pub blend: String,
    #[serde(default = "one")]
    pub opacity: f64,
    #[serde(default)]
    pub mute: bool,
    #[serde(default)]
    pub solo: bool,
    pub clips: Vec<Clip>,
    #[serde(default)]
    pub chain: Option<Vec<EffectInstance>>,
    #[serde(default)]
    pub frozen: Option<Frozen>,
    #[serde(rename = "return", default)]
    pub is_return: bool,
    #[serde(default)]
    pub sends: Obj,
}

impl Track {
    pub fn insert(&self) -> &[EffectInstance] {
        self.chain.as_deref().unwrap_or(&[])
    }
    /// How much of the track goes to a return (0–1).
    pub fn send_level(&self, ret: &str) -> f64 {
        self.sends.get(ret).and_then(|v| v.as_f64()).unwrap_or(0.0).clamp(0.0, 1.0)
    }
    /// The clip live at a frame (disabled clips don't count).
    pub fn clip_at(&self, f: f64) -> Option<&Clip> {
        self.clips.iter().find(|c| c.live_at(f))
    }
    /// The transition into `clip`: the clip ending where it starts, if that one carries a transition.
    pub fn transition_into(&self, clip: &Clip) -> Option<(&Clip, &Transition)> {
        self.clips
            .iter()
            .find(|k| k.id != clip.id && !k.disabled && k.transition.is_some() && k.start + k.length == clip.start)
            .map(|k| (k, k.transition.as_ref().unwrap()))
    }
}

#[derive(Deserialize, Clone, Debug)]
pub struct AudioClip {
    pub id: String,
    pub start: f64,
    pub length: f64,
    pub media: String,
    #[serde(rename = "in", default)]
    pub in_: f64,
    #[serde(default = "one")]
    pub gain: f64,
    #[serde(default, rename = "fadeIn")]
    pub fade_in: Option<f64>,
    #[serde(default, rename = "fadeOut")]
    pub fade_out: Option<f64>,
    /// The fades' shapes, -1 to 1 (none: a straight line); native only.
    #[serde(default, rename = "fadeInCurve")]
    pub fade_in_curve: Option<f64>,
    #[serde(default, rename = "fadeOutCurve")]
    pub fade_out_curve: Option<f64>,
    #[serde(default)]
    pub speed: Option<f64>,
    #[serde(default)]
    pub reverse: bool,
    /// Shared with the picture clip whose sound this is.
    #[serde(default)]
    pub link: Option<String>,
}

#[derive(Deserialize, Clone, Debug)]
pub struct AudioTrack {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default = "one")]
    pub gain: f64,
    #[serde(default)]
    pub mute: bool,
    #[serde(default)]
    pub solo: bool,
    #[serde(default)]
    pub clips: Vec<AudioClip>,
}

/// What an automation clip drives.
#[derive(Clone, Debug, PartialEq)]
pub struct AutoTarget {
    pub effect: Option<String>,
    pub base: Option<String>,
    pub track: Option<String>,
    /// "opacity" or "send" (to the return `to`).
    pub prop: Option<String>,
    pub to: Option<String>,
    pub media: Option<String>,
    /// The comp macro (`macro` in the file).
    pub macro_: Option<String>,
    /// A knob of the comp's look (native: React, Chaos, Dry/wet, ...).
    pub look: Option<String>,
    pub param: Option<String>,
}

impl<'de> Deserialize<'de> for AutoTargetWire {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let v = serde_json::Value::deserialize(d)?;
        let s = |k: &str| v.get(k).and_then(|x| x.as_str()).map(String::from);
        Ok(AutoTargetWire(AutoTarget {
            effect: s("effect"),
            base: s("base"),
            track: s("track"),
            prop: s("prop"),
            to: s("to"),
            media: s("media"),
            macro_: s("macro"),
            look: s("look"),
            param: s("param"),
        }))
    }
}

/// `macro` is a Rust keyword: targets are read through this.
pub struct AutoTargetWire(pub AutoTarget);

fn de_target<'de, D: serde::Deserializer<'de>>(d: D) -> Result<AutoTarget, D::Error> {
    Ok(AutoTargetWire::deserialize(d)?.0)
}

impl AutoTarget {
    /// targetKey: one string per distinct target.
    pub fn key(&self) -> String {
        if let Some(m) = &self.macro_ {
            format!("macro:{m}")
        } else if let Some(k) = &self.look {
            format!("look:{k}")
        } else if let Some(t) = &self.track {
            if self.prop.as_deref() == Some("send") {
                format!("send:{t}:{}", self.to.as_deref().unwrap_or(""))
            } else {
                format!("track:{t}")
            }
        } else if let Some(b) = &self.base {
            format!("base:{b}:{}", self.param.as_deref().unwrap_or(""))
        } else if let Some(m) = &self.media {
            format!("gen:{m}:{}", self.param.as_deref().unwrap_or(""))
        } else {
            format!("fx:{}:{}", self.effect.as_deref().unwrap_or(""), self.param.as_deref().unwrap_or(""))
        }
    }
    pub fn effect(id: &str, param: &str) -> AutoTarget {
        AutoTarget { effect: Some(id.into()), param: Some(param.into()), ..AutoTarget::none() }
    }
    pub fn base(id: &str, param: &str) -> AutoTarget {
        AutoTarget { base: Some(id.into()), param: Some(param.into()), ..AutoTarget::none() }
    }
    fn none() -> AutoTarget {
        AutoTarget { effect: None, base: None, track: None, prop: None, to: None, media: None, macro_: None, look: None, param: None }
    }
}

#[derive(Deserialize, Clone, Debug)]
pub struct AudioDrive {
    pub track: String,
    pub feature: String,
    pub amount: f64,
    pub attack: f64,
    pub release: f64,
    #[serde(default)]
    pub invert: bool,
}

#[derive(Deserialize, Clone, Debug)]
pub struct AutoClip {
    #[serde(default)]
    pub id: String,
    pub start: f64,
    pub length: f64,
    #[serde(deserialize_with = "de_target")]
    pub target: AutoTarget,
    pub kind: String,
    #[serde(default)]
    pub pattern: Option<String>,
    #[serde(default)]
    pub offset: Option<f64>,
    #[serde(default, rename = "loop")]
    pub loop_: Option<bool>,
    #[serde(default)]
    pub audio: Option<AudioDrive>,
}

#[derive(Deserialize, Clone, Debug)]
pub struct AutoTrack {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub mute: bool,
    #[serde(default)]
    pub clips: Vec<AutoClip>,
}

#[derive(Deserialize, Clone, Debug)]
pub struct MacroMap {
    #[serde(deserialize_with = "de_target")]
    pub target: AutoTarget,
    pub lo: f64,
    pub hi: f64,
}

#[derive(Deserialize, Clone, Debug)]
pub struct Macro {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub value: f64,
    #[serde(default)]
    pub maps: Vec<MacroMap>,
}

#[derive(Deserialize, Clone, Debug)]
pub struct Trigger {
    pub id: String,
    #[serde(default)]
    pub on: bool,
    pub source: String,
    #[serde(default)]
    pub track: Option<String>,
    #[serde(default = "one")]
    pub every: f64,
    #[serde(default = "one")]
    pub chance: f64,
    pub action: String,
    #[serde(default)]
    pub effect: Option<String>,
    #[serde(default)]
    pub clip: Option<String>,
    #[serde(default)]
    pub recipes: Option<Vec<String>>,
    #[serde(default)]
    pub hold: Option<f64>,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Comp {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub group: bool,
    pub fps: f64,
    pub frames: f64,
    pub long_side: f64,
    pub aspect: String,
    pub background: String,
    pub seed: f64,
    /// tracks[0] is the top track: it composites last.
    pub tracks: Vec<Track>,
    #[serde(default)]
    pub final_chain: Vec<EffectInstance>,
    #[serde(default)]
    pub final_graph: Option<Graph>,
    #[serde(default)]
    pub audio: Vec<AudioTrack>,
    #[serde(default)]
    pub automation: Vec<AutoTrack>,
    #[serde(default)]
    pub triggers: Vec<Trigger>,
    #[serde(default)]
    pub macros: Vec<Macro>,
    /// The comp's look knobs (native), 0–1 each; absent knobs sit at their defaults (`look::KNOBS`).
    #[serde(default)]
    pub look: Option<Obj>,
}

impl Comp {
    /// Tracks that render: unmuted, and only soloed ones when any track is soloed.
    pub fn live_tracks(&self) -> Vec<&Track> {
        let solo = self.tracks.iter().any(|t| t.solo);
        self.tracks.iter().filter(|t| !t.mute && (!solo || t.solo)).collect()
    }
    pub fn clip(&self, id: &str) -> Option<&Clip> {
        self.tracks.iter().flat_map(|t| &t.clips).find(|k| k.id == id)
    }
    pub fn clip_mut(&mut self, id: &str) -> Option<&mut Clip> {
        self.tracks.iter_mut().flat_map(|t| &mut t.clips).find(|k| k.id == id)
    }
    pub fn track(&self, id: &str) -> Option<&Track> {
        self.tracks.iter().find(|t| t.id == id)
    }
    /// Every effect instance (compEffects): final chain and graph, then each track's insert and its clips' chains
    /// and graph stacks.
    pub fn effects(&self) -> Vec<&EffectInstance> {
        let mut out: Vec<&EffectInstance> = self.final_chain.iter().collect();
        if let Some(g) = &self.final_graph {
            out.extend(g.chains().flatten());
        }
        for t in &self.tracks {
            out.extend(t.insert());
            for k in &t.clips {
                out.extend(k.chains().into_iter().flatten());
            }
        }
        out
    }
    /// The same instances, mutably, in the same order.
    pub fn effects_mut(&mut self) -> Vec<&mut EffectInstance> {
        let mut out: Vec<&mut EffectInstance> = self.final_chain.iter_mut().collect();
        if let Some(g) = &mut self.final_graph {
            out.extend(g.chains_mut().flatten());
        }
        for t in &mut self.tracks {
            out.extend(t.chain.get_or_insert_with(Vec::new).iter_mut());
            for k in &mut t.clips {
                out.extend(k.chain.iter_mut());
                if let Some(g) = &mut k.graph {
                    out.extend(g.chains_mut().flatten());
                }
            }
        }
        out
    }
}

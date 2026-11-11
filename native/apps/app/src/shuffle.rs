//! Rolling the dice and A/B (Photism-style performance keys): roll fresh settings for a clip's effects (X), roll
//! the comp's look (Shift+X), swap back to the look before the last change (Q), with an optional morph: the knobs
//! glide to the new look over a set time (one undo step), rather than cutting.
//!
//! A look here is the comp's look knobs plus every setting of one chain (a clip's, or the comp's final chain).

use crate::Snap;
use engine::params::{Kind, num_value};
use serde_json::{Map, Value, json};

/// The comp's look and one chain's settings.
#[derive(Clone, Debug, PartialEq)]
pub struct State {
    pub comp: Value,
    /// Look knobs (key → value; absent: the default).
    pub look: Map<String, Value>,
    /// (effect id, param key, value) for every param of the chain.
    pub params: Vec<(String, String, Value)>,
}

/// The chain a roll works on: the target clip's (selected, else the top one under the playhead), else the comp's
/// final chain.
pub fn chain_of(s: &Snap) -> Vec<Value> {
    if let Some(id) = crate::variations::target_clip(s) {
        if let Some(k) = s.comp["tracks"].as_array().into_iter().flatten().flat_map(|t| t["clips"].as_array().into_iter().flatten()).find(|k| k["id"] == id.as_str()) {
            return k["chain"].as_array().cloned().unwrap_or_default();
        }
    }
    s.comp["finalChain"].as_array().cloned().unwrap_or_default()
}

/// What the comp looks like now (the chain `chain_of` picks).
pub fn capture(s: &Snap) -> State {
    capture_chain(s, &chain_of(s))
}

fn capture_chain(s: &Snap, chain: &[Value]) -> State {
    let mut params = vec![];
    for fx in chain {
        let Some(def) = engine::effects::effect(fx["type"].as_str().unwrap_or("")) else { continue };
        let id = fx["id"].as_str().unwrap_or("").to_string();
        let resolved = engine::params::resolve(&def.params, fx["params"].as_object().unwrap_or(&Map::new()));
        for d in &def.params {
            if matches!(d.kind, Kind::Number { .. } | Kind::Enum { .. }) {
                params.push((id.clone(), d.key.to_string(), resolved.get(d.key).cloned().unwrap_or(Value::Null)));
            }
        }
    }
    State { comp: s.comp["id"].clone(), look: s.comp["look"].as_object().cloned().unwrap_or_default(), params }
}

/// A small seeded generator (xorshift), seeded from the clock.
pub struct Dice(u64);

impl Dice {
    pub fn new() -> Dice {
        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.as_nanos() as u64);
        Dice(t | 1)
    }
    /// 0–1.
    pub fn next(&mut self) -> f64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        (x >> 11) as f64 / (1u64 << 53) as f64
    }
}

/// Fresh settings for the chain: numbers land around their defaults (within ±35% of their range), choices change
/// one time in three. The look is kept.
pub fn roll_effects(s: &Snap, dice: &mut Dice) -> State {
    let chain = chain_of(s);
    let mut out = capture_chain(s, &chain);
    for (id, key, v) in &mut out.params {
        let Some(fx) = chain.iter().find(|f| f["id"] == id.as_str()) else { continue };
        if fx["on"] == false {
            continue;
        }
        let Some(d) = engine::effects::effect(fx["type"].as_str().unwrap_or("")).and_then(|def| def.params.iter().find(|d| d.key == key)) else { continue };
        match &d.kind {
            Kind::Number { min, max, step, default, .. } => {
                let x = (default + (dice.next() - 0.5) * 0.7 * (max - min)).clamp(*min, *max);
                *v = num_value((((x / step).round() * step).clamp(*min, *max) * 1e6).round() / 1e6);
            }
            Kind::Enum { options, .. } if dice.next() < 0.33 => {
                *v = json!(options[(dice.next() * options.len() as f64) as usize % options.len()]);
            }
            _ => {}
        }
    }
    out
}

/// A fresh look: React, Chaos and Bright move, Trails and Heat come on half the time. Dry/wet, Decay and the EQ
/// window stay where they are.
pub fn roll_look(s: &Snap, dice: &mut Dice) -> State {
    let mut out = capture_chain(s, &chain_of(s));
    let mut r = |lo: f64, hi: f64| ((lo + dice.next() * (hi - lo)) * 100.0).round() / 100.0;
    let (react, chaos, bright) = (r(0.35, 0.9), r(0.3, 0.85), r(0.42, 0.62));
    let trails = if r(0.0, 1.0) < 0.5 { 0.0 } else { r(0.2, 0.75) };
    let heat = if r(0.0, 1.0) < 0.5 { 0.0 } else { r(0.2, 0.8) };
    for (k, v) in [("react", react), ("chaos", chaos), ("bright", bright), ("trails", trails), ("heat", heat)] {
        out.look.insert(k.into(), num_value(v));
    }
    out
}

/// Partway (0–1) from `a` to `b`: numbers glide, choices switch halfway.
pub fn mix(a: &State, b: &State, t: f64) -> State {
    let num = |x: &Value, y: &Value| match (x.as_f64(), y.as_f64()) {
        (Some(x), Some(y)) => num_value(((x + (y - x) * t) * 1000.0).round() / 1000.0),
        _ => if t < 0.5 { x.clone() } else { y.clone() },
    };
    let mut look = Map::new();
    for k in &modulate::look::KNOBS {
        let x = json!(modulate::look::knob(Some(&a.look), k.key));
        let y = json!(modulate::look::knob(Some(&b.look), k.key));
        look.insert(k.key.into(), num(&x, &y));
    }
    let params = b
        .params
        .iter()
        .map(|(id, key, y)| {
            let x = a.params.iter().find(|(i, k, _)| i == id && k == key).map_or(y, |p| &p.2);
            (id.clone(), key.clone(), num(x, y))
        })
        .collect();
    State { comp: b.comp.clone(), look, params }
}

/// The commands that take the comp from `now` to `to` (only what differs).
pub fn commands(now: &State, to: &State) -> Vec<(String, Value)> {
    let mut out = vec![];
    let mut set = Map::new();
    for k in &modulate::look::KNOBS {
        let (x, y) = (modulate::look::knob(Some(&now.look), k.key), modulate::look::knob(Some(&to.look), k.key));
        if (x - y).abs() > 1e-9 {
            set.insert(k.key.into(), if (y - k.default).abs() < 1e-9 { Value::Null } else { num_value(y) });
        }
    }
    if !set.is_empty() {
        out.push(("look.set".to_string(), json!({ "comp": to.comp, "set": set })));
    }
    for (id, key, v) in &to.params {
        let same = now.params.iter().any(|(i, k, x)| i == id && k == key && x == v);
        if !same && !v.is_null() {
            out.push(("param.set".to_string(), json!({ "effect": id, "key": key, "value": v })));
        }
    }
    out
}

/// A glide from one look to another.
pub struct Morph {
    pub from: State,
    pub to: State,
    pub start: std::time::Instant,
    pub ms: f64,
}

impl Morph {
    /// How far along (0–1).
    pub fn t(&self) -> f64 {
        if self.ms <= 0.0 { 1.0 } else { (self.start.elapsed().as_secs_f64() * 1000.0 / self.ms).min(1.0) }
    }
}

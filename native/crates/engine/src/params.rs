//! Param schemas (packages/engine/src/params.ts): the same keys, kinds, ranges and defaults as the TypeScript
//! effects, so `.mosh` files load, and `resolve` merges stored values over defaults exactly as resolveParams.

use model::Obj;
use serde_json::{Value, json};

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    Number { min: f64, max: f64, step: f64, default: f64, pick: Option<&'static str> },
    Enum { options: Vec<&'static str>, default: &'static str },
    Bool { default: bool },
    Color { default: &'static str },
    Text { default: &'static str, multiline: bool, suggest: Option<&'static str> },
    /// Index into the clip's sources; −1 means "this frame" when `allow_self`.
    Source { default: f64, allow_self: bool },
}

#[derive(Clone, Debug, PartialEq)]
pub struct ParamDef {
    pub key: &'static str,
    pub label: &'static str,
    pub animatable: bool,
    pub kind: Kind,
}

pub type Schema = Vec<ParamDef>;

// Builders, as the TypeScript ones (num / enumP / bool / color / text / source).
pub fn num(key: &'static str, label: &'static str, min: f64, max: f64, default: f64, step: f64) -> ParamDef {
    ParamDef { key, label, animatable: true, kind: Kind::Number { min, max, step, default, pick: None } }
}
pub fn num_pick(key: &'static str, label: &'static str, min: f64, max: f64, default: f64, step: f64, pick: &'static str) -> ParamDef {
    ParamDef { key, label, animatable: true, kind: Kind::Number { min, max, step, default, pick: Some(pick) } }
}
pub fn enum_p(key: &'static str, label: &'static str, options: &[&'static str], default: &'static str) -> ParamDef {
    ParamDef { key, label, animatable: true, kind: Kind::Enum { options: options.to_vec(), default } }
}
pub fn boolean(key: &'static str, label: &'static str, default: bool) -> ParamDef {
    ParamDef { key, label, animatable: true, kind: Kind::Bool { default } }
}
pub fn color(key: &'static str, label: &'static str, default: &'static str) -> ParamDef {
    ParamDef { key, label, animatable: true, kind: Kind::Color { default } }
}
pub fn text(key: &'static str, label: &'static str, default: &'static str) -> ParamDef {
    ParamDef { key, label, animatable: false, kind: Kind::Text { default, multiline: false, suggest: None } }
}
pub fn source(key: &'static str, label: &'static str, default: f64, allow_self: bool) -> ParamDef {
    ParamDef { key, label, animatable: false, kind: Kind::Source { default, allow_self } }
}

impl ParamDef {
    pub fn default_value(&self) -> Value {
        match &self.kind {
            Kind::Number { default, .. } | Kind::Source { default, .. } => num_value(*default),
            Kind::Enum { default, .. } | Kind::Color { default } | Kind::Text { default, .. } => json!(default),
            Kind::Bool { default } => json!(default),
        }
    }
    /// One stored value resolved against this param (resolveParams' per-key rule).
    pub fn resolve(&self, v: Option<&Value>) -> Value {
        match &self.kind {
            Kind::Number { min, max, default, .. } => match v.and_then(Value::as_f64) {
                Some(x) if x.is_finite() => num_value(max.min(min.max(x))),
                _ => num_value(*default),
            },
            Kind::Enum { options, default } => match v.and_then(Value::as_str) {
                Some(s) if options.contains(&s) => json!(s),
                _ => json!(default),
            },
            Kind::Bool { default } => json!(v.and_then(Value::as_bool).unwrap_or(*default)),
            Kind::Source { default, .. } => match v.and_then(Value::as_f64) {
                Some(x) if x.is_finite() => num_value(x.floor()),
                _ => num_value(*default),
            },
            Kind::Color { default } | Kind::Text { default, .. } => json!(v.and_then(Value::as_str).unwrap_or(default)),
        }
    }
}

/// A number as JSON, integral ones as integers (as JavaScript writes them).
pub fn num_value(v: f64) -> Value {
    if model::jsnum::is_int(v) { json!(v as i64) } else { json!(v) }
}

/// Merge stored values over defaults, dropping unknown keys and clamping numbers.
pub fn resolve(schema: &Schema, values: &Obj) -> Obj {
    schema.iter().map(|d| (d.key.to_string(), d.resolve(values.get(d.key)))).collect()
}
pub fn defaults(schema: &Schema) -> Obj {
    schema.iter().map(|d| (d.key.to_string(), d.default_value())).collect()
}

/// Resolved values, read by key. Keys missing from the schema read as 0 / "" / false.
#[derive(Clone, Debug, Default)]
pub struct Params(pub Obj);

impl Params {
    pub fn num(&self, k: &str) -> f64 {
        self.0.get(k).and_then(Value::as_f64).unwrap_or(0.0)
    }
    pub fn str(&self, k: &str) -> &str {
        self.0.get(k).and_then(Value::as_str).unwrap_or("")
    }
    pub fn bool(&self, k: &str) -> bool {
        self.0.get(k).and_then(Value::as_bool).unwrap_or(false)
    }
    pub fn is(&self, k: &str, v: &str) -> bool {
        self.str(k) == v
    }
}

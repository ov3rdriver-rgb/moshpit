//! Working on the project as the TypeScript code does: plain JSON objects (key order kept), JavaScript's number
//! rules (NaN propagates, integers written as integers), and template-string formatting for messages.

use serde_json::{Map, Value};

pub type Obj = Map<String, Value>;
pub type R<T> = Result<T, String>;

pub fn fail<T>(msg: impl Into<String>) -> R<T> {
    Err(msg.into())
}

/// A number as JSON, integral ones as integers (NaN and the infinities as null, as JSON.stringify writes them).
pub fn num(x: f64) -> Value {
    engine::params::num_value(x)
}

/// A JSON value as a JavaScript number would read in arithmetic (`undefined` and non-numbers are NaN; null is 0
/// for `+`, but the TypeScript code only does arithmetic on numbers, so NaN is the safe reading).
pub fn nf(v: Option<&Value>) -> f64 {
    match v {
        Some(Value::Number(n)) => n.as_f64().unwrap_or(f64::NAN),
        _ => f64::NAN,
    }
}

/// JavaScript's Number(v).
pub fn js_number(v: Option<&Value>) -> f64 {
    match v {
        None => f64::NAN,
        Some(Value::Null) => 0.0,
        Some(Value::Bool(b)) => *b as u8 as f64,
        Some(Value::Number(n)) => n.as_f64().unwrap_or(f64::NAN),
        Some(Value::String(s)) => {
            let t = s.trim();
            if t.is_empty() { 0.0 } else { t.parse().unwrap_or(f64::NAN) }
        }
        Some(Value::Array(a)) if a.is_empty() => 0.0,
        Some(Value::Array(a)) if a.len() == 1 => js_number(a.first()),
        _ => f64::NAN,
    }
}

/// `v[k]` as a number (NaN when missing).
pub fn f(v: &Value, k: &str) -> f64 {
    nf(v.get(k))
}

/// `v[k] ?? d` for numbers.
pub fn fd(v: &Value, k: &str, d: f64) -> f64 {
    match v.get(k) {
        None | Some(Value::Null) => d,
        x => nf(x),
    }
}

/// `v[k]` present and not null (`v[k] !== undefined` for values read from JSON, and `?? ` fallbacks).
pub fn given<'a>(v: &'a Value, k: &str) -> Option<&'a Value> {
    v.get(k).filter(|x| !x.is_null())
}

/// `v[k]` as a string ("" when missing or not a string).
pub fn s<'a>(v: &'a Value, k: &str) -> &'a str {
    v.get(k).and_then(Value::as_str).unwrap_or("")
}

/// `v[k]` as a string, when it is one.
pub fn so<'a>(v: &'a Value, k: &str) -> Option<&'a str> {
    v.get(k).and_then(Value::as_str)
}

/// `k in v`.
pub fn has(v: &Value, k: &str) -> bool {
    v.as_object().is_some_and(|o| o.contains_key(k))
}

/// JavaScript truthiness.
pub fn truthy(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64().is_some_and(|x| x != 0.0 && !x.is_nan()),
        Some(Value::String(s)) => !s.is_empty(),
        _ => true,
    }
}

pub fn tru(v: &Value, k: &str) -> bool {
    truthy(v.get(k))
}

/// `v.k = x` (an existing key keeps its place, a new one goes last, as in JavaScript).
pub fn set(v: &mut Value, k: &str, x: Value) {
    if let Some(o) = v.as_object_mut() {
        o.insert(k.to_string(), x);
    }
}

/// `delete v.k` (the other keys keep their order).
pub fn del(v: &mut Value, k: &str) {
    if let Some(o) = v.as_object_mut() {
        o.shift_remove(k);
    }
}

static EMPTY: Vec<Value> = Vec::new();

/// `v[k]` as an array (empty when missing).
pub fn arr<'a>(v: &'a Value, k: &str) -> &'a Vec<Value> {
    v.get(k).and_then(Value::as_array).unwrap_or(&EMPTY)
}

/// `v[k]` as an array to change (`v[k] ??= []` when it's missing).
pub fn arr_mut<'a>(v: &'a mut Value, k: &str) -> &'a mut Vec<Value> {
    let o = v.as_object_mut().expect("an object");
    let e = o.entry(k.to_string()).or_insert_with(|| Value::Array(vec![]));
    if !e.is_array() {
        *e = Value::Array(vec![]);
    }
    e.as_array_mut().unwrap()
}

/// `v[k] ??= []`.
pub fn ensure_arr(v: &mut Value, k: &str) {
    if given(v, k).is_none() {
        set(v, k, Value::Array(vec![]));
    }
}

/// `v[k]` as an object to change (`v[k] ??= {}`).
pub fn obj_mut<'a>(v: &'a mut Value, k: &str) -> &'a mut Obj {
    let o = v.as_object_mut().expect("an object");
    let e = o.entry(k.to_string()).or_insert_with(|| Value::Object(Obj::new()));
    if !e.is_object() {
        *e = Value::Object(Obj::new());
    }
    e.as_object_mut().unwrap()
}

/// The id of a JSON object.
pub fn id(v: &Value) -> &str {
    s(v, "id")
}

/// `a === b` for an id field against a string.
pub fn is(v: &Value, k: &str, x: &str) -> bool {
    v.get(k).and_then(Value::as_str) == Some(x)
}

/// `{...a, ...b}`: b's keys over a's (existing keys stay in place).
pub fn spread(a: Option<&Value>, b: Option<&Value>) -> Value {
    let mut o = a.and_then(Value::as_object).cloned().unwrap_or_default();
    if let Some(b) = b.and_then(Value::as_object) {
        for (k, v) in b {
            o.insert(k.clone(), v.clone());
        }
    }
    Value::Object(o)
}

/// Math.max / Math.min with NaN propagating.
pub fn jmax(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() { f64::NAN } else { a.max(b) }
}
pub fn jmin(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() { f64::NAN } else { a.min(b) }
}
pub fn clamp(v: f64, lo: f64, hi: f64) -> f64 {
    jmax(lo, jmin(hi, v))
}

/// Math.round (halves up).
pub fn round(v: f64) -> f64 {
    if v.is_nan() { v } else { model::js_round(v) }
}

/// A value as a template string prints it: `${v}`.
pub fn tpl(v: Option<&Value>) -> String {
    match v {
        None => "undefined".into(),
        Some(Value::Null) => "null".into(),
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => model::jsnum::to_js_string(n.as_f64().unwrap_or(f64::NAN)),
        Some(Value::Bool(b)) => b.to_string(),
        Some(Value::Array(a)) => a.iter().map(|x| if x.is_null() { String::new() } else { tpl(Some(x)) }).collect::<Vec<_>>().join(","),
        Some(Value::Object(_)) => "[object Object]".into(),
    }
}

/// A number as a template string prints it.
pub fn tn(x: f64) -> String {
    model::jsnum::to_js_string(x)
}

/// JSON.stringify (key order kept).
pub fn stringify(v: &Value) -> String {
    serde_json::to_string(v).unwrap_or_default()
}

/// Sort by a numeric key, stably, as `arr.sort((a, b) => a.k - b.k)`.
pub fn sort_by_num(v: &mut [Value], k: &str) {
    v.sort_by(|a, b| {
        let d = f(a, k) - f(b, k);
        if d < 0.0 {
            std::cmp::Ordering::Less
        } else if d > 0.0 {
            std::cmp::Ordering::Greater
        } else {
            std::cmp::Ordering::Equal
        }
    });
}

/// `start + length` of a clip.
pub fn end(k: &Value) -> f64 {
    f(k, "start") + f(k, "length")
}

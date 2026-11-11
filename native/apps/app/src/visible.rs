//! `visibleWhen` (the TypeScript schemas' param visibility): settings that only matter in some modes are hidden
//! in the others. TypeScript writes them as closures beside each param (packages/engine/src: basemix.ts,
//! effects/drawn.ts, pixel.ts, subject.ts, track.ts, generators.ts); this is the same table, by effect type
//! ("base" for a clip's base mix, a generator's type for its settings).

use serde_json::Value;

fn s<'a>(p: &'a Value, k: &str) -> &'a str {
    p[k].as_str().unwrap_or("")
}

fn truthy(p: &Value, k: &str) -> bool {
    match &p[k] {
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|x| x != 0.0),
        Value::String(x) => !x.is_empty(),
        Value::Null => false,
        _ => true,
    }
}

/// Whether `key` shows, given the params it lives with (missing params count as their defaults, which callers
/// fill in before asking).
pub fn visible(kind: &str, key: &str, p: &Value) -> bool {
    match (kind, key) {
        ("base", "count") => matches!(s(p, "mode"), "strips" | "blocks" | "collage"),
        ("base", "snap" | "zoom" | "rot") => s(p, "mode") == "collage",
        ("base", "dir") => s(p, "mode") == "strips",
        ("base", "op" | "alpha") => s(p, "mode") == "layer",
        ("base", "a") => matches!(s(p, "mode"), "single" | "luma key"),
        ("base", "b" | "thr" | "inv") => s(p, "mode") == "luma key",
        ("face", "src") => s(p, "action") == "swap",
        ("tracker", "points" | "link") => s(p, "mode") != "blobs",
        ("tracker", "from" | "minSize" | "count" | "invert" | "trail") => s(p, "mode") == "blobs",
        ("tracker", "target" | "tol") => s(p, "mode") == "blobs" && s(p, "from") == "colour",
        ("tracker", "groups") => s(p, "mode") == "blobs" && s(p, "from") == "every colour",
        ("tracker", "sat") => s(p, "mode") == "blobs" && matches!(s(p, "from"), "colour" | "every colour"),
        ("tracker", "thr") => s(p, "mode") == "blobs" && matches!(s(p, "from"), "bright" | "dark"),
        ("tracker", "gate" | "smooth") => s(p, "mode") == "blobs" && p["trail"].as_f64().unwrap_or(0.0) > 0.0,
        ("mirror", "seg" | "rot" | "zoom") => s(p, "mode") == "kaleido",
        ("cutout", "smooth") => matches!(s(p, "key"), "person (AI)" | "face (AI)" | "hair (AI)" | "clothes (AI)"),
        ("drag", "thr") => s(p, "from") != "cut-out edges",
        ("track", "target" | "tol") => s(p, "what") == "colour",
        ("track", "zoom") => s(p, "action") == "zoom in",
        ("track", "edge") => matches!(s(p, "action"), "hold still" | "centre"),
        ("track", "pin" | "pinSize" | "pinX" | "pinY") => truthy(p, "pinOn"),
        ("gradient", "angle") => s(p, "shape") == "linear",
        ("gradient", "cx" | "cy" | "radius") => s(p, "shape") == "radial",
        // The native image modes.
        ("halftone", "ink") => s(p, "mode") == "ink",
        ("threshold", "dark" | "light") => s(p, "mode") == "brightness",
        ("coral", "ink") => s(p, "mode") == "ink",
        ("tiles", "gapColor") => p["gap"].as_f64().unwrap_or(0.0) > 0.0,
        ("shatter", "line") => p["crack"].as_f64().unwrap_or(0.0) > 0.0,
        ("flyeye", "zoom") => s(p, "mode") == "local",
        ("wrap3d", "tilt") => s(p, "shape") == "sphere",
        ("wrap3d", "travel") => s(p, "shape") != "sphere",
        ("wrap3d", "behind") => s(p, "shape") != "tunnel",
        _ => true,
    }
}

/// The params with every missing key at its schema default, so rules see what the engine sees.
pub fn with_defaults(defs: &engine::params::Schema, p: &Value) -> Value {
    let given: model::Obj = serde_json::from_value(p.clone()).unwrap_or_default();
    serde_json::to_value(engine::params::resolve(defs, &given)).unwrap_or(Value::Null)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn rules_follow_their_modes() {
        assert!(visible("base", "dir", &json!({ "mode": "strips" })));
        assert!(!visible("base", "dir", &json!({ "mode": "collage" })));
        assert!(visible("tracker", "gate", &json!({ "mode": "blobs", "trail": 2 })));
        assert!(!visible("tracker", "gate", &json!({ "mode": "blobs", "trail": 0 })));
        assert!(visible("track", "pinX", &json!({ "pinOn": true })));
        assert!(!visible("track", "pinX", &json!({ "pinOn": false })));
        assert!(visible("rgb", "rx", &json!({})), "params without a rule always show");
    }
}

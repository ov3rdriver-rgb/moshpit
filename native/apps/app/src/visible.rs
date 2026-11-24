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

/// The Blob tracker draws routed lines: connections, or a body's skeleton.
fn routed(p: &Value) -> bool {
    s(p, "links") != "none" || (s(p, "from") == "pose" && truthy(p, "skeleton"))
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
        ("glitchmap", "block") => s(p, "mode") == "blocks",
        ("crt", "maskSize" | "maskAmt") => s(p, "mask") != "none",        ("pixelsort", "lo" | "hi" | "affect" | "angle" | "mode") => true,
        ("pixelsort", _) if s(p, "mode") == "simple" => false,
        ("pixelsort", "factor" | "priority") => truthy(p, "stretch"),
        ("pixelsort", "popWhere") => p["pop"].as_f64().unwrap_or(0.0) > 0.0,
        ("pixelsort", "resBg") => p["res"].as_f64().unwrap_or(1.0) > 1.0,
        ("pixelsort", "noiseScale" | "noiseDetail") => p["noise"].as_f64().unwrap_or(0.0) > 0.0,
        ("pixelsort", "seed") => p["offsetRand"].as_f64().unwrap_or(0.0) > 0.0,        ("ascii", "custom") => s(p, "chars") == "custom" || s(p, "mixWith") == "custom",
        ("ascii", "mix") => s(p, "mixWith") != "none",
        ("ascii", "sizeAmt") => s(p, "sizeMap") != "off",
        ("ascii", "ink") => s(p, "colour") == "single",
        ("ascii", "c1" | "c2" | "c3" | "c4") => matches!(s(p, "colour"), "steps" | "gradient"),
        ("ascii", "bgColor") => s(p, "bg") == "colour",
        ("ascii", "glitchBy") => p["glitch"].as_f64().unwrap_or(0.0) > 0.0,        ("blobs", "target" | "tol") => s(p, "from") == "colour",
        ("blobs", "groups") => s(p, "from") == "every colour",
        ("blobs", "sat") => matches!(s(p, "from"), "colour" | "every colour"),
        ("blobs", "thr") => matches!(s(p, "from"), "bright" | "dark" | "motion" | "saliency"),
        ("blobs", "minSize") => !matches!(s(p, "from"), "faces" | "objects" | "pose"),
        ("blobs", "minScore") => matches!(s(p, "from"), "objects" | "pose"),
        ("blobs", "classes") => s(p, "from") == "objects",
        ("blobs", "skeleton") => s(p, "from") == "pose",
        ("blobs", "heat") => s(p, "from") == "saliency",
        ("blobs", "radius") => matches!(s(p, "shape"), "rectangle" | "square"),
        ("blobs", "fillOwn") => s(p, "shape") != "none" && matches!(s(p, "fill"), "hatch" | "solid"),
        ("blobs", "fillColor") => s(p, "shape") != "none" && matches!(s(p, "fill"), "hatch" | "solid") && p["fillOwn"].as_bool().unwrap_or(false),
        ("blobs", "color") => matches!(s(p, "palette"), "" | "one colour"),
        ("blobs", "gate" | "smooth") => p["trail"].as_f64().unwrap_or(0.0) > 0.0,
        ("blobs", "pad" | "fill") => s(p, "shape") != "none",
        ("blobs", "fillAmt") => s(p, "shape") != "none" && s(p, "fill") != "none",
        ("blobs", "markerSize" | "markerRot") => s(p, "marker") != "none",
        ("blobs", "stretch") => matches!(s(p, "marker"), "plus" | "cross"),
        ("blobs", "sides" | "markerFill") => s(p, "marker") == "polygon",
        ("blobs", "maxLink") => s(p, "links") != "none",
        ("blobs", "route") => routed(p),
        ("blobs", "bend") => routed(p) && matches!(s(p, "route"), "spline" | "smooth bend"),
        ("blobs", "balance") => routed(p) && matches!(s(p, "route"), "spline" | "smooth bend" | "step bend"),
        ("blobs", "corner") => routed(p) && matches!(s(p, "route"), "smooth bend" | "step bend" | "traces"),
        ("blobs", "gridStep") => s(p, "grid") != "off",
        ("blobs", "units") => s(p, "grid") != "off" || matches!(s(p, "label"), "coordinates" | "dimensions" | "matrix"),
        ("blobs", "font" | "fontSize") => s(p, "label") != "none" || s(p, "grid") != "off",
        ("blobs", "tag") => s(p, "label") != "none",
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
        assert!(visible("blobs", "gate", &json!({ "trail": 2 })));
        assert!(!visible("blobs", "gate", &json!({ "trail": 0 })));
        assert!(visible("track", "pinX", &json!({ "pinOn": true })));
        assert!(!visible("track", "pinX", &json!({ "pinOn": false })));
        assert!(visible("rgb", "rx", &json!({})), "params without a rule always show");
    }
}

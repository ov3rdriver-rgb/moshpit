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

/// The glyph kind a setting belongs to (None for the settings every kind has).
fn glyph_kind(key: &str) -> Option<&'static str> {
    Some(match key {
        "arrange" | "fold" | "gridCols" | "gridRows" | "bands" | "bandLen" | "segLen" | "jogs" | "tips" | "centre" | "centreSize" | "centreDots" | "studs" | "overlap" | "spacing" | "parallel" | "parGap" | "vary" | "diag" | "arcs" | "arcSpan" | "arcRadius" | "arcRings" | "ring" | "ringRadius" | "ringWidth" | "teeth" | "accDots" | "accRows" | "accSides" | "aspect" => "emblem",
        k if k.starts_with("fr") => "frame",
        k if k.starts_with("ch") => "chevrons",
        k if k.starts_with("sl") => "slats",
        k if k.starts_with("st") => "stripes",
        k if k.starts_with("bc") => "barcode",
        k if k.starts_with("dt") => "dots",
        k if k.starts_with("ar") => "arrows",
        k if k.starts_with("or") => "orbit",
        _ => return None,
    })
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
        // Glyphs: each kind's own settings show for that kind (none while the seed picks the kind), and within a
        // kind only the ones its other settings use.
        ("glyph", "wall") => s(p, "fill").contains("outline") || s(p, "fill") == "any",
        // Slats, stripes and barcodes are solid bars (no line to weigh); a barcode's have no corners to round.
        ("glyph", "weight") => !matches!(s(p, "kind"), "slats" | "stripes" | "barcode"),
        ("glyph", "round") => s(p, "kind") != "barcode",
        ("glyph", k) if glyph_kind(k).is_some() => {
            let kind = glyph_kind(k).unwrap_or("");
            let arrange = s(p, "arrange");
            let cells = matches!(arrange, "row" | "column" | "grid");
            s(p, "kind") == kind
                && match k {
                    "fold" => matches!(arrange, "any" | "radial" | "pinwheel" | "row" | "column"),
                    "gridCols" | "gridRows" => arrange == "grid",
                    "centre" => !cells,
                    "centreSize" => !cells && s(p, "centre") != "none",
                    "centreDots" => !cells && matches!(s(p, "centre"), "dots" | "seed"),
                    "parGap" => p["parallel"].as_f64().unwrap_or(1.0) > 1.5,
                    "arcs" | "ring" | "accDots" | "aspect" => !cells,
                    "arcSpan" | "arcRadius" | "arcRings" => !cells && truthy(p, "arcs"),
                    "ringRadius" | "ringWidth" | "teeth" => !cells && truthy(p, "ring"),
                    "accRows" | "accSides" => !cells && truthy(p, "accDots"),
                    "frSlashLen" => truthy(p, "frSlash"),
                    "frTicks" => s(p, "frMark") == "ticks",
                    "frMarkSides" => s(p, "frMark") != "none",
                    "frMarkDir" | "frMarkRings" | "frMarkSize" => matches!(s(p, "frMark"), "chevrons" | "seed"),
                    "studs" => matches!(arrange, "any" | "radial" | "pinwheel"),
                    "frInsideSize" => s(p, "frInside") != "nothing",
                    "dtCut" => s(p, "dtBrackets") != "none",
                    "orCoreSize" => s(p, "orCore") != "none",
                    _ => true,
                }
        }
        // Panels.
        ("panel", "shLen") => truthy(p, "shoulders"),
        ("panel", "ntLen") => truthy(p, "notches"),
        ("panel", "depth" | "ramp") => truthy(p, "shoulders") || truthy(p, "notches"),
        ("panel", "tabs") => s(p, "fill") != "outline",
        ("panel", "tabCorner" | "tabWindow" | "ink") => s(p, "fill") != "outline" && truthy(p, "tabs"),
        // (A strip's tab is as tall as the strip.)
        ("panel", "tabSize") => s(p, "fill") != "outline" && truthy(p, "tabs") && !matches!(s(p, "layout"), "strip" | "wide"),
        ("panel", "line") => s(p, "fill") == "outline",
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

#[cfg(test)]
mod generator_tests {
    //! The Glyph and Panel generators' settings in the rack: every one shows somewhere, belongs to one kind, and
    //! changes the picture where it shows (a slider that is shown must do something).

    use super::{visible, with_defaults};
    use engine::generators::{draw_generator, generator};
    use engine::params::Kind;
    use serde_json::{Value, json};

    const SHARED: [&str; 12] = ["seed", "kind", "fill", "wall", "weight", "round", "size", "rot", "color", "alpha", "bg", "bgAlpha"];

    fn with(base: &Value, more: &Value) -> Value {
        let mut v = base.clone();
        for (k, x) in more.as_object().unwrap() {
            v[k] = x.clone();
        }
        v
    }

    /// States to look for a setting in: plain, and with the things that reveal others switched on.
    fn states(generator: &str) -> Vec<Value> {
        if generator == "panel" {
            return vec![json!({}), json!({ "fill": "outline" }), json!({ "tabs": 1, "shoulders": 2, "notches": 2, "cuts": 1 })];
        }
        vec![
            json!({}),
            json!({ "fill": "outline" }),
            json!({ "arrange": "radial", "parallel": 2, "arcs": 2, "ring": true, "teeth": 6, "accDots": 3, "centre": "dots", "frSlash": true, "frMark": "chevrons", "frInside": "emblem", "orCore": "emblem" }),
            json!({ "arrange": "grid" }),
            json!({ "arrange": "row" }),
            json!({ "arrange": "quad", "centre": "square" }),
            json!({ "frMark": "ticks" }),
            json!({ "arrange": "mirror", "parallel": 2, "centre": "dots" }),
            json!({ "arrange": "radial", "centre": "square", "overlap": true }),
        ]
    }

    fn shown(generator: &str, key: &str, p: &Value) -> bool {
        let def = generator_def(generator);
        visible(generator, key, &with_defaults(&def.params, p))
    }

    fn generator_def(name: &str) -> &'static engine::generators::GeneratorDef {
        generator(name).unwrap()
    }

    /// Other values to try for a setting.
    fn others(kind: &Kind) -> Vec<Value> {
        match kind {
            Kind::Number { min, max, default, .. } => [*min, *max, (min + max) / 2.0, min + 0.37 * (max - min)].into_iter().filter(|v| (v - default).abs() > 1e-9).map(|v| json!(v)).collect(),
            Kind::Enum { options, default } => options.iter().filter(|o| *o != default).map(|o| json!(o)).collect(),
            Kind::Bool { default } => vec![json!(!default)],
            Kind::Color { .. } => vec![json!("#12ab34")],
            _ => vec![],
        }
    }

    /// Whether changing `key` from `base` changes the picture, for some value and seed.
    fn matters(generator: &str, base: &Value, key: &str, kind: &Kind) -> bool {
        (1..=5).any(|seed| {
            let b = with(base, &json!({ "seed": seed }));
            // (Panels larger: an outline a pixel wide is as thin as it gets.)
            let n = if generator == "panel" { 384 } else { 128 };
            let plain = draw_generator(generator, b.as_object().unwrap(), n, n);
            others(kind).iter().any(|v| draw_generator(generator, with(&b, &json!({ key: v })).as_object().unwrap(), n, n).data != plain.data)
        })
    }

    #[test]
    fn every_glyph_setting_shown_does_something() {
        let def = generator_def("glyph");
        let kinds: Vec<&str> = engine::hud::GLYPH_KINDS[1..].to_vec();
        let (mut dead, mut seen) = (vec![], std::collections::BTreeSet::new());
        for kind in &kinds {
            // A background that shows, so its colour matters.
            let base = json!({ "kind": kind, "bgAlpha": 0.5 });
            for d in &def.params {
                if matches!(d.key, "seed" | "kind") {
                    continue;
                }
                // (In any state that shows it: where the seed chooses, say, the centre, a setting of one kind of centre
                // only matters for the seeds that chose it.)
                let shown_in: Vec<Value> = states("glyph").into_iter().map(|s| with(&base, &s)).filter(|p| shown("glyph", d.key, p)).collect();
                if shown_in.is_empty() {
                    continue;
                }
                seen.insert(d.key);
                if !shown_in.iter().any(|state| matters("glyph", state, d.key, &d.kind)) {
                    dead.push(format!("{kind}: {} ({})", d.label, d.key));
                }
            }
        }
        let never: Vec<&str> = def.params.iter().map(|d| d.key).filter(|k| !matches!(*k, "seed" | "kind") && !seen.contains(k)).collect();
        assert!(never.is_empty(), "settings that never show: {never:?}");
        assert!(dead.is_empty(), "settings that show but change nothing:\n{}", dead.join("\n"));
    }

    #[test]
    fn every_panel_setting_shown_does_something() {
        let def = generator_def("panel");
        let (mut dead, mut seen) = (vec![], std::collections::BTreeSet::new());
        for layout in &engine::hud::PANEL_LAYOUTS[1..] {
            for d in &def.params {
                if matches!(d.key, "seed" | "layout") {
                    continue;
                }
                let base = json!({ "layout": layout });
                let shown_in: Vec<Value> = states("panel").into_iter().map(|s| with(&base, &s)).filter(|p| shown("panel", d.key, p)).collect();
                if shown_in.is_empty() {
                    continue;
                }
                seen.insert(d.key);
                if !shown_in.iter().any(|state| matters("panel", state, d.key, &d.kind)) {
                    dead.push(format!("{layout}: {} ({})", d.label, d.key));
                }
            }
        }
        let never: Vec<&str> = def.params.iter().map(|d| d.key).filter(|k| !matches!(*k, "seed" | "layout") && !seen.contains(k)).collect();
        assert!(never.is_empty(), "settings that never show: {never:?}");
        assert!(dead.is_empty(), "settings that show but change nothing:\n{}", dead.join("\n"));
    }

    /// The seed picking the kind shows the shared settings only; every other setting belongs to exactly one kind.
    #[test]
    fn a_glyph_setting_belongs_to_one_kind() {
        let def = generator_def("glyph");
        for d in &def.params {
            let any = states("glyph").into_iter().any(|s| shown("glyph", d.key, &with(&json!({ "kind": "any" }), &s)));
            assert_eq!(any, SHARED.contains(&d.key), "{} with the kind left to the seed", d.key);
            let kinds: Vec<&str> = engine::hud::GLYPH_KINDS[1..].iter().copied().filter(|k| states("glyph").into_iter().any(|s| shown("glyph", d.key, &with(&json!({ "kind": k }), &s)))).collect();
            if SHARED.contains(&d.key) {
                // (Bar the kinds made of solid bars, which have no line weight, and barcodes, with nothing to round.)
                let without = match d.key {
                    "weight" => 3,
                    "round" => 1,
                    _ => 0,
                };
                assert_eq!(kinds.len(), engine::hud::GLYPH_KINDS.len() - 1 - without, "{} is shared: it shows for every kind that uses it", d.key);
            } else {
                assert_eq!(kinds.len(), 1, "{} shows for {kinds:?}", d.key);
            }
        }
    }
}

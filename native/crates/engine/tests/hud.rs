//! The Glyph and Panel generators against stored goldens (written on the first run, or with GOLDEN_UPDATE=1, to
//! tests/goldens/hud): a change to how a seed and its settings become a design shows here. HUD_SAVE=1 writes the
//! renders to target/hud/ to look at.

use engine::compare::compare;
use engine::frame::Frame;
use engine::generators::draw_generator;
use engine::io::{load_png, save_png};
use serde_json::Value;
use std::path::Path;

/// (name, generator, settings)
const CASES: &[(&str, &str, &str)] = &[
    ("emblem-radial", "glyph", r#"{"kind":"emblem","arrange":"radial","seed":3}"#),
    ("emblem-pinwheel", "glyph", r#"{"kind":"emblem","arrange":"pinwheel","seed":4,"fold":3}"#),
    ("emblem-mirror", "glyph", r#"{"kind":"emblem","arrange":"mirror","seed":5,"bands":6}"#),
    ("emblem-quad", "glyph", r#"{"kind":"emblem","arrange":"quad","seed":6}"#),
    ("emblem-row", "glyph", r#"{"kind":"emblem","arrange":"row","seed":7}"#),
    ("emblem-grid", "glyph", r#"{"kind":"emblem","arrange":"grid","seed":8,"gridCols":3,"gridRows":2}"#),
    ("emblem-single", "glyph", r#"{"kind":"emblem","arrange":"single","seed":9,"bands":6}"#),
    ("emblem-overlap", "glyph", r#"{"kind":"emblem","arrange":"radial","seed":3,"overlap":true,"studs":1}"#),
    ("emblem-parallel", "glyph", r#"{"kind":"emblem","arrange":"mirror","seed":2,"parallel":2,"diag":1,"accDots":3,"accSides":"both","aspect":0.35,"centre":"none"}"#),
    ("emblem-brackets", "glyph", r#"{"kind":"emblem","arrange":"radial","seed":2,"bands":0,"arcs":2,"arcRings":2,"aspect":0.45,"centre":"dots"}"#),
    ("emblem-gear", "glyph", r#"{"kind":"emblem","arrange":"radial","seed":2,"bands":0,"ring":true,"ringWidth":2.6,"teeth":8,"centre":"none","round":0.5}"#),
    ("emblem-round", "glyph", r#"{"kind":"emblem","arrange":"quad","seed":12,"round":1,"tips":"round","vary":0.7}"#),
    ("emblem-tall", "glyph", r#"{"kind":"emblem","arrange":"mirror","seed":13,"aspect":-0.7}"#),
    ("emblem-outline", "glyph", r#"{"kind":"emblem","arrange":"radial","seed":3,"fill":"outline","weight":0.18}"#),
    ("emblem-plate", "glyph", r#"{"kind":"emblem","arrange":"radial","seed":3,"fill":"plate"}"#),
    ("emblem-plate-outline", "glyph", r#"{"kind":"emblem","arrange":"quad","seed":6,"fill":"plate outline","weight":0.18}"#),
    ("frame", "glyph", r#"{"kind":"frame","seed":1}"#),
    ("frame-markers", "glyph", r#"{"kind":"frame","seed":1,"frCut":0.8,"frArm":0.75,"frSlash":true,"frMark":"chevrons","frMarkRings":2,"frInside":"nothing"}"#),
    ("frame-wide", "glyph", r#"{"kind":"frame","seed":2,"frShape":0.6,"frMark":"ticks","frTicks":3,"frInner":true,"frInside":"block"}"#),
    ("chevrons", "glyph", r#"{"kind":"chevrons","seed":1}"#),
    ("chevrons-enclosed", "glyph", r#"{"kind":"chevrons","seed":1,"chFlat":0.45,"chEnclose":"octagon","chCap":true,"chDepth":0.6,"round":0.6}"#),
    ("chevrons-left", "glyph", r#"{"kind":"chevrons","seed":1,"chDir":"left","chCols":2,"chTaper":0.1,"chEnclose":"brackets"}"#),
    ("slats", "glyph", r#"{"kind":"slats","seed":1}"#),
    ("slats-cut", "glyph", r#"{"kind":"slats","seed":1,"slCount":6,"slSlant":0.6,"slShift":0.4,"slTips":"cut"}"#),
    ("stripes", "glyph", r#"{"kind":"stripes","seed":1}"#),
    ("barcode", "glyph", r#"{"kind":"barcode","seed":1}"#),
    ("dots", "glyph", r#"{"kind":"dots","seed":1,"dtStagger":true,"dtShape":"diamond"}"#),
    ("arrows", "glyph", r#"{"kind":"arrows","seed":1,"arDir":"outwards"}"#),
    ("orbit", "glyph", r#"{"kind":"orbit","seed":1,"orRings":3,"orSpread":60}"#),
    ("any-17", "glyph", r#"{"seed":17}"#),
    ("any-42", "glyph", r#"{"seed":42,"fill":"any"}"#),
    ("panel-tag", "panel", r#"{"layout":"tag","seed":1,"shoulders":2,"notches":2,"cuts":1}"#),
    ("panel-card", "panel", r#"{"layout":"card","seed":2,"shoulders":2,"notches":2,"cuts":1,"tabs":1,"tabCorner":"top left"}"#),
    ("panel-square", "panel", r#"{"layout":"square","seed":3,"shoulders":3,"notches":3,"depth":0.8,"ramp":"square"}"#),
    ("panel-strip", "panel", r#"{"layout":"strip","seed":4,"tabs":1,"notches":2}"#),
    ("panel-wide", "panel", r#"{"layout":"wide","seed":5,"shoulders":1,"notches":1,"prop":0}"#),
    ("panel-outline", "panel", r#"{"layout":"card","seed":2,"fill":"outline","line":2,"rot":20}"#),
    ("panel-any", "panel", r#"{"seed":9}"#),
];

fn draw(kind: &str, p: &str) -> Frame {
    let v: Value = serde_json::from_str(p).unwrap();
    draw_generator(kind, v.as_object().unwrap(), 256, 256)
}

#[test]
fn goldens() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/goldens/hud");
    std::fs::create_dir_all(&dir).unwrap();
    let update = std::env::var("GOLDEN_UPDATE").is_ok();
    let mut bad = vec![];
    for (id, kind, p) in CASES {
        let out = draw(kind, p);
        if std::env::var("HUD_SAVE").is_ok() {
            let d = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/hud");
            std::fs::create_dir_all(&d).unwrap();
            save_png(d.join(format!("{id}.png")), &out).unwrap();
        }
        // The same settings, the same pixels.
        assert!(out.data == draw(kind, p).data, "{id}: two renders differ");
        let path = dir.join(format!("{id}.png"));
        if update || !path.exists() {
            save_png(&path, &out).unwrap();
            continue;
        }
        let want = load_png(&path).unwrap();
        if (want.width, want.height) != (out.width, out.height) {
            bad.push(format!("{id}: size"));
            continue;
        }
        // Flat shapes with antialiased edges: the pictures must be all but identical.
        let d = compare(&out, &want);
        let differing = out.data.chunks_exact(4).zip(want.data.chunks_exact(4)).filter(|(a, b)| (a[3] as i32 - b[3] as i32).abs() > 96 || (a[0] as i32 - b[0] as i32).abs() > 96).count();
        if differing > 40 || d.ssim < 0.97 {
            bad.push(format!("{id}: {differing} pixels differ, ssim {:.3}, delta {:.2}", d.ssim, d.delta));
        }
    }
    assert!(bad.is_empty(), "glyph and panel goldens differ (GOLDEN_UPDATE=1 rewrites them if the change is meant):\n{}", bad.join("\n"));
}

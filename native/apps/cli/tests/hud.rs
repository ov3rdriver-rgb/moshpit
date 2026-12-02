//! The Glyph and Panel generators through a project and `cli render`: a project's glyph draws as its settings say,
//! a curve on its seed steps through designs (the same frame the same every time), and a project saved before
//! the settings changed still opens.

use engine::frame::Frame;
use engine::io::load_png;
use serde_json::{Value, json};
use std::path::PathBuf;
use std::process::Command;

fn dir(name: &str) -> PathBuf {
    let d = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/cli-test/hud").join(name);
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// A 256 px square comp of one generator clip, 48 frames, with `automation` (clips on one lane) and `patterns`.
fn project(kind: &str, params: Value, automation: Value, patterns: Value) -> Value {
    json!({
        "app": "moshpit", "version": 6, "mainComp": "main",
        "media": [{ "id": "gen", "name": kind, "hash": format!("hud-{kind}-{params}"), "width": 256, "height": 256, "origin": "generator", "generator": { "type": kind, "params": params } }],
        "comps": [{ "id": "main", "name": "Main", "fps": 24, "frames": 48, "longSide": 256, "aspect": "1:1", "background": "transparent", "seed": 1,
            "tracks": [{ "id": "t", "name": "T", "blend": "normal", "opacity": 1, "mute": false, "solo": false,
                "clips": [{ "id": "k", "kind": "media", "start": 0, "length": 48, "sources": [{ "media": "gen" }], "chain": [] }] }],
            "finalChain": [], "audio": [], "automation": [{ "id": "at", "name": "A", "mute": false, "clips": automation }] }],
        "tempo": { "bpm": 120, "offset": 0, "beatsPerBar": 4 }, "markers": [], "patterns": patterns
    })
}

fn render(d: &PathBuf, name: &str, p: &Value, frame: usize) -> Frame {
    let file = d.join(format!("{name}.mosh"));
    std::fs::write(&file, serde_json::to_string(p).unwrap()).unwrap();
    let out = d.join(format!("{name}-{frame}.png"));
    let o = Command::new(env!("CARGO_BIN_EXE_cli")).env("MOSHPIT_VISION", "off").args(["render", file.to_str().unwrap(), "-o", out.to_str().unwrap(), "--frame", &frame.to_string()]).output().unwrap();
    assert!(o.status.success(), "cli render {name}: {}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
    load_png(&out).unwrap()
}

/// The share of pixels that differ by more than an eighth in any channel.
fn differing(a: &Frame, b: &Frame) -> f64 {
    assert_eq!((a.width, a.height), (b.width, b.height));
    let n = a.data.chunks_exact(4).zip(b.data.chunks_exact(4)).filter(|(p, q)| p.iter().zip(q.iter()).any(|(x, y)| (*x as i32 - *y as i32).abs() > 32)).count();
    n as f64 / (a.width * a.height) as f64
}

#[test]
fn a_projects_glyph_and_panel_draw_as_their_settings_say() {
    let d = dir("settings");
    for (kind, params) in [
        ("glyph", json!({ "kind": "emblem", "arrange": "quad", "seed": 21, "bands": 5, "parallel": 2, "fill": "outline", "weight": 0.16, "color": "#39ff6a", "arcs": 2 })),
        ("glyph", json!({ "kind": "slats", "seed": 3, "slCount": 6, "slTips": "cut", "color": "#ff2a2a" })),
        ("panel", json!({ "layout": "card", "seed": 8, "shoulders": 2, "notches": 2, "tabs": 1, "tabCorner": "top right", "paper": "#f0e0c0", "ink": "#101030" })),
    ] {
        let name = format!("{kind}-{}", params["seed"]);
        let got = render(&d, &name, &project(kind, params.clone(), json!([]), json!({})), 0);
        let want = engine::generators::draw_generator(kind, params.as_object().unwrap(), 256, 256);
        let diff = differing(&got, &want);
        assert!(diff < 0.01, "{name}: {:.2}% of the render differs from the generator's own picture", diff * 100.0);
        // Opened again, the same picture.
        assert!(render(&d, &name, &project(kind, params, json!([]), json!({})), 0).data == got.data, "{name}: a second render differs");
    }
}

#[test]
fn a_curve_on_the_seed_steps_through_designs() {
    let d = dir("seed");
    // The seed from 0 to 480 over the clip: ten designs a frame apart.
    let clip = json!([{ "id": "ac", "start": 0, "length": 48, "target": { "media": "gen", "param": "seed" }, "kind": "curve", "pattern": "pat", "loop": false }]);
    let patterns = json!({ "pat": { "id": "pat", "length": 48, "points": [{ "t": 0, "v": 0 }, { "t": 47, "v": 0.048 }] } });
    let p = project("glyph", json!({ "kind": "emblem", "arrange": "radial" }), clip, patterns);
    let frames: Vec<Frame> = [0, 12, 24, 40].iter().map(|f| render(&d, "seed", &p, *f)).collect();
    for i in 0..frames.len() {
        for j in i + 1..frames.len() {
            assert!(differing(&frames[i], &frames[j]) > 0.01, "frames {i} and {j} of the seed curve show the same design");
        }
    }
    assert!(render(&d, "seed", &p, 24).data == frames[2].data, "the same frame drew differently the second time");
    // Without the curve every frame is the one design.
    let still = project("glyph", json!({ "kind": "emblem", "arrange": "radial" }), json!([]), json!({}));
    assert!(render(&d, "still", &still, 0).data == render(&d, "still", &still, 40).data);
}

#[test]
fn a_project_from_before_the_settings_changed_still_opens() {
    let d = dir("old");
    // Settings the generators had before each kind got its own (Detail, Corner cut, Symmetry / Turns, Edge steps):
    // ignored now, the rest kept.
    let old_glyph = json!({ "seed": 5, "kind": "emblem", "fill": "solid", "fold": 6, "symmetry": "spin", "detail": 7, "chamfer": 0.8, "weight": 0.1, "size": 0.7 });
    let new_glyph = json!({ "seed": 5, "kind": "emblem", "fill": "solid", "fold": 6, "weight": 0.1, "size": 0.7 });
    assert!(render(&d, "glyph-old", &project("glyph", old_glyph, json!([]), json!({})), 0).data == render(&d, "glyph-new", &project("glyph", new_glyph, json!([]), json!({})), 0).data);
    let old_panel = json!({ "seed": 5, "layout": "card", "steps": 6, "depth": 0.5, "round": 0.5, "tabs": 0.3, "text": "SECTOR", "font": "Arial Black", "detail": 5, "weight": 0.09, "chamfer": 0.5 });
    let f = render(&d, "panel-old", &project("panel", old_panel, json!([]), json!({})), 0);
    assert!(f.data.chunks_exact(4).filter(|p| p[3] > 0).count() > 2000, "the old panel drew nothing");
}

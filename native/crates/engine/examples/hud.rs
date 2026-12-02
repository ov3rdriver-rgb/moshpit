//! A sheet of the glyph and panel generators over many seeds, to look at them:
//! `cargo run --release -p engine --example hud -- <out-dir> [kind] [layout] [fill]` writes glyphs.png and panels.png
//! (white ink on grey, plates as they come), 8 × 6 seeds each.

use engine::frame::Frame;
use serde_json::json;

fn sheet(kind: &str, extra: serde_json::Value, cell: (usize, usize), out: &std::path::Path) {
    let (cols, rows) = (8, 6);
    let (cw, ch) = cell;
    let mut all = Frame::from_data(cols * cw, rows * ch, [40u8, 40, 40, 255].repeat(cols * cw * rows * ch));
    for i in 0..cols * rows {
        let mut p = json!({ "seed": i + 1 });
        for (k, v) in extra.as_object().unwrap() {
            p[k] = v.clone();
        }
        let f = engine::generators::draw_generator(kind, p.as_object().unwrap(), cw, ch);
        let (ox, oy) = ((i % cols) * cw, (i / cols) * ch);
        for y in 0..ch {
            for x in 0..cw {
                let s = (y * cw + x) * 4;
                let a = f.data[s + 3] as f32 / 255.0;
                let d = ((oy + y) * cols * cw + ox + x) * 4;
                for c in 0..3 {
                    all.data[d + c] = (f.data[s + c] as f32 * a + all.data[d + c] as f32 * (1.0 - a)).round() as u8;
                }
            }
        }
    }
    engine::io::save_png(out, &all).unwrap();
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let dir = std::path::PathBuf::from(args.first().cloned().unwrap_or_else(|| ".".into()));
    std::fs::create_dir_all(&dir).unwrap();
    let kind = args.get(1).cloned().unwrap_or_else(|| "any".into());
    let layout = args.get(2).cloned().unwrap_or_else(|| "any".into());
    let fill = args.get(3).cloned().unwrap_or_else(|| "any".into());
    // HUD_GLYPH and HUD_PANEL: more settings as JSON, e.g. HUD_GLYPH={"arrange":"grid","bands":5}.
    let more = |name: &str| std::env::var(name).ok().and_then(|v| serde_json::from_str::<serde_json::Value>(&v).ok()).unwrap_or_else(|| json!({}));
    let mut glyph = json!({ "kind": kind, "fill": fill });
    for (k, v) in more("HUD_GLYPH").as_object().unwrap() {
        glyph[k] = v.clone();
    }
    let mut panel = json!({ "layout": layout });
    for (k, v) in more("HUD_PANEL").as_object().unwrap() {
        panel[k] = v.clone();
    }
    sheet("glyph", glyph, (200, 200), &dir.join("glyphs.png"));
    sheet("panel", panel, (240, 240), &dir.join("panels.png"));
    println!("{}", dir.display());
}

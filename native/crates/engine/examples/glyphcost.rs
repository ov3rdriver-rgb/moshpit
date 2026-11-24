//! What Glyphs costs at 1920×1080, warm (stencils made), by style and option.
//! `cargo run --release -p engine --example glyphcost`

use engine::effects::effect;
use engine::frame::Frame;
use engine::params::{Params, resolve};
use std::time::Instant;

fn main() {
    let (w, h) = (1920, 1080);
    let mut img = Frame::new(w, h);
    for (i, px) in img.data.chunks_exact_mut(4).enumerate() {
        let (x, y) = (i % w, i / w);
        px.copy_from_slice(&[(x * 255 / w) as u8, (y * 255 / h) as u8, ((x ^ y) & 255) as u8, 255]);
    }
    let def = effect("ascii").unwrap();
    for set in [
        serde_json::json!({}),
        serde_json::json!({ "chars": "kana", "colour": "steps" }),
        serde_json::json!({ "chars": "kana", "colour": "steps", "glitch": 0.5, "offset": 0.3, "lines": 0.3 }),
        serde_json::json!({ "chars": "halftone", "sizeMap": "detail" }),
        serde_json::json!({ "chars": "strokes" }),
    ] {
        let p = Params(resolve(&def.params, set.as_object().unwrap()));
        let run = |f: f64| {
            let mut c = engine::effect::Ctx { rng: engine::rng::Rng::new(1), k: 1920.0 / 1024.0, sources: &[], frame: f, history: None, previous: None, note: None };
            (def.run)(img.clone(), &p, &mut c)
        };
        run(0.0);
        let t = Instant::now();
        for f in 1..=10 {
            run(f as f64);
        }
        println!("{set}: {:.1} ms", t.elapsed().as_secs_f64() * 100.0);
    }
}

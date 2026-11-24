//! What Pixel sort costs at 1920×1080, warm (lines cached), by setting.
//! `cargo run --release -p engine --example sortcost` (RAYON_NUM_THREADS=1: one thread, as playback runs it)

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
    let def = effect("pixelsort").unwrap();
    for set in [
        serde_json::json!({}),
        serde_json::json!({ "angle": 0 }),
        serde_json::json!({ "mode": "advanced", "angle": 30, "sortBy": "hue" }),
        serde_json::json!({ "mode": "advanced", "stretch": true, "factor": 3, "pop": 0.8, "blur": 6 }),
        serde_json::json!({ "mode": "advanced", "noise": 0.6, "noiseDetail": 3 }),
    ] {
        let p = Params(resolve(&def.params, set.as_object().unwrap()));
        let run = || {
            let mut c = engine::effect::Ctx { rng: engine::rng::Rng::new(1), k: 1920.0 / 1024.0, sources: &[], frame: 0.0, history: None, previous: None, note: None };
            (def.run)(img.clone(), &p, &mut c)
        };
        run();
        let t = Instant::now();
        for _ in 0..5 {
            run();
        }
        println!("{set}: {:.1} ms", t.elapsed().as_secs_f64() * 200.0);
    }
}

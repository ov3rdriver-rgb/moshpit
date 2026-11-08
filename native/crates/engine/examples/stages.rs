//! Where the heavy default-chain effects spend their time at 1080p (a profiling aid; `cargo run --release -p engine --example stages`).

use engine::canvas::Canvas;
use engine::frame::Frame;
use std::time::Instant;

fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1000.0
}

fn main() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../packages/engine/test/goldens/sources/src1.png");
    let img = engine::io::load_png(root).unwrap();
    let cover = engine::params::Params(engine::params::resolve(engine::basemix::base_params(), &model::Obj::new()));
    let f: Frame = engine::pipeline::fit_sources(std::slice::from_ref(&img), 1920, 1080, &cover)[0].frame.clone();
    for _ in 0..3 {
        let t = Instant::now();
        let cv = Canvas::from_frame(&f);
        let a = ms(t);
        let t = Instant::now();
        let mut small = Canvas::new(1024, 576);
        small.ctx().draw_image_sized(&cv.pix, 0.0, 0.0, 1024.0, 576.0);
        let b = ms(t);
        let t = Instant::now();
        let rgba: Vec<u8> = small.pix.pixels().iter().flat_map(|p| [p.red(), p.green(), p.blue(), 255]).collect();
        let c = ms(t);
        let t = Instant::now();
        let bytes = engine::jpeg::encode(&rgba, 1024, 576, 45);
        let d = ms(t);
        let t = Instant::now();
        let dec = engine::jpeg::decode(&bytes).unwrap();
        let e = ms(t);
        let t = Instant::now();
        let back = Canvas::from_frame(&Frame::from_data(dec.width, dec.height, dec.rgba));
        let mut big = Canvas::new(1920, 1080);
        big.ctx().draw_image_sized(&back.pix, 0.0, 0.0, 1920.0, 1080.0);
        let g = ms(t);
        let t = Instant::now();
        let _ = big.to_frame();
        let h = ms(t);
        println!("jpeg: from_frame {a:.1}  down {b:.1}  rgba {c:.1}  encode {d:.1}  decode {e:.1}  up {g:.1}  to_frame {h:.1}");
    }
    // The effect itself, and how its corrupted decodes go.
    let def = engine::effect("jpeg").unwrap();
    let p = engine::params::Params(engine::params::defaults(&def.params));
    let srcs = vec![];
    for seed in 0..4 {
        let mut ctx = engine::Ctx { rng: engine::rng::Rng::new(7 + seed), k: 1.875, sources: &srcs, frame: 0.0, history: None, previous: None, note: None };
        let t = Instant::now();
        (def.run)(f.clone(), &p, &mut ctx);
        println!("jpeg effect, seed {seed}: {:.1} ms", ms(t));
    }
    for kind in ["pixelsort", "noise", "datamosh"] {
        let def = engine::effect(kind).unwrap();
        let p = engine::params::Params(engine::params::defaults(&def.params));
        let mut ctx = engine::Ctx { rng: engine::rng::Rng::new(7), k: 1.875, sources: &srcs, frame: 0.0, history: None, previous: None, note: None };
        let t = Instant::now();
        (def.run)(f.clone(), &p, &mut ctx);
        println!("{kind}: {:.1} ms", ms(t));
    }
}

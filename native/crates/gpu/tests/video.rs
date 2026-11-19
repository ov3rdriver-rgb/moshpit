//! The video GPU's collage base mix (`video::Mixer`) against the CPU's (`basemix::base_mix`): the same pieces from
//! the same random numbers, the generator left where the CPU leaves it, and the same picture within the parity
//! tolerance; modes it doesn't draw are left to the CPU untouched. Skipped without a GPU adapter.

use engine::basemix::{base_mix, base_params};
use engine::effect::Source;
use engine::gpu::Gpu;
use engine::io::load_png;
use engine::params::{Params, resolve};
use engine::pipeline::fit_sources;
use engine::rng::Rng;
use std::path::Path;

fn sources(w: usize, h: usize) -> Vec<Source> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../packages/engine/test/goldens/sources");
    let frames: Vec<_> = (0..3).map(|i| load_png(dir.join(format!("src{i}.png"))).unwrap()).collect();
    fit_sources(&frames, w, h, &Params(resolve(base_params(), &Default::default())))
}

#[test]
fn collage_matches_the_cpu() {
    let Some(g) = gpu::video::VideoGpu::new() else {
        eprintln!("no GPU adapter: skipped");
        return;
    };
    let mixer = gpu::video::Mixer(g);
    for (w, h, set) in [
        (512, 640, serde_json::json!({ "mode": "collage" })),
        (960, 540, serde_json::json!({ "mode": "collage", "count": 33, "snap": 12, "zoom": 0, "rot": 0.3 })),
        (640, 640, serde_json::json!({ "mode": "collage", "count": 60, "zoom": 3, "rot": 1 })),
    ] {
        let b = Params(resolve(base_params(), set.as_object().unwrap()));
        let srcs = sources(w, h);
        let k = w.max(h) as f64 / 1024.0;
        let (mut r1, mut r2) = (Rng::new(4417), Rng::new(4417));
        let want = base_mix(&srcs, w, h, &mut r1, &b, k);
        let got = mixer.base_mix(&srcs, w, h, &mut r2, &b, k).expect("the GPU draws collages");
        assert_eq!(r1.next(), r2.next(), "the generator is left where the CPU leaves it");
        let d = engine::compare::compare(&got, &want);
        println!("{w}x{h} {set}: delta {:.2}, ssim {:.3}", d.delta, d.ssim);
        assert!(d.delta < 1.5 && d.ssim > 0.97, "{w}x{h} {set}: delta {:.2}, ssim {:.3}", d.delta, d.ssim);
    }
    // Other modes: not drawn, and the generator untouched.
    let b = Params(resolve(base_params(), serde_json::json!({ "mode": "strips" }).as_object().unwrap()));
    let mut r = Rng::new(9);
    assert!(mixer.base_mix(&sources(64, 64), 64, 64, &mut r, &b, 0.0625).is_none());
    assert_eq!(r.next(), Rng::new(9).next());
}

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
        (960, 540, serde_json::json!({ "mode": "blocks", "count": 12 })),
        (512, 640, serde_json::json!({ "mode": "strips", "count": 9 })),
        (640, 480, serde_json::json!({ "mode": "strips", "count": 20, "dir": "vertical" })),
    ] {
        let b = Params(resolve(base_params(), set.as_object().unwrap()));
        let srcs = sources(w, h);
        let k = w.max(h) as f64 / 1024.0;
        let (mut r1, mut r2) = (Rng::new(4417), Rng::new(4417));
        let want = base_mix(&srcs, w, h, &mut r1, &b, k);
        let got = mixer.base_mix(&srcs, w, h, &mut r2, &b, k).expect("the GPU draws this mix");
        assert_eq!(r1.next(), r2.next(), "the generator is left where the CPU leaves it");
        let d = engine::compare::compare(&got, &want);
        println!("{w}x{h} {set}: delta {:.2}, ssim {:.3}", d.delta, d.ssim);
        assert!(d.delta < 1.5 && d.ssim > 0.97, "{w}x{h} {set}: delta {:.2}, ssim {:.3}", d.delta, d.ssim);
    }
    // Other modes: not drawn, and the generator untouched.
    let b = Params(resolve(base_params(), serde_json::json!({ "mode": "layer" }).as_object().unwrap()));
    let mut r = Rng::new(9);
    assert!(mixer.base_mix(&sources(64, 64), 64, 64, &mut r, &b, 0.0625).is_none());
    assert_eq!(r.next(), Rng::new(9).next());
}

/// Track blends against the canvas (the CPU composite), every mode, at two opacities, with a layer that is partly
/// see-through.
#[test]
fn track_blends_match_the_cpu() {
    let Some(g) = gpu::video::VideoGpu::new() else {
        eprintln!("no GPU adapter: skipped");
        return;
    };
    let (w, h) = (320, 400);
    let srcs = sources(w, h);
    let below = srcs[0].frame.clone();
    let mut layer = srcs[1].frame.clone();
    for (i, px) in layer.data.chunks_exact_mut(4).enumerate() {
        px[3] = ((i % w) * 255 / w) as u8; // fades in from the left
    }
    for mode in gpu::video::BLENDS {
        for opacity in [1.0, 0.6] {
            let mut c = engine::canvas::Canvas::from_frame(&below);
            let l = engine::canvas::Canvas::from_frame(&layer);
            {
                let mut x = c.ctx();
                x.set_alpha(opacity);
                x.set_composite(if mode == "normal" { "source-over" } else { mode });
                x.draw_image(&l.pix, 0.0, 0.0);
            }
            let want = c.to_frame();
            let got = g.blend(&below, &layer, mode, opacity).expect("a blend the GPU draws");
            let d = engine::compare::compare(&got, &want);
            println!("{mode} at {opacity}: delta {:.2}, ssim {:.3}", d.delta, d.ssim);
            assert!(d.delta < 1.5 && d.ssim > 0.97, "{mode} at {opacity}: delta {:.2}, ssim {:.3}", d.delta, d.ssim);
        }
    }
    assert!(g.blend(&below, &layer, "saturation", 1.0).is_none(), "a blend it doesn't draw is left to the CPU");
}

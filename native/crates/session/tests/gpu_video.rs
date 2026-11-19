//! Video pictures placed on the GPU (`Provider::video_fitted`) against the CPU path they replace (scaled to cover
//! the frame, then fitted by the canvas): a small H.264 clip, fitted by the default cover, by scale + turn +
//! offset, and by contain, the same picture within rounding and resampling. Skipped without a GPU adapter.

use engine::params::{Params, resolve};
use modulate::Media;
use session::files::Files;
use std::sync::Arc;
use timeline::Provider;

fn clip(dir: &std::path::Path) -> String {
    let path = dir.join("gpu-video.mp4");
    let (w, h) = (360, 640);
    let mut out = media::export::Exporter::create_full(media::export::Format::H264, path.to_str().unwrap(), w, h, 24.0, None, media::export::Effort::Fast, media::export::Encoder::Software).unwrap();
    for i in 0..6 {
        let mut f = engine::Frame::new(w, h);
        for y in 0..h {
            for x in 0..w {
                let p = (y * w + x) * 4;
                // Gradients, a moving bar and a checker: edges and colour for the resampling to show up on.
                let bar = (x + i * 20) % 120 < 24;
                let check = ((x / 40) + (y / 40)) % 2 == 0;
                f.data[p] = if bar { 250 } else { (x * 255 / w) as u8 };
                f.data[p + 1] = if check { 200 } else { (y * 255 / h) as u8 };
                f.data[p + 2] = if bar { 30 } else { 120 };
                f.data[p + 3] = 255;
            }
        }
        out.write(&f).unwrap();
    }
    out.finish().unwrap();
    path.to_str().unwrap().to_string()
}

#[test]
fn gpu_placement_matches_the_cpu() {
    let Some(g) = gpu::video::VideoGpu::new() else {
        eprintln!("no GPU adapter: skipped");
        return;
    };
    let dir = std::env::temp_dir().join(format!("moshpit-gpu-video-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = clip(&dir);
    let m: Media = serde_json::from_value(serde_json::json!({
        "id": "v", "name": "gpu-video.mp4", "hash": "h", "width": 360, "height": 640, "origin": "file", "path": path,
        "video": { "fps": 24, "duration": 0.25, "frames": 6, "hasAudio": false }
    }))
    .unwrap();
    let lib = Arc::new(media::Library::new());
    let (cpu, on_gpu) = (Files::new(lib.clone()), Files::new(lib.clone()).with_gpu(Some(g)));
    let (w, h) = (480, 270);
    for (name, fit) in [
        ("cover", serde_json::json!({})),
        ("scale, turn and offset", serde_json::json!({ "scale": 0.8, "turn": 12, "px": 0.1, "py": -0.05 })),
        ("contain", serde_json::json!({ "fit": "contain" })),
    ] {
        let fit = Params(resolve(engine::basemix::base_params(), fit.as_object().unwrap()));
        for index in [0, 3] {
            let (vw, vh) = timeline::cover_size(360.0, 640.0, w, h);
            let raw = cpu.video(&m, index, 24.0, vw, vh).unwrap();
            let want = engine::pipeline::fit_sources(&[raw], w, h, &fit).remove(0).frame;
            let got = on_gpu.video_fitted(&m, index, 24.0, w, h, &fit).expect("placed on the GPU");
            let d = engine::compare::compare(&got, &want);
            println!("{name}, frame {index}: delta {:.2}, ssim {:.3}", d.delta, d.ssim);
            assert!(d.delta < 1.5 && d.ssim > 0.97, "{name}, frame {index}: delta {:.2}, ssim {:.3}", d.delta, d.ssim);
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

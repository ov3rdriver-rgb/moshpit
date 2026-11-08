//! Segmenter and face timings, warm: `cargo run --release -p vision --example bench [-- <models dir>]`.
//! TFLITE_PROFILE=1 adds per-operator times for the last run.
fn main() {
    let dir = std::env::args().nth(1).map(std::path::PathBuf::from).or_else(vision::models_dir).expect("models dir");
    let seg = vision::tflite::Model::read(&std::fs::read(dir.join("selfie_multiclass_256x256.tflite")).unwrap()).unwrap();
    println!("segmenter: {:.2} G multiply-adds a run", seg.macs() as f64 / 1e9);
    let x: Vec<f32> = (0..256 * 256 * 3).map(|i| ((i as f32) * 0.37).sin()).collect();
    let prof = std::env::var_os("TFLITE_PROFILE");
    // SAFETY: single-threaded here, before any other thread reads the environment.
    unsafe { std::env::remove_var("TFLITE_PROFILE") };
    for _ in 0..3 {
        seg.run(&[&x]).unwrap();
    }
    let t = std::time::Instant::now();
    let n = 10;
    for _ in 0..n {
        seg.run(&[&x]).unwrap();
    }
    println!("segmenter: {:.1} ms a run (warm, mean of {n})", t.elapsed().as_secs_f64() * 1000.0 / n as f64);
    if let Some(p) = prof {
        unsafe { std::env::set_var("TFLITE_PROFILE", p) };
        seg.run(&[&x]).unwrap();
    }
    match vision::tflite::gpu::GpuModel::new(&seg) {
        Ok(g) => {
            let cpu = seg.run(&[&x]).unwrap();
            let gpu = g.run(&x).unwrap();
            let diff = cpu[0].iter().zip(&gpu[0]).map(|(a, b)| (a - b).abs()).fold(0f32, f32::max);
            let arg = |v: &[f32]| v.chunks(6).map(|c| c.iter().enumerate().fold((0, f32::MIN), |b, (i, &x)| if x > b.1 { (i, x) } else { b }).0).collect::<Vec<_>>();
            let same = arg(&cpu[0]).iter().zip(arg(&gpu[0])).filter(|(a, b)| **a == *b).count() as f64 / (256.0 * 256.0);
            println!("gpu ({}): largest difference from the CPU {diff:.2e}, same class at {:.3}% of pixels", g.adapter, same * 100.0);
            for _ in 0..3 {
                g.run(&x).unwrap();
            }
            let t = std::time::Instant::now();
            for _ in 0..20 {
                g.run(&x).unwrap();
            }
            println!("gpu segmenter: {:.1} ms a run", t.elapsed().as_secs_f64() * 1000.0 / 20.0);
        }
        Err(e) => println!("gpu: {e}"),
    }
    let m = vision::Models::load(&dir).unwrap();
    let f = engine::Frame::from_data(1280, 720, (0..1280 * 720 * 4).map(|i| (i % 251) as u8).collect());
    for (name, run) in [("segment 720p", 0), ("faces 720p", 1)] {
        let t = std::time::Instant::now();
        for _ in 0..5 {
            if run == 0 {
                m.segment(&f).unwrap();
            } else {
                m.faces(&f).unwrap();
            }
        }
        println!("{name}: {:.1} ms", t.elapsed().as_secs_f64() * 1000.0 / 5.0);
    }
    // Throughput with frames segmented side by side (the player renders several frames at once).
    let m = std::sync::Arc::new(m);
    for par in [1usize, 2, 4, 8] {
        let t = std::time::Instant::now();
        let each = 6;
        std::thread::scope(|s| {
            for p in 0..par {
                let m = m.clone();
                s.spawn(move || {
                    for i in 0..each {
                        let g = engine::Frame::from_data(1280, 720, (0..1280 * 720 * 4).map(|j| ((j + i * 7 + p * 13) % 251) as u8).collect());
                        m.segment(&g).unwrap();
                    }
                });
            }
        });
        println!("{par} at once: {:.1} frames/s", (par * each) as f64 / t.elapsed().as_secs_f64());
    }
}
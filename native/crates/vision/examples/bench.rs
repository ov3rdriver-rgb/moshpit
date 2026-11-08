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
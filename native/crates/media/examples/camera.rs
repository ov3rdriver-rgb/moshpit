//! List the cameras, open the first (or the one named) and save a frame: `cargo run -p media --example camera -- [name] [out.png]`.
fn main() {
    let names = media::camera::list().unwrap_or_else(|e| panic!("{e}"));
    println!("cameras: {names:?}");
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(name) = args.first().cloned().or_else(|| names.first().cloned()) else { return };
    let t = std::time::Instant::now();
    let (w, h) = media::camera::open(&name).unwrap_or_else(|e| panic!("{e}"));
    println!("{name}: {w}x{h}, first frame in {:?}", t.elapsed());
    std::thread::sleep(std::time::Duration::from_millis(500));
    let f = media::camera::frame(&name).expect("a frame");
    let out = args.get(1).cloned().unwrap_or("camera.png".into());
    engine::io::save_png(&out, &f).unwrap();
    println!("saved {out}");
    media::camera::close(&name);
}
//! Camera check: list the cameras, open the first (or the one named), report its size and frame rate over a
//! couple of seconds, then close it. `cargo run -p media --example camera -- [name]`. Saves nothing.
use std::io::Write;
fn main() {
    let t = std::time::Instant::now();
    let say = |m: &str| {
        eprintln!("[{:>6} ms] {m}", t.elapsed().as_millis());
        let _ = std::io::stderr().flush();
    };
    let names = media::camera::list().unwrap_or_else(|e| panic!("{e}"));
    say(&format!("cameras: {names:?}"));
    let Some(name) = std::env::args().nth(1).filter(|a| !a.is_empty()).or_else(|| names.first().cloned()) else { return };
    let (w, h) = media::camera::open(&name).unwrap_or_else(|e| panic!("{e}"));
    say(&format!("{name}: {w}x{h}"));
    let mut seen = 0;
    let mut last = None;
    while t.elapsed().as_secs_f64() < 4.0 {
        if let Some(f) = media::camera::frame(&name) {
            let sum: u64 = f.data.iter().step_by(997).map(|&b| b as u64).sum();
            if last != Some(sum) {
                seen += 1;
                last = Some(sum);
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    say(&format!("{seen} different frames"));
    media::camera::close(&name);
    say("closed");
}
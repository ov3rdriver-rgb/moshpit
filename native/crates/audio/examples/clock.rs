//! How fast the audio clock runs against wall time on this machine's default output device (muted).
fn main() {
    let pcm = std::sync::Arc::new([vec![0f32; 48000 * 10], vec![0f32; 48000 * 10]]);
    let out = audio::clock::Output::start(pcm, 0, true, None);
    let info = out.as_ref().map(|o| format!("{} at {} Hz", o.device, o.rate)).unwrap_or("no device".into());
    let clock = audio::clock::Clock::new(0.0, out);
    let t = std::time::Instant::now();
    for _ in 0..8 {
        std::thread::sleep(std::time::Duration::from_millis(500));
        println!("wall {:.3} s, clock {:.3} s, following audio {}", t.elapsed().as_secs_f64(), clock.now(), clock.following_audio());
    }
    println!("{info}");
}
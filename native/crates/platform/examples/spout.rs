//! Spout from the command line: `cargo run -p platform --example spout -- list` (the senders and the active one),
//! `-- receive [name]` (one picture from a sender, the active one by default: its size and mean colour),
//! `-- send [name] [seconds]` (a moving test pattern for a receiver to pick up).

use platform::spout;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str).unwrap_or("list") {
        "list" => {
            println!("senders: {:?}", spout::senders());
            println!("active: {:?}", spout::active());
        }
        "receive" => {
            let name = args.get(1).cloned().or_else(spout::active).expect("no Spout sender");
            let (w, h, px) = spout::receive(&name).unwrap_or_else(|e| panic!("{e}"));
            let mut sum = [0u64; 4];
            for p in px.chunks_exact(4) {
                for c in 0..4 {
                    sum[c] += p[c] as u64;
                }
            }
            let n = (w * h).max(1) as u64;
            println!("{name}: {w}x{h}, mean rgba {:?}", sum.map(|s| s / n));
        }
        "send" => {
            let name = args.get(1).map(String::as_str).unwrap_or("spout-example");
            let secs: f64 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(10.0);
            let s = spout::Sender::start(name).unwrap_or_else(|e| panic!("{e}"));
            println!("sending as {}", s.name());
            let t = std::time::Instant::now();
            let (w, h) = (640, 360);
            while t.elapsed().as_secs_f64() < secs {
                let k = (t.elapsed().as_secs_f64() * 60.0) as usize;
                let mut px = vec![0u8; w * h * 4];
                for (i, p) in px.chunks_exact_mut(4).enumerate() {
                    let (x, y) = (i % w, i / w);
                    p.copy_from_slice(&[((x + k) % 256) as u8, (y % 256) as u8, 128, 255]);
                }
                s.send(w, h, px);
                std::thread::sleep(std::time::Duration::from_millis(16));
            }
            println!("{} frames, {} dropped", s.stats().frames.load(std::sync::atomic::Ordering::Relaxed), s.stats().dropped.load(std::sync::atomic::Ordering::Relaxed));
        }
        other => eprintln!("unknown command {other}: list, receive [name], send [name] [seconds]"),
    }
}

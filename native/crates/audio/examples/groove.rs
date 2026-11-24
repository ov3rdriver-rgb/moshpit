//! A made-up 4/4 groove as a WAV, for checking beats, bars and transients by eye and by ear: a lead-in, then a
//! kick on 1 and 3, a snare on 2 and 4, hats on the eighths and a chord that changes every bar, at 120 BPM.
//! `cargo run --release -p audio --example groove -- out.wav [seconds]`

fn main() {
    let mut args = std::env::args().skip(1);
    let out = args.next().unwrap_or_else(|| "groove.wav".into());
    let seconds: f64 = args.next().and_then(|s| s.parse().ok()).unwrap_or(24.0);
    let rate = 44100.0;
    let n = (seconds * rate) as usize;
    let mut pcm = vec![0f64; n];
    let mut seed = 0x9e3779b97f4a7c15u64;
    let mut noise = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 11) as f64 / (1u64 << 53) as f64 * 2.0 - 1.0
    };
    let chords: [[f64; 3]; 4] = [[261.6, 329.6, 392.0], [220.0, 261.6, 329.6], [174.6, 220.0, 261.6], [196.0, 246.9, 293.7]];
    let (lead, beat) = (0.3, 0.5);
    let tau = 2.0 * std::f64::consts::PI;
    let mut i = 0;
    while lead + (i + 1) as f64 * beat < seconds {
        let s0 = ((lead + i as f64 * beat) * rate) as usize;
        let len = (beat * rate) as usize;
        if i % 2 == 0 {
            for k in 0..(0.12 * rate) as usize {
                let t = k as f64 / rate;
                pcm[(s0 + k).min(n - 1)] += 0.9 * (tau * (50.0 + 90.0 * (-t * 30.0).exp()) * t).sin() * (-t * 18.0).exp();
            }
        } else {
            // A snare: a 190 Hz body and noise low-passed around 3 kHz.
            let mut lp = 0.0;
            for k in 0..(0.1 * rate) as usize {
                let t = k as f64 / rate;
                lp += (noise() - lp) * 0.35;
                pcm[(s0 + k).min(n - 1)] += (lp * 0.8 + (tau * 190.0 * t).sin() * 0.4) * (-t * 30.0).exp();
            }
        }
        for half in 0..2 {
            let mut last = 0.0;
            for k in 0..(0.03 * rate) as usize {
                let v = noise();
                pcm[(s0 + half * len / 2 + k).min(n - 1)] += (v - last) * 0.18 * (-(k as f64 / rate) * 120.0).exp();
                last = v;
            }
        }
        let chord = chords[(i / 4) % 4];
        for k in 0..len {
            let t = (s0 + k) as f64 / rate;
            pcm[(s0 + k).min(n - 1)] += chord.iter().map(|f| (tau * f * t).sin()).sum::<f64>() * 0.05;
        }
        i += 1;
    }
    // 16-bit mono PCM WAV.
    let data: Vec<u8> = pcm.iter().flat_map(|v| ((v.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes()).collect();
    let mut wav = Vec::with_capacity(44 + data.len());
    wav.extend(b"RIFF");
    wav.extend((36 + data.len() as u32).to_le_bytes());
    wav.extend(b"WAVEfmt ");
    wav.extend(16u32.to_le_bytes());
    wav.extend(1u16.to_le_bytes());
    wav.extend(1u16.to_le_bytes());
    wav.extend((rate as u32).to_le_bytes());
    wav.extend((rate as u32 * 2).to_le_bytes());
    wav.extend(2u16.to_le_bytes());
    wav.extend(16u16.to_le_bytes());
    wav.extend(b"data");
    wav.extend((data.len() as u32).to_le_bytes());
    wav.extend(data);
    std::fs::write(&out, wav).unwrap();
    println!("{out}: {seconds} s at 120 BPM, first downbeat at {lead} s");
}

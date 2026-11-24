//! The beat grid, downbeats and transients on made-up music with known answers: a 4/4 groove (kick on 1 and 3,
//! snare on 2 and 4, hats on the eighths, a chord that changes every bar) after a lead-in, steady and drifting.

const RATE: f64 = 22050.0;

fn noise(seed: &mut u64) -> f64 {
    *seed ^= *seed << 13;
    *seed ^= *seed >> 7;
    *seed ^= *seed << 17;
    (*seed >> 11) as f64 / (1u64 << 53) as f64 * 2.0 - 1.0
}

/// The groove, with beat times from `beat_at(i)`, and the beats it put down.
fn groove(seconds: f64, lead: f64, beat_at: &dyn Fn(usize) -> f64) -> (Vec<f32>, Vec<f64>) {
    let n = (seconds * RATE) as usize;
    let mut pcm = vec![0f64; n];
    let mut seed = 0x9e3779b97f4a7c15u64;
    let chords: [[f64; 3]; 4] = [[261.6, 329.6, 392.0], [220.0, 261.6, 329.6], [174.6, 220.0, 261.6], [196.0, 246.9, 293.7]];
    let mut beats = vec![];
    let mut i = 0;
    loop {
        let t0 = lead + beat_at(i);
        let t1 = lead + beat_at(i + 1);
        if t1 >= seconds {
            break;
        }
        beats.push(t0);
        let s0 = (t0 * RATE) as usize;
        let len = ((t1 - t0) * RATE) as usize;
        // Kick on 1 and 3, snare on 2 and 4.
        if i % 2 == 0 {
            for k in 0..(0.12 * RATE) as usize {
                let tt = k as f64 / RATE;
                let f = 50.0 + 90.0 * (-tt * 30.0).exp();
                pcm[(s0 + k).min(n - 1)] += 0.9 * (2.0 * std::f64::consts::PI * f * tt).sin() * (-tt * 18.0).exp();
            }
        } else {
            // A snare: a 190 Hz body and noise low-passed around 3 kHz (where a snare's rattle sits).
            let mut lp = 0.0;
            for k in 0..(0.1 * RATE) as usize {
                let tt = k as f64 / RATE;
                let body = (2.0 * std::f64::consts::PI * 190.0 * tt).sin() * 0.4;
                lp += (noise(&mut seed) - lp) * 0.6;
                pcm[(s0 + k).min(n - 1)] += (lp * 0.8 + body) * (-tt * 30.0).exp();
            }
        }
        // Hats on the eighths: short, bright clicks (noise, differenced).
        for half in 0..2 {
            let h0 = s0 + half * len / 2;
            let mut last = 0.0;
            for k in 0..(0.03 * RATE) as usize {
                let v = noise(&mut seed);
                pcm[(h0 + k).min(n - 1)] += (v - last) * 0.18 * (-(k as f64 / RATE) * 120.0).exp();
                last = v;
            }
        }
        // The bar's chord, held through each beat.
        let chord = chords[(i / 4) % 4];
        for k in 0..len {
            let tt = (s0 + k) as f64 / RATE;
            let v: f64 = chord.iter().map(|f| (2.0 * std::f64::consts::PI * f * tt).sin()).sum::<f64>() * 0.05;
            pcm[(s0 + k).min(n - 1)] += v;
        }
        i += 1;
    }
    (pcm.iter().map(|v| v.clamp(-1.0, 1.0) as f32).collect(), beats)
}

fn near(got: &[f64], want: &[f64], tol: f64) -> f64 {
    want.iter().filter(|w| got.iter().any(|g| (g - *w).abs() <= tol)).count() as f64 / want.len().max(1) as f64
}

#[test]
fn steady_groove() {
    let (pcm, beats) = groove(24.0, 0.3, &|i| i as f64 * 0.5);
    let a = audio::analyze(&pcm, RATE);
    println!("tempo {:?}; {} beats (want {}), {} downbeats, first {:?}; {} transients", a.tempo, a.beats.len(), beats.len(), a.downbeats.len(), a.downbeats.first(), a.transients.len());
    assert!((a.tempo.bpm - 120.0).abs() < 1.0, "tempo {}", a.tempo.bpm);
    let hit = near(&a.beats, &beats[1..beats.len() - 1], 0.03);
    assert!(hit > 0.9, "beats found: {:.0}%", hit * 100.0);
    // Bars start on beats 0, 4, 8…: the downbeats land there, not on the snare or the third beat.
    let bars: Vec<f64> = beats.iter().step_by(4).copied().collect();
    let on = near(&a.downbeats, &bars[1..bars.len() - 1], 0.03);
    assert!(on > 0.85, "downbeats on bar starts: {:.0}% ({:?} vs {:?})", on * 100.0, &a.downbeats[..4.min(a.downbeats.len())], &bars[..4]);
    // Transients: kicks low, snares mid, hats (between the beats) high.
    let at = |t: f64| a.transients.iter().find(|x| (x.t - t).abs() <= 0.03);
    let kicks: Vec<_> = beats.iter().step_by(2).filter_map(|t| at(*t)).collect();
    let snares: Vec<_> = beats.iter().skip(1).step_by(2).filter_map(|t| at(*t)).collect();
    let hats: Vec<_> = beats.iter().filter_map(|t| at(*t + 0.25)).collect();
    let share = |v: &[&audio::Transient], b: &str| v.iter().filter(|x| x.band == b).count() as f64 / v.len().max(1) as f64;
    println!("kicks low {:.0}%, snares mid {:.0}%, hats high {:.0}% ({} {} {})", share(&kicks, "low") * 100.0, share(&snares, "mid") * 100.0, share(&hats, "high") * 100.0, kicks.len(), snares.len(), hats.len());
    assert!(kicks.len() as f64 > beats.len() as f64 / 2.0 * 0.8 && share(&kicks, "low") > 0.8);
    assert!(share(&snares, "mid") > 0.7, "snares");
    assert!(hats.len() as f64 > beats.len() as f64 * 0.6 && share(&hats, "high") > 0.7, "hats");
    assert!(a.transients.iter().all(|x| (0.0..=1.0).contains(&x.strength)));
}

#[test]
fn drifting_groove() {
    // 118 BPM speeding up to about 124 over 30 s: one fixed grid drifts off, the tracked beats follow.
    let beat_at = |i: usize| {
        let mut t = 0.0;
        for k in 0..i {
            t += 60.0 / (118.0 + 6.0 * (k as f64 / 60.0).min(1.0));
        }
        t
    };
    let (pcm, beats) = groove(30.0, 0.2, &beat_at);
    let a = audio::analyze(&pcm, RATE);
    let fixed: Vec<f64> = (0..200).map(|i| a.tempo.offset + i as f64 * 60.0 / a.tempo.bpm).collect();
    let (tracked, grid) = (near(&a.beats, &beats[1..beats.len() - 1], 0.035), near(&fixed, &beats[1..beats.len() - 1], 0.035));
    println!("drift: tracked {:.0}%, fixed grid {:.0}%", tracked * 100.0, grid * 100.0);
    assert!(tracked > 0.85 && tracked > grid, "the tracked beats follow the drift");
}

#[test]
fn fast_tempos_read_as_themselves() {
    // Drum and bass at 174 BPM, and a 90 BPM groove: their own tempos, not a 2/3 or 3/2 relative (a 174 BPM jungle
    // track used to read 115.4).
    for bpm in [174.0, 90.0, 140.0] {
        let (pcm, _) = groove(24.0, 0.1, &|i| i as f64 * 60.0 / bpm);
        let a = audio::analyze(&pcm, RATE);
        println!("{bpm}: read {}", a.tempo.bpm);
        assert!((a.tempo.bpm - bpm).abs() < 0.6, "{bpm} BPM read as {}", a.tempo.bpm);
    }
}

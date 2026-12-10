//! The metronome: short clicks mixed into a 48 kHz stereo buffer on the beats of a tempo, the bar's first beat
//! higher and louder.

const RATE: f64 = 48000.0;

/// The times (seconds) of the beats within `seconds`, and whether each starts a bar. `offset` is where a bar's
/// first beat falls (beats before it count back from it).
pub fn beats(bpm: f64, offset: f64, beats_per_bar: f64, seconds: f64) -> Vec<(f64, bool)> {
    if !(bpm.is_finite() && bpm > 0.0 && seconds > 0.0 && offset.is_finite()) {
        return vec![];
    }
    let beat = 60.0 / bpm;
    let per = beats_per_bar.round().max(1.0) as i64;
    let mut k = (-offset / beat).ceil() as i64;
    let mut out = vec![];
    loop {
        let t = offset + k as f64 * beat;
        if t >= seconds {
            return out;
        }
        if t >= 0.0 {
            out.push((t, k.rem_euclid(per) == 0));
        }
        k += 1;
    }
}

/// Mix a click into `pcm` (48 kHz stereo) on each beat: 25 ms of a decaying sine, 1760 Hz on a bar's first beat and
/// 880 Hz on the others, at `level` (0-1).
pub fn mix(pcm: &mut [Vec<f32>; 2], bpm: f64, offset: f64, beats_per_bar: f64, level: f32) {
    let len = pcm[0].len().min(pcm[1].len());
    let n = (0.025 * RATE) as usize;
    for (t, first) in beats(bpm, offset, beats_per_bar, len as f64 / RATE) {
        let at = (t * RATE).round() as usize;
        let (hz, gain) = if first { (1760.0, level) } else { (880.0, level * 0.7) };
        for i in 0..n.min(len.saturating_sub(at)) {
            let x = i as f64 / RATE;
            let v = ((std::f64::consts::TAU * hz * x).sin() * (-x * 180.0).exp()) as f32 * gain;
            pcm[0][at + i] += v;
            pcm[1][at + i] += v;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn beats_fall_on_the_grid_and_bars_start_at_the_offset() {
        // 120 BPM, bar 1 at 0.25 s, 4 beats a bar, 3 s: beats every 0.5 s from 0.25; bars at 0.25 and 2.25.
        let b = beats(120.0, 0.25, 4.0, 3.0);
        assert_eq!(b.iter().map(|x| x.0).collect::<Vec<_>>(), [0.25, 0.75, 1.25, 1.75, 2.25, 2.75]);
        assert_eq!(b.iter().map(|x| x.1).collect::<Vec<_>>(), [true, false, false, false, true, false]);
        // An offset a bar in: the beats before it count back, so the bar still starts there.
        let b = beats(120.0, 1.0, 4.0, 2.0);
        assert_eq!(b, [(0.0, false), (0.5, false), (1.0, true), (1.5, false)]);
        assert!(beats(0.0, 0.0, 4.0, 2.0).is_empty());
        assert!(beats(120.0, 0.0, 4.0, 0.0).is_empty());
    }

    #[test]
    fn clicks_land_on_the_beats_and_nowhere_else() {
        let mut pcm = [vec![0f32; 48000], vec![0f32; 48000]];
        mix(&mut pcm, 120.0, 0.0, 4.0, 0.5);
        let loud = |a: usize, b: usize| pcm[0][a..b].iter().fold(0f32, |m, v| m.max(v.abs()));
        assert!(loud(0, 1200) > 0.3, "the first beat clicks");
        assert!(loud(24000, 25200) > 0.2, "the second beat clicks");
        assert!(loud(0, 1200) > loud(24000, 25200), "the bar's first beat is louder");
        assert_eq!(loud(1300, 23900), 0.0);
        assert_eq!(pcm[0], pcm[1]);
        // A click at the very end doesn't run past the buffer.
        let mut short = [vec![0f32; 24010], vec![0f32; 24010]];
        mix(&mut short, 120.0, 0.0, 4.0, 0.5);
        assert_eq!(short[0].len(), 24010);
    }
}

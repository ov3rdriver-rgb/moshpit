//! Kick, snare, hat and downbeat triggers: the detected hits of a track's sound by band, and its bars, placed
//! where the clip plays them (its start and in-point).

use modulate::{FeatureData, FileSampler, Hit, Tempo};
use serde_json::json;
use std::collections::HashMap;

#[test]
fn hits_by_band_and_downbeats() {
    // A clip of the song from 1 s in, starting at 2 s on the timeline (30 fps).
    let comp: modulate::Comp = serde_json::from_value(json!({
        "id": "c", "fps": 30, "frames": 300, "longSide": 512, "aspect": "1:1", "background": "black", "seed": 1,
        "tracks": [], "audio": [{ "id": "a", "clips": [{ "id": "k", "start": 60, "length": 150, "media": "m", "in": 1.0 }] }],
        "triggers": []
    }))
    .unwrap();
    let data = FeatureData {
        rate: 100.0,
        onsets: vec![1.0, 1.5, 1.75, 2.0, 2.5],
        transients: vec![
            Hit { t: 1.0, band: "low".into() },
            Hit { t: 1.5, band: "mid".into() },
            Hit { t: 1.75, band: "high".into() },
            Hit { t: 2.0, band: "low".into() },
            Hit { t: 2.5, band: "mid".into() },
            Hit { t: 0.5, band: "low".into() },
        ],
        downbeats: vec![0.5, 1.0, 3.0],
        ..Default::default()
    };
    let s = FileSampler::new(std::slice::from_ref(&comp), &[("m".into(), "h".into())], HashMap::from([("h".to_string(), data)]));
    let tempo = Tempo { bpm: 120.0, offset: 0.0, beats_per_bar: 4.0 };
    let hits = |source: &str| {
        let tr: modulate::Trigger = serde_json::from_value(json!({ "id": "t", "on": true, "source": source, "action": "reseed" })).unwrap();
        modulate::triggers::trigger_hits(&tr, &comp, 299.0, &tempo, &[], Some(&s))
    };
    // Song second t plays at 2 + (t - 1) s: frames 60 + (t - 1) * 30. Hits before the in-point don't play.
    assert_eq!(hits("kick"), vec![60.0, 90.0]);
    assert_eq!(hits("snare"), vec![75.0, 105.0]);
    assert_eq!(hits("hat"), vec![83.0]);
    assert_eq!(hits("downbeat"), vec![60.0, 120.0]);
    assert_eq!(hits("onset").len(), 5);
}

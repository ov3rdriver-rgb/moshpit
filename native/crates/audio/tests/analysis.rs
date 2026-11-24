//! The analysis against TypeScript's on the same PCM (packages/media: `pnpm --filter @moshpit/media oracle`).

use std::path::PathBuf;

#[test]
fn analysis_matches_typescript() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/oracle");
    let raw = std::fs::read(dir.join("beat.f32")).unwrap();
    let pcm: Vec<f32> = raw.chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect();
    let want: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(dir.join("beat.json")).unwrap()).unwrap();
    let rate = want["rate"].as_f64().unwrap();
    let a = audio::analyze(&pcm, rate);
    let w: audio::Analysis = serde_json::from_value(want["analysis"].clone()).unwrap();
    let diff = |x: &[u8], y: &[u8]| x.iter().zip(y).filter(|(a, b)| a != b).count();
    println!("rms {} of {} differ, flux {}, bands {:?}", diff(&a.rms, &w.rms), w.rms.len(), diff(&a.flux, &w.flux), a.bands.iter().zip(&w.bands).map(|(x, y)| diff(x, y)).collect::<Vec<_>>());
    println!("onsets {} vs {}, tempo {:?} vs {:?}, key {:?} vs {:?}", a.onsets.len(), w.onsets.len(), a.tempo, w.tempo, a.key, w.key);
    assert_eq!(a.rms, w.rms);
    assert_eq!(a.flux, w.flux);
    assert_eq!(a.bands, w.bands);
    assert_eq!(a.onsets, w.onsets);
    // The tempo is changed on purpose (DECISIONS.md: TypeScript parity): the beat was made at 124 BPM, which the
    // native analysis reads (fitted through its tracked beats); TypeScript's read 125. The phase, read at the
    // right tempo now, is within 30 ms of TypeScript's; the confidence matches.
    assert_eq!(a.tempo.bpm, 124.0, "the synthetic beat's own tempo");
    assert!((a.tempo.offset - w.tempo.offset).abs() <= 0.03 && a.tempo.confidence == w.tempo.confidence, "{:?} vs {:?}", a.tempo, w.tempo);
    assert_eq!(a.key, w.key);
    let p: Vec<u8> = serde_json::from_value(want["peaks"].clone()).unwrap();
    assert_eq!(audio::peaks(&pcm, rate, 100.0), p);
}
/// Real songs against the Electron app's cached analyses (opt-in: AUDIO_PAIRS="<cache json>=<audio file>;…").
/// Decoding differs (FilmCraft and its resampler here, ffmpeg there), so this measures closeness, not identity.
#[test]
#[ignore]
fn real_songs_against_the_electron_cache() {
    let pairs = std::env::var("AUDIO_PAIRS").unwrap_or_default();
    let lib = media::Library::new();
    for pair in pairs.split(';').filter(|s| !s.is_empty()) {
        let (cache, path) = pair.split_once('=').unwrap();
        let want: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(cache).unwrap()).unwrap();
        let w: audio::Analysis = serde_json::from_value(want["analysis"].clone()).unwrap();
        let t = std::time::Instant::now();
        let pcm = lib.mono(path, 22050).unwrap();
        let decode = t.elapsed().as_secs_f64();
        let t = std::time::Instant::now();
        let a = audio::analyze(&pcm, 22050.0);
        let analyse = t.elapsed().as_secs_f64();
        let mad = |x: &[u8], y: &[u8]| x.iter().zip(y).map(|(a, b)| a.abs_diff(*b) as f64).sum::<f64>() / x.len().min(y.len()).max(1) as f64;
        let bands = a.bands.iter().zip(&w.bands).map(|(x, y)| mad(x, y)).fold(0.0f64, f64::max);
        let matched = a.onsets.iter().filter(|o| w.onsets.iter().any(|p| (*o - p).abs() <= 0.011)).count();
        let name = std::path::Path::new(path).file_name().unwrap().to_string_lossy();
        println!("{name}");
        println!("  {:.1} s, {} vs {} hops; decode {decode:.1} s, analyse {analyse:.1} s", a.duration, a.rms.len(), w.rms.len());
        println!("  mean byte difference: level {:.2}, flux {:.2}, worst band {bands:.2}", mad(&a.rms, &w.rms), mad(&a.flux, &w.flux));
        println!("  onsets {} vs {} ({matched} within 10 ms); tempo {} vs {} BPM; key {} vs {}", a.onsets.len(), w.onsets.len(), a.tempo.bpm, w.tempo.bpm, a.key.map(|k| k.name).unwrap_or_default(), w.key.map(|k| k.name).unwrap_or("-".into()));
    }
}

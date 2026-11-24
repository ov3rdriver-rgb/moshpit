//! Analyses kept on disk by media hash (as the Electron app keeps its own), and a feature sampler over a
//! timeline's audio tracks built from them.

use crate::analysis::{Analysis, analyze};
use media::Library;
use modulate::{FeatureData, FileSampler, Timeline};
use std::collections::HashMap;
use std::path::PathBuf;

/// Where analyses are kept.
pub fn dir() -> PathBuf {
    let base = std::env::var("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(|_| std::env::temp_dir());
    base.join("moshpit-native").join("analysis")
}

/// The analysis kept for a hash, if one was made (nothing is analysed).
pub fn cached(hash: &str) -> Option<Analysis> {
    let key: String = hash.chars().take(24).collect();
    if key.is_empty() {
        return None;
    }
    serde_json::from_str(&std::fs::read_to_string(dir().join(format!("{key}.json"))).ok()?).ok().filter(|a: &Analysis| a.version >= crate::analysis::VERSION)
}

/// The analysis of a file (made now and kept if there is none for its hash).
pub fn analysis_for(lib: &Library, path: &str, hash: &str) -> Result<Analysis, String> {
    let key: String = hash.chars().take(24).collect();
    let file = dir().join(format!("{key}.json"));
    if let Ok(text) = std::fs::read_to_string(&file) {
        // Kept analyses older than this one's version are made again (they lack the beat grid and transients).
        if let Ok(a) = serde_json::from_str::<Analysis>(&text)
            && a.version >= crate::analysis::VERSION
        {
            return Ok(a);
        }
    }
    let pcm = lib.mono(path, 22050)?;
    let a = analyze(&pcm, 22050.0);
    if !key.is_empty() {
        let _ = std::fs::create_dir_all(dir());
        let _ = std::fs::write(&file, serde_json::to_string(&a).unwrap_or_default());
    }
    Ok(a)
}

/// The modulation crate's view of an analysis.
pub fn features(a: &Analysis) -> FeatureData {
    let f = |v: &[u8]| v.iter().map(|x| *x as f64).collect::<Vec<f64>>();
    FeatureData {
        rate: a.rate,
        rms: f(&a.rms),
        bands: a.bands.iter().map(|b| f(b)).collect(),
        flux: f(&a.flux),
        onsets: a.onsets.clone(),
        transients: a.transients.iter().map(|t| modulate::Hit { t: t.t, band: t.band.clone() }).collect(),
        downbeats: a.downbeats.clone(),
    }
}

/// A sampler over every audio track of the timeline, analysing the files its audio clips play (None when no comp
/// has audio clips). Files that can't be read are skipped, with a note.
pub fn sampler(lib: &Library, tl: &Timeline, notes: &mut Vec<String>) -> Option<FileSampler> {
    let used: Vec<&str> = tl.comps.iter().flat_map(|c| c.audio.iter().flat_map(|t| t.clips.iter().map(|k| k.media.as_str()))).collect();
    if used.is_empty() {
        return None;
    }
    let mut data = HashMap::new();
    for m in tl.media.iter().filter(|m| used.contains(&m.id.as_str())) {
        if data.contains_key(&m.hash) {
            continue;
        }
        let Some(path) = &m.path else { continue };
        match analysis_for(lib, path, &m.hash) {
            Ok(a) => {
                data.insert(m.hash.clone(), features(&a));
            }
            Err(e) => notes.push(format!("{}: no analysis ({e})", m.name)),
        }
    }
    let hashes: Vec<(String, String)> = tl.media.iter().map(|m| (m.id.clone(), m.hash.clone())).collect();
    Some(FileSampler::new(&tl.comps, &hashes, data))
}

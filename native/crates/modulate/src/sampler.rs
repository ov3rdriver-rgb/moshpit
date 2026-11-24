//! Audio features for audio-driven automation, onset seeds and onset triggers (automation.ts `makeSampler`):
//! a feature of an audio track at a comp time, read from the analysis of whichever audio clip plays there.

use crate::types::{AudioTrack, Comp};
use model::types::js_round;
use std::collections::HashMap;

/// "focus" (native) is the comp look's EQ window: the mean of the bands it covers.
pub const AUDIO_FEATURES: [&str; 12] = ["level", "onsets", "flux", "focus", "sub", "bass", "low mid", "mid", "upper mid", "presence", "brilliance", "air"];

fn band(feature: &str) -> Option<usize> {
    ["sub", "bass", "low mid", "mid", "upper mid", "presence", "brilliance", "air"].iter().position(|b| *b == feature)
}

/// What a host supplies for audio-driven automation.
pub trait FeatureSampler {
    /// The feature's raw value (0–1) at `seconds` of comp time, sampled at 100 per second.
    fn sample(&self, track: &str, feature: &str, seconds: f64) -> f64;
    /// How many onsets the track has had up to `seconds` of comp time.
    fn onset_count(&self, track: &str, seconds: f64) -> f64;
    /// Every onset on the track, in comp seconds, ascending.
    fn onsets(&self, track: &str) -> Vec<f64>;
    /// Detected hits of one kind on the track, in comp seconds, ascending: "kick", "snare" and "hat" (the
    /// transients in the low, mid and high bands) and "downbeat" (the first beat of each detected bar).
    fn hits(&self, _track: &str, _kind: &str) -> Vec<f64> {
        vec![]
    }
}

/// A transient as the analysis keeps it.
#[derive(Clone, Debug, Default, serde::Deserialize)]
pub struct Hit {
    pub t: f64,
    #[serde(default)]
    pub band: String,
}

/// The analysis of one audio file (the media package's AudioAnalysis): values 0–255 at `rate` per second.
#[derive(Clone, Debug, Default, serde::Deserialize)]
pub struct FeatureData {
    pub rate: f64,
    pub rms: Vec<f64>,
    pub bands: Vec<Vec<f64>>,
    pub flux: Vec<f64>,
    /// Seconds into the file.
    pub onsets: Vec<f64>,
    /// The transients with their bands, and the downbeats (analyses from version 2).
    #[serde(default)]
    pub transients: Vec<Hit>,
    #[serde(default)]
    pub downbeats: Vec<f64>,
}

/// A sampler over a timeline's audio tracks, with analysis looked up by media hash.
pub struct FileSampler {
    tracks: HashMap<String, (AudioTrack, f64)>,
    hash_of: HashMap<String, String>,
    analysis: HashMap<String, FeatureData>,
}

impl FileSampler {
    pub fn new(comps: &[Comp], media: &[(String, String)], analysis: HashMap<String, FeatureData>) -> FileSampler {
        let mut tracks = HashMap::new();
        for c in comps {
            for t in &c.audio {
                tracks.insert(t.id.clone(), (t.clone(), c.fps));
            }
        }
        FileSampler { tracks, hash_of: media.iter().cloned().collect(), analysis }
    }
    /// Times (seconds into each file, from of) as comp seconds, for the clips that play them, ascending.
    fn times(&self, track: &str, of: &dyn Fn(&FeatureData) -> Vec<f64>) -> Vec<f64> {
        let Some((t, fps)) = self.tracks.get(track) else { return vec![] };
        let mut out = Vec::new();
        for k in &t.clips {
            let Some(d) = self.data(&k.media) else { continue };
            let (from, to) = (k.in_, k.in_ + k.length / fps);
            for o in of(d) {
                if o >= from && o < to {
                    out.push(o - k.in_ + k.start / fps);
                }
            }
        }
        out.sort_by(|a, b| a.partial_cmp(b).unwrap());
        out
    }
    fn data(&self, media: &str) -> Option<&FeatureData> {
        self.analysis.get(self.hash_of.get(media).map(String::as_str).unwrap_or(""))
    }
}

impl FeatureSampler for FileSampler {
    fn sample(&self, track: &str, feature: &str, seconds: f64) -> f64 {
        let Some((t, fps)) = self.tracks.get(track) else { return 0.0 };
        let f = seconds * fps;
        let Some(clip) = t.clips.iter().find(|k| f >= k.start && f < k.start + k.length) else { return 0.0 };
        let Some(d) = self.data(&clip.media) else { return 0.0 };
        let inner = clip.in_ + seconds - clip.start / fps;
        let i = js_round(inner * d.rate);
        if feature == "onsets" {
            return if d.onsets.iter().any(|o| (o - inner).abs() < 0.5 / d.rate) { 1.0 } else { 0.0 };
        }
        let arr = match feature {
            "level" => Some(&d.rms),
            "flux" => Some(&d.flux),
            b => band(b).and_then(|i| d.bands.get(i)),
        };
        let v = if i >= 0.0 { arr.and_then(|a| a.get(i as usize)).copied().unwrap_or(0.0) } else { 0.0 };
        v / 255.0
    }
    fn onsets(&self, track: &str) -> Vec<f64> {
        self.times(track, &|d| d.onsets.clone())
    }
    fn hits(&self, track: &str, kind: &str) -> Vec<f64> {
        let band = match kind {
            "kick" => "low",
            "snare" => "mid",
            "hat" => "high",
            "downbeat" => return self.times(track, &|d| d.downbeats.clone()),
            _ => return vec![],
        };
        self.times(track, &|d| d.transients.iter().filter(|h| h.band == band).map(|h| h.t).collect())
    }
    fn onset_count(&self, track: &str, seconds: f64) -> f64 {
        let Some((t, fps)) = self.tracks.get(track) else { return 0.0 };
        let mut n = 0.0;
        for k in &t.clips {
            let Some(d) = self.data(&k.media) else { continue };
            let (from, to, up_to) = (k.in_, k.in_ + k.length / fps, k.in_ + seconds - k.start / fps);
            n += d.onsets.iter().filter(|o| **o >= from && **o < to && **o <= up_to).count() as f64;
        }
        n
    }
}

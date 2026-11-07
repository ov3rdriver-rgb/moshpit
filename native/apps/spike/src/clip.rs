//! An H.264 track in an MP4/MOV: its decoder configuration and its samples (access units), read into memory.

use anyhow::{Context, Result, anyhow, bail};
use filmcraft_isobmff::{CodecConfig, TrackKind};

/// One coded picture: its bytes (length-prefixed NAL units, as stored in the MP4) and whether it's a keyframe.
pub struct Au {
    pub data: Vec<u8>,
    pub key: bool,
    pub pts: i64,
}

pub struct Clip {
    pub name: String,
    pub avcc: Vec<u8>,
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    pub aus: Vec<Au>,
}

impl Clip {
    pub fn open(path: &str) -> Result<Self> {
        let bytes = std::fs::read(path).with_context(|| format!("reading {path}"))?;
        let file = filmcraft_isobmff::open(&bytes).map_err(|e| anyhow!("{e}"))?;
        let (index, track) = file
            .tracks
            .iter()
            .enumerate()
            .find(|(_, t)| t.kind == TrackKind::Video && !t.samples.is_empty())
            .ok_or_else(|| anyhow!("no video track"))?;
        let CodecConfig::Avc(avc) = &track.entries.first().ok_or_else(|| anyhow!("no sample entry"))?.codec else {
            bail!("not H.264");
        };
        let mut aus = Vec::with_capacity(track.samples.len());
        for (i, s) in track.samples.iter().enumerate() {
            let data = file.read_sample(&bytes, index, i).map_err(|e| anyhow!("{e}"))?;
            aus.push(Au { data, key: s.is_sync, pts: s.pts });
        }
        let dur = track.samples.iter().map(|s| s.duration as f64).sum::<f64>();
        let fps = if dur > 0.0 { track.samples.len() as f64 * track.timescale as f64 / dur } else { 24.0 };
        let name = std::path::Path::new(path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        Ok(Self { name, avcc: avc.to_bytes(), width: track.width, height: track.height, fps, aus })
    }

    pub fn keyframes(&self) -> usize {
        self.aus.iter().filter(|a| a.key).count()
    }
}

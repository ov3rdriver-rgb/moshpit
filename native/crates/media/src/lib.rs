//! Media (L2): decoding through FilmCraft's codecs (MP4/MOV, Matroska and the rest, H.264, HEVC, ProRes, VP9,
//! AV1; AAC, MP3, FLAC, WAV…), the audio mixdown of a comp, and export: H.264 + AAC in MP4, ProRes 4444 with
//! alpha + PCM in MOV, PNG sequences. No ffmpeg.

pub mod camera;
pub mod export;
pub mod hwenc;
pub mod mix;
pub mod mosh;
pub mod webm;
pub mod yuv;

use engine::Frame;
use engine::canvas::Canvas;
use filmcraft_media::{FrameRequest, SharedSource};
use filmcraft_time::Tick;
use std::collections::HashMap;
use std::path::Path;
use std::sync::Mutex;

/// Open media files by path, each opened once.
#[derive(Default)]
pub struct Library {
    sources: Mutex<HashMap<String, Result<SharedSource, String>>>,
}

impl Library {
    pub fn new() -> Library {
        Library::default()
    }

    /// Open a file. When FilmCraft can't decode its picture (MPEG-4 Part 2, WMV, …) and an ffmpeg is available,
    /// it is transcoded once to a ProRes LT proxy (with its sound) and the proxy opens instead (NATIVE-PLAN §5.9).
    pub fn open(&self, path: &str) -> Result<SharedSource, String> {
        if let Some(s) = self.sources.lock().unwrap().get(path) {
            return s.clone();
        }
        let direct = open_streaming(Path::new(path)).map_err(|e| format!("{path}: {e}"));
        let s = match direct {
            Ok(src) if decodable(&src) => Ok(src),
            other => {
                let why = match &other {
                    Ok(_) => format!("{path}: no decoder for its video"),
                    Err(e) => e.clone(),
                };
                match proxy::make(path) {
                    Ok(Some(p)) => open_streaming(&p).map_err(|e| format!("{path} (proxy {}): {e}", p.display())),
                    Ok(None) => Err(format!("{why}. An ffmpeg that can write ProRes or DNxHD (on the PATH, or set MOSHPIT_FFMPEG) opens it through a proxy")),
                    Err(e) => Err(format!("{why}; making a proxy failed: {e}")),
                }
            }
        };
        self.sources.lock().unwrap().insert(path.to_string(), s.clone());
        s
    }

    /// The video frame shown at `seconds` (the nearest frame, as ffmpeg's fps filter picks), as straight RGBA8
    /// scaled to w×h.
    pub fn video_frame(&self, path: &str, seconds: f64, w: usize, h: usize) -> Result<Frame, String> {
        let src = self.open(path)?;
        let info = src.info();
        let rate = info.video.as_ref().map(|v| v.frame_rate.num as f64 / v.frame_rate.den.max(1) as f64).filter(|r| *r > 0.0).unwrap_or(25.0);
        let t = (seconds + 0.5 / rate).max(0.0);
        let vf = src.video_frame(FrameRequest::full(Tick::from_seconds_f64(t))).map_err(|e| format!("{path}: {e}"))?;
        let f = Frame::from_data(vf.width as usize, vf.height as usize, vf.to_rgba8());
        Ok(if f.width == w && f.height == h { f } else { scale(&f, w, h) })
    }

    /// `seconds` of a file's sound from `start`, as 48 kHz stereo (mono doubled; silence past the end).
    pub fn audio(&self, path: &str, start: f64, seconds: f64) -> Result<[Vec<f32>; 2], String> {
        let src = self.open(path)?;
        let n = (seconds * RATE as f64).round().max(0.0) as usize;
        let from = (start * RATE as f64).round() as i64;
        let b = src.audio(from, n, RATE).map_err(|e| format!("{path}: {e}"))?;
        let mut l = b.channels.first().cloned().unwrap_or_default();
        let mut r = b.channels.get(1).cloned().unwrap_or_else(|| l.clone());
        l.resize(n, 0.0);
        r.resize(n, 0.0);
        Ok([l, r])
    }

    /// A file's whole sound as mono at `rate` (the channels averaged), as the analysis reads it.
    pub fn mono(&self, path: &str, rate: u32) -> Result<Vec<f32>, String> {
        let src = self.open(path)?;
        let n = (src.info().duration.seconds() * rate as f64).round().max(0.0) as usize;
        let b = src.audio(0, n, rate).map_err(|e| format!("{path}: {e}"))?;
        let ch = b.channels.len().max(1) as f32;
        let len = b.channels.iter().map(Vec::len).max().unwrap_or(0);
        Ok((0..len).map(|i| b.channels.iter().map(|c| c.get(i).copied().unwrap_or(0.0)).sum::<f32>() / ch).collect())
    }

    /// Seconds of sound a file has (0 when it has none).
    pub fn audio_duration(&self, path: &str) -> f64 {
        self.open(path).map(|s| if s.info().has_audio() { s.info().duration.seconds() } else { 0.0 }).unwrap_or(0.0)
    }
}

/// Open a file read in place as the decoder asks for it (MP4/MOV, Matroska, WAV…), or whole when no streaming
/// reader takes its format.
fn open_streaming(path: &Path) -> Result<SharedSource, String> {
    let reader: filmcraft_media::SharedReader = std::sync::Arc::new(filmcraft_media::reader::FileReader::open(path).map_err(|e| e.to_string())?);
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    filmcraft_media::reader::open_reader(&name, reader, &filmcraft_codecs::reader_openers(), &filmcraft_codecs::openers()).map_err(|e| e.to_string())
}

/// Whether a source's picture (if it has one) decodes.
fn decodable(src: &SharedSource) -> bool {
    !src.info().has_video() || src.video_frame(FrameRequest::full(Tick(0))).is_ok()
}

/// The ffmpeg fallback: an ffmpeg the user has, never bundled.
pub mod proxy {
    use std::path::{Path, PathBuf};
    use std::process::{Command, Stdio};

    static CHOSEN: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

    /// The ffmpeg the app's settings name (tried before `MOSHPIT_FFMPEG` and the PATH); None clears it.
    pub fn set_ffmpeg(path: Option<String>) {
        *CHOSEN.lock().unwrap_or_else(|e| e.into_inner()) = path.filter(|p| !p.trim().is_empty());
    }

    /// The ffmpeg to use and the proxy encoder it has: the settings' choice, `MOSHPIT_FFMPEG`, else `ffmpeg` on the
    /// PATH, the first that runs and can write ProRes or DNxHD (both of which FilmCraft decodes). None when none does.
    pub fn ffmpeg() -> Option<(String, &'static [&'static str])> {
        const ENCODERS: [(&str, &[&str]); 3] = [
            ("prores_ks", &["-c:v", "prores_ks", "-profile:v", "1", "-pix_fmt", "yuv422p10le"]),
            ("prores", &["-c:v", "prores", "-profile:v", "1", "-pix_fmt", "yuv422p10le"]),
            ("dnxhd", &["-c:v", "dnxhd", "-profile:v", "dnxhr_sq", "-pix_fmt", "yuv422p"]),
        ];
        let chosen = CHOSEN.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let candidates = chosen.into_iter().chain(std::env::var("MOSHPIT_FFMPEG").ok()).chain(["ffmpeg".to_string()]);
        for c in candidates {
            let Ok(o) = Command::new(&c).args(["-hide_banner", "-encoders"]).stdin(Stdio::null()).output() else { continue };
            let list = String::from_utf8_lossy(&o.stdout).into_owned();
            let has = |name: &str| list.lines().any(|l| l.split_whitespace().nth(1) == Some(name));
            if let Some((_, args)) = ENCODERS.iter().find(|(n, _)| has(n)) {
                return Some((c, args));
            }
        }
        None
    }

    /// Where proxies are kept.
    pub fn dir() -> PathBuf {
        let base = std::env::var("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(|_| std::env::temp_dir());
        base.join("moshpit-native").join("proxies")
    }

    /// The proxy of a file (made now if it doesn't exist), or None without an ffmpeg.
    pub fn make(path: &str) -> Result<Option<PathBuf>, String> {
        let meta = std::fs::metadata(path).map_err(|e| format!("{path}: {e}"))?;
        let stamp = meta.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
        let key = engine::rng::hash_str(&format!("{path}|{}|{stamp}", meta.len()));
        let stem = Path::new(path).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let out = dir().join(format!("{stem}-{key:08x}.mov"));
        if out.exists() {
            return Ok(Some(out));
        }
        let Some((ff, enc)) = ffmpeg() else { return Ok(None) };
        std::fs::create_dir_all(dir()).map_err(|e| e.to_string())?;
        let tmp = out.with_extension("part.mov");
        let o = Command::new(&ff)
            .args(["-v", "error", "-nostdin", "-y", "-i", path, "-map", "0:v:0", "-map", "0:a:0?"])
            .args(enc)
            .args(["-c:a", "pcm_s16le"])
            .arg(&tmp)
            .output()
            .map_err(|e| format!("{ff}: {e}"))?;
        if !o.status.success() {
            let _ = std::fs::remove_file(&tmp);
            return Err(String::from_utf8_lossy(&o.stderr).lines().last().unwrap_or("ffmpeg failed").to_string());
        }
        std::fs::rename(&tmp, &out).map_err(|e| e.to_string())?;
        Ok(Some(out))
    }
}

/// The mix and export sample rate.
pub const RATE: u32 = 48000;

/// Scale a frame to w×h (bilinear, as the canvas draws images).
pub fn scale(f: &Frame, w: usize, h: usize) -> Frame {
    let src = Canvas::from_frame(f);
    let mut c = Canvas::new(w, h);
    c.ctx().draw_image_sized(&src.pix, 0.0, 0.0, w as f64, h as f64);
    c.to_frame()
}

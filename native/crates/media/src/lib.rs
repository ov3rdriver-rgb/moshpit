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
pub use filmcraft_frame::{Chroma, PixelData, VideoFrame};
use filmcraft_media::{FrameRequest, SharedSource};
use filmcraft_time::Tick;
use std::collections::HashMap;
use std::path::Path;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex, OnceLock};

/// Open media files by path, each opened once.
#[derive(Default)]
pub struct Library {
    sources: Mutex<HashMap<String, Result<SharedSource, String>>>,
    /// Video frames decoded and scaled ahead (`video_frame_ahead`), by (path, frame, width, height), and the
    /// readers making them.
    ahead: Mutex<Ahead>,
    /// Woken whenever a reader finishes a frame or stops.
    made: std::sync::Condvar,
}

/// What a reader makes: a frame scaled to a size as RGBA, or the decoded picture as it comes (YUV planes, for
/// the GPU to convert and place).
#[derive(Clone)]
enum Made {
    Rgba(Frame),
    Raw(Arc<VideoFrame>),
}

type Slot = Arc<OnceLock<Result<Made, String>>>;
/// (path, frame, width, height, raw): a raw lane's size is the picture's own (for the memory count).
type AheadKey = (String, i64, usize, usize, bool);
type LaneKey = (String, usize, usize, bool);

/// Frames made ahead (oldest first, so the oldest go first) and one reader per file and size.
#[derive(Default)]
struct Ahead {
    slots: HashMap<AheadKey, Slot>,
    order: VecDeque<AheadKey>,
    bytes: usize,
    lanes: HashMap<LaneKey, Lane>,
}

/// A file's reader: it decodes `next`, then the frames after it, up to `until`.
struct Lane {
    next: i64,
    until: i64,
    running: bool,
}

impl Ahead {
    /// The slot for a frame (new and empty if there isn't one), dropping the oldest past the memory cap.
    fn slot(&mut self, key: AheadKey) -> Slot {
        if let Some(s) = self.slots.get(&key) {
            return s.clone();
        }
        let s: Slot = Arc::new(OnceLock::new());
        self.bytes += bytes_of(&key);
        self.slots.insert(key.clone(), s.clone());
        self.order.push_back(key);
        while self.bytes > KEEP_BYTES && self.order.len() > 8 {
            if let Some(old) = self.order.pop_front() {
                self.bytes -= bytes_of(&old);
                self.slots.remove(&old);
            }
        }
        s
    }
}

/// What a frame made ahead takes (raw pictures: 8-bit 4:2:0, about 1.5 bytes a pixel).
fn bytes_of(k: &AheadKey) -> usize {
    if k.4 { k.2 * k.3 * 3 / 2 } else { k.2 * k.3 * 4 }
}

/// The read-ahead's threads (a quarter of the cores, at least two).
fn ahead_pool() -> &'static rayon::ThreadPool {
    static P: OnceLock<rayon::ThreadPool> = OnceLock::new();
    P.get_or_init(|| {
        let n = std::thread::available_parallelism().map_or(4, |n| n.get()).div_ceil(4).max(2);
        rayon::ThreadPoolBuilder::new().num_threads(n).thread_name(|i| format!("read-ahead {i}")).build().expect("read-ahead threads")
    })
}

/// How far past the latest frame asked for a reader decodes, and the memory frames made ahead may take.
const READ_AHEAD: i64 = 4;
const KEEP_BYTES: usize = 768 << 20;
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

    /// As `video_frame`, through one reader per file and size that decodes its frames in order, a few ahead of the
    /// latest asked for, on threads of its own. Renders of several frames at once (playback and export render in
    /// parallel) then don't make one decoder jump back and forth (asked out of order, it starts again from a key
    /// frame), and a clip of several videos decodes them side by side.
    pub fn video_frame_ahead(self: &Arc<Self>, path: &str, seconds: f64, w: usize, h: usize) -> Result<Frame, String> {
        match self.ahead(path, seconds, Some((w, h)))? {
            Made::Rgba(f) => Ok(f),
            Made::Raw(_) => Err("read-ahead mixed up its frames".into()),
        }
    }

    /// The decoded picture shown at `seconds` as it comes from the decoder (planar YUV for most video), read ahead
    /// as `video_frame_ahead` does: for the GPU, which converts and places it in one pass.
    pub fn video_raw_ahead(self: &Arc<Self>, path: &str, seconds: f64) -> Result<Arc<VideoFrame>, String> {
        match self.ahead(path, seconds, None)? {
            Made::Raw(v) => Ok(v),
            Made::Rgba(_) => Err("read-ahead mixed up its frames".into()),
        }
    }

    /// The decoded picture shown at `seconds`, as it comes.
    pub fn video_raw(&self, path: &str, seconds: f64) -> Result<Arc<VideoFrame>, String> {
        let src = self.open(path)?;
        let rate = rate_of(&src);
        let t = (seconds + 0.5 / rate).max(0.0);
        src.video_frame(FrameRequest::full(Tick::from_seconds_f64(t))).map_err(|e| format!("{path}: {e}"))
    }

    fn make(&self, path: &str, n: i64, rate: f64, size: Option<(usize, usize)>) -> Result<Made, String> {
        let s = n as f64 / rate;
        match size {
            Some((w, h)) => self.video_frame(path, s, w, h).map(Made::Rgba),
            None => self.video_raw(path, s).map(Made::Raw),
        }
    }

    fn ahead(self: &Arc<Self>, path: &str, seconds: f64, size: Option<(usize, usize)>) -> Result<Made, String> {
        let src = self.open(path)?;
        let rate = rate_of(&src);
        // The frame `video_frame` picks for `seconds`.
        let n = ((seconds + 0.5 / rate).max(0.0) * rate).floor() as i64;
        let (w, h) = size.unwrap_or_else(|| src.info().video.as_ref().map_or((1920, 1080), |v| (v.width as usize, v.height as usize)));
        let lane: LaneKey = (path.to_string(), w, h, size.is_none());
        let mut a = self.ahead.lock().unwrap_or_else(|e| e.into_inner());
        let slot = a.slot((path.to_string(), n, w, h, size.is_none()));
        if let Some(v) = slot.get() {
            self.want(&mut a, &lane, n, rate);
            return v.clone();
        }
        self.want(&mut a, &lane, n, rate);
        loop {
            if let Some(v) = slot.get() {
                return v.clone();
            }
            // The reader has gone past this frame (or stopped) and it isn't here: a jump back, or dropped for
            // memory. Made here instead.
            if a.lanes.get(&lane).is_none_or(|l| !l.running || l.next > n) {
                drop(a);
                return slot.get_or_init(|| self.make(path, n, rate, size)).clone();
            }
            a = self.made.wait(a).unwrap_or_else(|e| e.into_inner());
        }
    }

    /// Asks a file's reader for frame `n` and a few after it, starting it if it's idle. A jump (a seek, a loop
    /// back) moves it there.
    fn want(self: &Arc<Self>, a: &mut Ahead, lane: &LaneKey, n: i64, rate: f64) {
        let l = a.lanes.entry(lane.clone()).or_insert(Lane { next: n, until: n, running: false });
        if n < l.next - 2 * READ_AHEAD || n > l.next + 8 * READ_AHEAD {
            l.next = n;
            l.until = n;
        }
        l.until = l.until.max(n + READ_AHEAD);
        if l.running {
            return;
        }
        l.running = true;
        let (lib, lane) = (self.clone(), lane.clone());
        ahead_pool().spawn(move || lib.read(lane, rate));
    }

    /// A reader: decode frames in order until there's nothing more wanted.
    fn read(&self, lane: LaneKey, rate: f64) {
        let size = (!lane.3).then_some((lane.1, lane.2));
        loop {
            let (i, slot) = {
                let mut a = self.ahead.lock().unwrap_or_else(|e| e.into_inner());
                let Some(l) = a.lanes.get_mut(&lane) else { return };
                if l.next > l.until {
                    l.running = false;
                    self.made.notify_all();
                    return;
                }
                let i = l.next;
                l.next += 1;
                (i, a.slot((lane.0.clone(), i, lane.1, lane.2, lane.3)))
            };
            slot.get_or_init(|| self.make(&lane.0, i, rate, size));
            self.made.notify_all();
        }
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

/// An 8-bit planar Y'CbCr picture's planes, with the constants FilmCraft's display conversion (`to_rgba8`) turns
/// it into R'G'B' 0–255 with: (luma scale, luma offset, Cr→R, Cr→G, Cb→G, Cb→B).
pub struct YuvPlanes<'a> {
    pub y: &'a [u8],
    pub u: &'a [u8],
    pub v: &'a [u8],
    pub cw: usize,
    pub ch: usize,
    pub coeffs: [f32; 6],
}

/// The planes of a picture that converts as plain 8-bit Y'CbCr (no alpha, BT.709 or sRGB transfer: the pictures
/// `to_rgba8` converts directly), else None (convert it with `to_rgba8`).
pub fn yuv_planes(f: &VideoFrame) -> Option<YuvPlanes<'_>> {
    let PixelData::Yuv8 { planes, chroma, alpha: None } = &f.data else { return None };
    if !matches!(f.color.transfer, filmcraft_color::Transfer::Bt709 | filmcraft_color::Transfer::Srgb) || f.par.0 != f.par.1 {
        return None;
    }
    let (w, h) = (f.width as usize, f.height as usize);
    let (sx, sy) = chroma.shifts();
    let (cw, ch) = (w.div_ceil(1 << sx), h.div_ceil(1 << sy));
    if planes[0].len() < w * h || planes[1].len() < cw * ch || planes[2].len() < cw * ch {
        return None;
    }
    let (kr, kb) = f.color.matrix.kr_kb();
    let kg = 1.0 - kr - kb;
    let (ys, yo, cs) = match f.color.range {
        filmcraft_color::Range::Limited => (255.0 / 219.0, 16.0, 255.0 / 224.0),
        filmcraft_color::Range::Full => (1.0, 0.0, 1.0),
    };
    let (crr, cbb) = (2.0 * (1.0 - kr) * cs, 2.0 * (1.0 - kb) * cs);
    Some(YuvPlanes { y: &planes[0], u: &planes[1], v: &planes[2], cw, ch, coeffs: [ys, yo, crr, crr * kr / kg, cbb * kb / kg, cbb] })
}

/// A source's picture rate (25 when it doesn't say).
fn rate_of(src: &SharedSource) -> f64 {
    src.info().video.as_ref().map(|v| v.frame_rate.num as f64 / v.frame_rate.den.max(1) as f64).filter(|r| *r > 0.0).unwrap_or(25.0)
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

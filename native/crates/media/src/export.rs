//! Export: frames in, a file out. H.264 (High, 4:2:0, BT.709) with AAC-LC 256 kbps in MP4; ProRes 4444 with
//! alpha (10-bit, BT.709) with 16-bit PCM in MOV; PNG sequences (name_00001.png…, numbered from 1 as ffmpeg's
//! image2 writer numbers them); VP9 with alpha + Opus in WebM (webm.rs); GIF (a palette per frame, 1-bit alpha,
//! looping). The formats and audio choices follow the Electron app's export.

use crate::RATE;
use crate::yuv::{rgba_to_420_8, rgba_to_444_10};
use engine::Frame;
use filmcraft_isobmff::{AvcConfig, Brand, ColorInfo, FourCc, Mp4Writer, PcmConfig, SampleEntry, TrackConfig, WriteSample, WriterOptions};
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    H264,
    ProRes4444,
    PngSeq,
    /// VP9 with alpha + Opus (.webm).
    Vp9,
    Gif,
    /// Sound only: 24-bit stereo PCM (.wav), written by `write_wav` (no Exporter).
    Wav,
}

impl Format {
    pub fn parse(s: &str) -> Option<Format> {
        match s {
            "h264" | "mp4" => Some(Format::H264),
            "prores4444" | "prores" | "mov" => Some(Format::ProRes4444),
            "png-seq" | "png" => Some(Format::PngSeq),
            "vp9" | "webm" => Some(Format::Vp9),
            "gif" => Some(Format::Gif),
            "wav" => Some(Format::Wav),
            _ => None,
        }
    }
    /// The format an output path asks for: .mp4, .mov, or a PNG pattern.
    pub fn of_path(p: &str) -> Option<Format> {
        let l = p.to_ascii_lowercase();
        if l.ends_with(".mp4") || l.ends_with(".m4v") {
            Some(Format::H264)
        } else if l.ends_with(".mov") {
            Some(Format::ProRes4444)
        } else if l.ends_with(".png") {
            Some(Format::PngSeq)
        } else if l.ends_with(".webm") {
            Some(Format::Vp9)
        } else if l.ends_with(".gif") {
            Some(Format::Gif)
        } else if l.ends_with(".wav") {
            Some(Format::Wav)
        } else {
            None
        }
    }
    pub fn has_audio(self) -> bool {
        !matches!(self, Format::PngSeq | Format::Gif)
    }
    /// The names `parse` takes, for messages.
    pub const NAMES: &'static str = "h264, prores4444, vp9, gif, png-seq, wav";
    pub const ALL: [Format; 6] = [Format::H264, Format::ProRes4444, Format::Vp9, Format::Gif, Format::PngSeq, Format::Wav];
    /// Sound only: no picture is rendered.
    pub fn sound_only(self) -> bool {
        self == Format::Wav
    }
    /// The file extension (PNG sequences: png).
    pub fn ext(self) -> &'static str {
        match self {
            Format::H264 => "mp4",
            Format::ProRes4444 => "mov",
            Format::PngSeq => "png",
            Format::Vp9 => "webm",
            Format::Gif => "gif",
            Format::Wav => "wav",
        }
    }
    /// The label the export dialog shows.
    pub fn label(self) -> &'static str {
        match self {
            Format::H264 => "H.264 + AAC (.mp4)",
            Format::ProRes4444 => "ProRes 4444 with alpha (.mov)",
            Format::PngSeq => "PNG sequence",
            Format::Vp9 => "VP9 with alpha + Opus (.webm)",
            Format::Gif => "GIF (looping, 1-bit alpha)",
            Format::Wav => "WAV, sound only (24-bit)",
        }
    }
}

/// Write stereo sound (48 kHz floats, clipped to ±1) as a 24-bit PCM WAV.
pub fn write_wav(path: &str, pcm: &[Vec<f32>; 2]) -> Result<(), String> {
    let n = pcm[0].len().min(pcm[1].len());
    let bytes = (n * 6) as u32;
    let mut d: Vec<u8> = Vec::with_capacity(44 + n * 6);
    d.extend_from_slice(b"RIFF");
    d.extend_from_slice(&(36 + bytes).to_le_bytes());
    d.extend_from_slice(b"WAVEfmt ");
    d.extend_from_slice(&16u32.to_le_bytes());
    d.extend_from_slice(&1u16.to_le_bytes());
    d.extend_from_slice(&2u16.to_le_bytes());
    d.extend_from_slice(&RATE.to_le_bytes());
    d.extend_from_slice(&(RATE * 6).to_le_bytes());
    d.extend_from_slice(&6u16.to_le_bytes());
    d.extend_from_slice(&24u16.to_le_bytes());
    d.extend_from_slice(b"data");
    d.extend_from_slice(&bytes.to_le_bytes());
    for i in 0..n {
        for ch in pcm {
            let v = (ch[i].clamp(-1.0, 1.0) as f64 * 8_388_607.0).round() as i32;
            d.extend_from_slice(&v.to_le_bytes()[..3]);
        }
    }
    std::fs::write(path, d).map_err(|e| format!("{path}: {e}"))
}

/// The frame rate as a rational (whole rates exact, others to a thousandth).
fn rational(fps: f64) -> (u32, u32) {
    if (fps - fps.round()).abs() < 1e-9 { (fps.round() as u32, 1) } else { ((fps * 1000.0).round() as u32, 1000) }
}

/// The PNG file of frame `i` (0-based) of a sequence: a `%0Nd` pattern filled in, or `name_00001.png`.
pub fn png_path(pattern: &str, i: usize) -> PathBuf {
    let n = i + 1;
    if let Some(at) = pattern.find('%') {
        let rest = &pattern[at + 1..];
        let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
        if rest[digits.len()..].starts_with('d') {
            let width = digits.trim_start_matches('0').parse::<usize>().unwrap_or(0);
            let num = format!("{n:0width$}");
            return PathBuf::from(format!("{}{num}{}", &pattern[..at], &rest[digits.len() + 1..]));
        }
    }
    let p = Path::new(pattern);
    let stem = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    p.with_file_name(format!("{stem}_{n:05}.png"))
}

/// How hard the H.264 encoder works. Fast is the default: glitched footage (fresh grain every frame) costs the
/// software encoder 40 ms a 1080p frame at Fast and 90 ms at Balanced, and the Electron app's hardware encoder
/// is closer to Fast in quality.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Effort {
    #[default]
    Fast,
    Balanced,
    Best,
}

impl Effort {
    pub fn parse(s: &str) -> Option<Effort> {
        match s {
            "fast" => Some(Effort::Fast),
            "balanced" => Some(Effort::Balanced),
            "best" => Some(Effort::Best),
            _ => None,
        }
    }
}

/// Which H.264 encoder: the OS's hardware one when there is one (the default, as the Electron app exports), or
/// the software one (FilmCraft's; the same file on every machine).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Encoder {
    #[default]
    Auto,
    Hardware,
    Software,
}

impl Encoder {
    pub fn parse(s: &str) -> Option<Encoder> {
        match s {
            "auto" => Some(Encoder::Auto),
            "hardware" | "hw" => Some(Encoder::Hardware),
            "software" | "sw" => Some(Encoder::Software),
            _ => None,
        }
    }
}

/// The hardware encoder's file: the MP4 track can only be made once its first keyframe brings the SPS and PPS,
/// so sound written before that waits.
#[cfg(windows)]
struct HwSink {
    enc: crate::hwenc::HwEncoder,
    file: Option<BufWriter<File>>,
    mux: Option<Mp4Writer<BufWriter<File>>>,
    vt: usize,
    at: Option<usize>,
    aac: Option<filmcraft_aac::Encoder>,
    pending: Vec<Vec<u8>>,
    num: u32,
    den: u32,
    size: (u16, u16),
}

#[cfg(windows)]
impl HwSink {
    fn put(&mut self, packets: Vec<crate::hwenc::Packet>) -> Result<(), String> {
        for p in packets {
            let nals = crate::hwenc::nal_units(&p.data);
            let kind = |n: &&[u8]| n.first().map_or(0, |b| b & 31);
            if self.mux.is_none() {
                let sps: Vec<Vec<u8>> = nals.iter().filter(|n| kind(n) == 7).map(|n| n.to_vec()).collect();
                let pps: Vec<Vec<u8>> = nals.iter().filter(|n| kind(n) == 8).map(|n| n.to_vec()).collect();
                if sps.is_empty() || pps.is_empty() {
                    return Err("the hardware encoder's first frame has no SPS/PPS".into());
                }
                let mut mux = Mp4Writer::new(self.file.take().ok_or("no file")?, WriterOptions::new(Brand::Mp4)).map_err(io)?;
                let mut entry = SampleEntry::avc(AvcConfig::new(sps, pps, 4), self.size.0, self.size.1);
                if let Some(v) = entry.video.as_mut() {
                    v.color = Some(ColorInfo::Nclx { primaries: 1, transfer: 1, matrix: 1, full_range: false });
                }
                self.vt = mux.add_track(TrackConfig::new(entry, self.num)).map_err(io)?;
                if let Some(aac) = &self.aac {
                    let mut c = TrackConfig::new(SampleEntry::aac(aac.audio_specific_config(), 2, RATE), RATE);
                    c.media_start = Some(aac.priming_samples() as i64);
                    let at = mux.add_track(c).map_err(io)?;
                    for au in self.pending.drain(..) {
                        mux.write_sample(at, WriteSample { data: &au, duration: 1024, composition_offset: 0, is_sync: true }).map_err(io)?;
                    }
                    self.at = Some(at);
                }
                self.mux = Some(mux);
            }
            let mut data = Vec::with_capacity(p.data.len() + 16);
            let mut key = p.key;
            for n in &nals {
                match kind(n) {
                    7 | 8 | 9 => continue,
                    5 => key = true,
                    _ => {}
                }
                data.extend_from_slice(&(n.len() as u32).to_be_bytes());
                data.extend_from_slice(n);
            }
            let mux = self.mux.as_mut().unwrap();
            mux.write_sample(self.vt, WriteSample { data: &data, duration: self.den, composition_offset: 0, is_sync: key }).map_err(io)?;
        }
        Ok(())
    }
    fn audio(&mut self, au: Vec<u8>) -> Result<(), String> {
        match (&mut self.mux, self.at) {
            (Some(mux), Some(at)) => mux.write_sample(at, WriteSample { data: &au, duration: 1024, composition_offset: 0, is_sync: true }).map_err(io),
            _ => {
                self.pending.push(au);
                Ok(())
            }
        }
    }
}


enum Sink {
    Png { pattern: String },
    #[cfg(windows)]
    Hw(Box<HwSink>),
    H264 { enc: Box<filmcraft_h264enc::Encoder>, mux: Mp4Writer<BufWriter<File>>, vt: usize, at: Option<usize>, aac: Option<filmcraft_aac::Encoder>, den: u32 },
    ProRes { enc: filmcraft_prores::Encoder, mux: Mp4Writer<BufWriter<File>>, vt: usize, at: Option<usize>, den: u32 },
    Webm(Box<crate::webm::Webm>),
    Gif { enc: Box<gif::Encoder<BufWriter<File>>>, cs_per_frame: f64, clock: f64, emitted: u64 },
}

/// A file being written.
pub struct Exporter {
    pub format: Format,
    /// The picture size encoded (H.264 pads odd sizes to even ones).
    pub width: usize,
    pub height: usize,
    sink: Sink,
    frames: usize,
    /// The mixdown, 48 kHz stereo, written as the picture catches up with it.
    audio: Option<[Vec<f32>; 2]>,
    audio_done: usize,
    fps: f64,
}

fn io<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

impl Exporter {
    /// Start a file of w×h frames at `fps`, with `audio` (48 kHz stereo) when the format carries sound.
    pub fn create(format: Format, out: &str, w: usize, h: usize, fps: f64, audio: Option<[Vec<f32>; 2]>) -> Result<Exporter, String> {
        Self::create_with(format, out, w, h, fps, audio, Effort::Fast)
    }

    /// `create` with an H.264 encoder effort.
    #[allow(clippy::too_many_arguments)]
    pub fn create_with(format: Format, out: &str, w: usize, h: usize, fps: f64, audio: Option<[Vec<f32>; 2]>, effort: Effort) -> Result<Exporter, String> {
        Self::create_full(format, out, w, h, fps, audio, effort, Encoder::Auto)
    }

    /// `create` with an H.264 encoder effort (software) and a choice of encoder.
    #[allow(clippy::too_many_arguments)]
    pub fn create_full(format: Format, out: &str, w: usize, h: usize, fps: f64, audio: Option<[Vec<f32>; 2]>, effort: Effort, encoder: Encoder) -> Result<Exporter, String> {
        let (num, den) = rational(fps);
        let audio = audio.filter(|_| format.has_audio()).filter(|a| !a[0].is_empty());
        let (width, height, sink) = match format {
            Format::Wav => return Err("A WAV export is sound only: it has no pictures to write.".into()),
            Format::PngSeq => {
                if let Some(dir) = png_path(out, 0).parent().filter(|d| !d.as_os_str().is_empty()) {
                    std::fs::create_dir_all(dir).map_err(io)?;
                }
                (w, h, Sink::Png { pattern: out.to_string() })
            }
            Format::H264 => {
                let (w2, h2) = (w + w % 2, h + h % 2);
                // The Electron app's bitrate: a quarter bit per pixel per frame, at least 4 Mbps.
                let mbps = ((w2 * h2) as f64 * fps / 1e6 * 0.25).round().max(4.0) as u32;
                let keyint = (fps * 2.0).round().max(1.0) as u32;
                #[cfg(windows)]
                if encoder != Encoder::Software {
                    match crate::hwenc::HwEncoder::new(w2, h2, num, den, mbps * 1_000_000, keyint) {
                        Ok(enc) => {
                            let aac = match &audio {
                                Some(_) => Some(filmcraft_aac::Encoder::new(filmcraft_aac::EncoderConfig::cbr(RATE, 2, 256_000)).map_err(io)?),
                                None => None,
                            };
                            let file = BufWriter::new(File::create(out).map_err(io)?);
                            let hw = HwSink { enc, file: Some(file), mux: None, vt: 0, at: None, aac, pending: vec![], num, den, size: (w2 as u16, h2 as u16) };
                            return Ok(Exporter { format, width: w2, height: h2, sink: Sink::Hw(Box::new(hw)), frames: 0, audio, audio_done: 0, fps });
                        }
                        Err(e) if encoder == Encoder::Hardware => return Err(e),
                        Err(_) => {}
                    }
                }
                #[cfg(not(windows))]
                if encoder == Encoder::Hardware {
                    return Err("no hardware H.264 encoder on this system yet".into());
                }
                let mut cfg = filmcraft_h264enc::EncoderConfig::new(w2 as u32, h2 as u32, num, den);
                cfg.format = filmcraft_h264enc::PacketFormat::LengthPrefixed;
                cfg.profile = filmcraft_h264enc::Profile::High;
                cfg.preset = match effort {
                    Effort::Fast => filmcraft_h264enc::Preset::Speed,
                    Effort::Balanced => filmcraft_h264enc::Preset::Balanced,
                    Effort::Best => filmcraft_h264enc::Preset::Quality,
                };
                cfg.keyint = keyint;
                // Slices fixed by the height, so the file doesn't depend on the machine's core count.
                cfg.slices = (h2.div_ceil(16)).div_ceil(4).max(1);
                cfg.rate = filmcraft_h264enc::RateControl::Vbr { target_kbps: mbps * 1000, max_kbps: mbps * 1500 };
                cfg.color = filmcraft_h264enc::ColorConfig { primaries: 1, transfer: 1, matrix: 1, full_range: false };
                let enc = filmcraft_h264enc::Encoder::new(cfg).map_err(io)?;
                let mut mux = Mp4Writer::new(BufWriter::new(File::create(out).map_err(io)?), WriterOptions::new(Brand::Mp4)).map_err(io)?;
                let avc = AvcConfig::parse(&enc.avcc()).or_else(|_| {
                    let (sps, pps) = enc.sps_pps();
                    Ok::<_, String>(AvcConfig::new(vec![sps], vec![pps], 4))
                })?;
                let mut entry = SampleEntry::avc(avc, w2 as u16, h2 as u16);
                if let Some(v) = entry.video.as_mut() {
                    v.color = Some(ColorInfo::Nclx { primaries: 1, transfer: 1, matrix: 1, full_range: false });
                }
                let mut vcfg = TrackConfig::new(entry, num);
                vcfg.media_start = (enc.delay() > 0).then_some(den as i64);
                let vt = mux.add_track(vcfg).map_err(io)?;
                let (at, aac) = match &audio {
                    Some(_) => {
                        let aac = filmcraft_aac::Encoder::new(filmcraft_aac::EncoderConfig::cbr(RATE, 2, 256_000)).map_err(io)?;
                        let mut c = TrackConfig::new(SampleEntry::aac(aac.audio_specific_config(), 2, RATE), RATE);
                        c.media_start = Some(aac.priming_samples() as i64);
                        (Some(mux.add_track(c).map_err(io)?), Some(aac))
                    }
                    None => (None, None),
                };
                (w2, h2, Sink::H264 { enc: Box::new(enc), mux, vt, at, aac, den })
            }
            Format::ProRes4444 => {
                let profile = filmcraft_prores::Profile::P4444;
                let mut cfg = filmcraft_prores::EncoderConfig::new(profile, w as u32, h as u32);
                cfg.encode_alpha = true;
                cfg.color = filmcraft_prores::ColorInfo { primaries: 1, transfer: 1, matrix: 1 };
                let enc = filmcraft_prores::Encoder::with_config(cfg);
                let mut mux = Mp4Writer::new(BufWriter::new(File::create(out).map_err(io)?), WriterOptions::new(Brand::Mov)).map_err(io)?;
                let mut entry = SampleEntry::prores(FourCc(profile.fourcc()), w as u16, h as u16);
                if let Some(v) = entry.video.as_mut() {
                    v.color = Some(ColorInfo::Nclc { primaries: 1, transfer: 1, matrix: 1 });
                    v.depth = 32;
                }
                let vt = mux.add_track(TrackConfig::new(entry, num)).map_err(io)?;
                let at = match &audio {
                    Some(_) => {
                        let pcm = PcmConfig { bits: 16, float: false, big_endian: false, signed: true, channels: 2, sample_rate: RATE as f64 };
                        Some(mux.add_track(TrackConfig::new(SampleEntry::pcm(pcm), RATE)).map_err(io)?)
                    }
                    None => None,
                };
                (w, h, Sink::ProRes { enc, mux, vt, at, den })
            }
            Format::Vp9 => (w, h, Sink::Webm(Box::new(crate::webm::Webm::create(out, w, h, fps, audio.is_some())?))),
            Format::Gif => {
                if w > u16::MAX as usize || h > u16::MAX as usize {
                    return Err("GIF frames are limited to 65535 px".into());
                }
                let mut enc = gif::Encoder::new(BufWriter::new(File::create(out).map_err(io)?), w as u16, h as u16, &[]).map_err(io)?;
                enc.set_repeat(gif::Repeat::Infinite).map_err(io)?;
                // GIF delays are in 1/100 s: the rounding error carries, so long animations keep their timing.
                (w, h, Sink::Gif { enc: Box::new(enc), cs_per_frame: 100.0 * den as f64 / num as f64, clock: 0.0, emitted: 0 })
            }
        };
        Ok(Exporter { format, width, height, sink, frames: 0, audio, audio_done: 0, fps })
    }

    /// Add the next frame (any size of w×h; H.264 pads it to even with transparent black).
    pub fn write(&mut self, f: &Frame) -> Result<(), String> {
        let i = self.frames;
        match &mut self.sink {
            Sink::Png { pattern } => engine::io::save_png(png_path(pattern, i), f)?,
            #[cfg(windows)]
            Sink::Hw(hw) => {
                let nv12 = if f.width == self.width && f.height == self.height {
                    crate::yuv::rgba_to_nv12(&f.data, self.width, self.height)
                } else {
                    crate::yuv::rgba_to_nv12(&pad(f, self.width, self.height).data, self.width, self.height)
                };
                let packets = hw.enc.encode(&nv12, i as i64)?;
                hw.put(packets)?;
            }
            Sink::H264 { enc, mux, vt, den, .. } => {
                let padded = pad(f, self.width, self.height);
                let (y, u, v) = rgba_to_420_8(&padded.data, self.width, self.height);
                let frame = filmcraft_h264enc::YuvFrame { y: &y, u: &u, v: &v, y_stride: self.width, uv_stride: self.width.div_ceil(2) };
                let packets = enc.encode(&frame, i as i64 * *den as i64).map_err(io)?;
                for p in packets {
                    let s = WriteSample { data: &p.data, duration: *den, composition_offset: (p.pts - p.dts) as i32, is_sync: p.keyframe };
                    mux.write_sample(*vt, s).map_err(io)?;
                }
            }
            Sink::ProRes { enc, mux, vt, den, .. } => {
                let mut fr = filmcraft_prores::Frame::new(f.width as u32, f.height as u32, filmcraft_prores::ChromaFormat::Yuv444, 10, true);
                let (y, u, v, a) = rgba_to_444_10(&f.data, f.width, f.height);
                (fr.y, fr.cb, fr.cr, fr.alpha) = (y, u, v, Some(a));
                fr.color = filmcraft_prores::ColorInfo { primaries: 1, transfer: 1, matrix: 1 };
                let data = enc.encode(&fr).map_err(io)?;
                mux.write_sample(*vt, WriteSample { data: &data, duration: *den, composition_offset: 0, is_sync: true }).map_err(io)?;
            }
            Sink::Webm(webm) => webm.write(&pad(f, self.width, self.height).data)?,
            Sink::Gif { enc, cs_per_frame, clock, emitted } => {
                // 1-bit alpha at half, as the Electron export's paletteuse alpha_threshold=128.
                let mut px = pad(f, self.width, self.height).data;
                let mut clear = false;
                for p in px.chunks_exact_mut(4) {
                    if p[3] < 128 {
                        p.copy_from_slice(&[0, 0, 0, 0]);
                        clear = true;
                    } else {
                        p[3] = 255;
                    }
                }
                let mut frame = gif::Frame::from_rgba_speed(self.width as u16, self.height as u16, &mut px, 10);
                *clock += *cs_per_frame;
                let d = (clock.round() as u64).saturating_sub(*emitted).max(1);
                *emitted += d;
                frame.delay = d.min(u16::MAX as u64) as u16;
                if clear {
                    frame.dispose = gif::DisposalMethod::Background;
                }
                enc.write_frame(&frame).map_err(io)?;
            }
        }
        self.frames += 1;
        // Interleave: the sound up to the end of this frame.
        let upto = ((self.frames as f64 / self.fps) * RATE as f64).round() as usize;
        self.write_audio(upto)
    }

    fn write_audio(&mut self, upto: usize) -> Result<(), String> {
        let Some(audio) = &self.audio else { return Ok(()) };
        let upto = upto.min(audio[0].len());
        if upto <= self.audio_done {
            return Ok(());
        }
        let (from, n) = (self.audio_done, upto - self.audio_done);
        let planar = [&audio[0][from..upto], &audio[1][from..upto]];
        match &mut self.sink {
            #[cfg(windows)]
            Sink::Hw(hw) => {
                let aus: Vec<Vec<u8>> = match &mut hw.aac {
                    Some(aac) => aac.encode(&planar),
                    None => vec![],
                };
                for au in aus {
                    hw.audio(au)?;
                }
            }
            Sink::H264 { mux, at: Some(at), aac: Some(aac), .. } => {
                for au in aac.encode(&planar) {
                    mux.write_sample(*at, WriteSample { data: &au, duration: 1024, composition_offset: 0, is_sync: true }).map_err(io)?;
                }
            }
            Sink::ProRes { mux, at: Some(at), .. } => {
                let mut pcm = Vec::with_capacity(n * 4);
                for i in 0..n {
                    for ch in planar {
                        let s = (ch[i].clamp(-1.0, 1.0) * 32767.0).round() as i16;
                        pcm.extend_from_slice(&s.to_le_bytes());
                    }
                }
                mux.write_sample(*at, WriteSample { data: &pcm, duration: n as u32, composition_offset: 0, is_sync: true }).map_err(io)?;
            }
            Sink::Webm(webm) => webm.audio(planar),
            _ => {}
        }
        self.audio_done = upto;
        Ok(())
    }

    pub fn frames(&self) -> usize {
        self.frames
    }

    /// The video encoder in use (the hardware encoder's name, or the software one's).
    pub fn encoder(&self) -> String {
        match &self.sink {
            #[cfg(windows)]
            Sink::Hw(hw) => format!("hardware: {}", hw.enc.name),
            Sink::H264 { .. } => "software H.264 (FilmCraft)".into(),
            Sink::ProRes { .. } => "ProRes 4444 (FilmCraft)".into(),
            Sink::Png { .. } => "PNG".into(),
            Sink::Webm(_) => "VP9 + Opus (EffectCraft)".into(),
            Sink::Gif { .. } => "GIF".into(),
        }
    }

    /// Flush the encoders and close the file.
    pub fn finish(mut self) -> Result<(), String> {
        let total = self.audio.as_ref().map_or(0, |a| a[0].len());
        self.write_audio(total)?;
        match self.sink {
            Sink::Png { .. } => Ok(()),
            #[cfg(windows)]
            Sink::Hw(mut hw) => {
                let packets = hw.enc.flush()?;
                hw.put(packets)?;
                let rest: Vec<Vec<u8>> = hw.aac.as_mut().map(|a| a.flush()).unwrap_or_default();
                for au in rest {
                    hw.audio(au)?;
                }
                hw.mux.take().ok_or("the hardware encoder gave no frames")?.finish().map_err(io)?;
                Ok(())
            }
            Sink::H264 { mut enc, mut mux, vt, at, aac, den } => {
                for p in enc.flush() {
                    let s = WriteSample { data: &p.data, duration: den, composition_offset: (p.pts - p.dts) as i32, is_sync: p.keyframe };
                    mux.write_sample(vt, s).map_err(io)?;
                }
                if let (Some(at), Some(mut aac)) = (at, aac) {
                    for au in aac.flush() {
                        mux.write_sample(at, WriteSample { data: &au, duration: 1024, composition_offset: 0, is_sync: true }).map_err(io)?;
                    }
                }
                mux.finish().map_err(io)?;
                Ok(())
            }
            Sink::ProRes { mux, .. } => {
                mux.finish().map_err(io)?;
                Ok(())
            }
            Sink::Webm(webm) => webm.finish(),
            Sink::Gif { enc, .. } => enc.into_inner().map_err(io)?.flush().map_err(io),
        }
    }
}

/// A frame padded to w×h with transparent black (right and bottom).
fn pad(f: &Frame, w: usize, h: usize) -> Frame {
    if f.width == w && f.height == h {
        return f.clone();
    }
    let mut o = Frame::new(w, h);
    for y in 0..f.height.min(h) {
        let n = f.width.min(w) * 4;
        o.data[y * w * 4..y * w * 4 + n].copy_from_slice(&f.data[y * f.width * 4..y * f.width * 4 + n]);
    }
    o
}

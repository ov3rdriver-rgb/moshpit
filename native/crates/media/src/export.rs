//! Export: frames in, a file out. H.264 (High, 4:2:0, BT.709) with AAC-LC 256 kbps in MP4; ProRes 4444 with
//! alpha (10-bit, BT.709) with 16-bit PCM in MOV; PNG sequences (name_00001.png…, numbered from 1 as ffmpeg's
//! image2 writer numbers them). The formats and audio choices follow the Electron app's export.

use crate::RATE;
use crate::yuv::{rgba_to_420_8, rgba_to_444_10};
use engine::Frame;
use filmcraft_isobmff::{AvcConfig, Brand, ColorInfo, FourCc, Mp4Writer, PcmConfig, SampleEntry, TrackConfig, WriteSample, WriterOptions};
use std::fs::File;
use std::io::BufWriter;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    H264,
    ProRes4444,
    PngSeq,
}

impl Format {
    pub fn parse(s: &str) -> Option<Format> {
        match s {
            "h264" | "mp4" => Some(Format::H264),
            "prores4444" | "prores" | "mov" => Some(Format::ProRes4444),
            "png-seq" | "png" => Some(Format::PngSeq),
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
        } else {
            None
        }
    }
    pub fn has_audio(self) -> bool {
        self != Format::PngSeq
    }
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

enum Sink {
    Png { pattern: String },
    H264 { enc: Box<filmcraft_h264enc::Encoder>, mux: Mp4Writer<BufWriter<File>>, vt: usize, at: Option<usize>, aac: Option<filmcraft_aac::Encoder>, den: u32 },
    ProRes { enc: filmcraft_prores::Encoder, mux: Mp4Writer<BufWriter<File>>, vt: usize, at: Option<usize>, den: u32 },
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
        let (num, den) = rational(fps);
        let audio = audio.filter(|_| format.has_audio()).filter(|a| !a[0].is_empty());
        let (width, height, sink) = match format {
            Format::PngSeq => {
                if let Some(dir) = png_path(out, 0).parent().filter(|d| !d.as_os_str().is_empty()) {
                    std::fs::create_dir_all(dir).map_err(io)?;
                }
                (w, h, Sink::Png { pattern: out.to_string() })
            }
            Format::H264 => {
                let (w2, h2) = (w + w % 2, h + h % 2);
                let mut cfg = filmcraft_h264enc::EncoderConfig::new(w2 as u32, h2 as u32, num, den);
                cfg.format = filmcraft_h264enc::PacketFormat::LengthPrefixed;
                cfg.profile = filmcraft_h264enc::Profile::High;
                cfg.preset = match effort {
                    Effort::Fast => filmcraft_h264enc::Preset::Speed,
                    Effort::Balanced => filmcraft_h264enc::Preset::Balanced,
                    Effort::Best => filmcraft_h264enc::Preset::Quality,
                };
                cfg.keyint = (fps * 2.0).round().max(1.0) as u32;
                // Slices fixed by the height, so the file doesn't depend on the machine's core count.
                cfg.slices = (h2.div_ceil(16)).div_ceil(4).max(1);
                // The Electron app's bitrate: a quarter bit per pixel per frame, at least 4 Mbps.
                let mbps = ((w2 * h2) as f64 * fps / 1e6 * 0.25).round().max(4.0) as u32;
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
        };
        Ok(Exporter { format, width, height, sink, frames: 0, audio, audio_done: 0, fps })
    }

    /// Add the next frame (any size of w×h; H.264 pads it to even with transparent black).
    pub fn write(&mut self, f: &Frame) -> Result<(), String> {
        let i = self.frames;
        match &mut self.sink {
            Sink::Png { pattern } => engine::io::save_png(png_path(pattern, i), f)?,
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
            _ => {}
        }
        self.audio_done = upto;
        Ok(())
    }

    pub fn frames(&self) -> usize {
        self.frames
    }

    /// Flush the encoders and close the file.
    pub fn finish(mut self) -> Result<(), String> {
        let total = self.audio.as_ref().map_or(0, |a| a[0].len());
        self.write_audio(total)?;
        match self.sink {
            Sink::Png { .. } => Ok(()),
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

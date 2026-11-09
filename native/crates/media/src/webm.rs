//! WebM output: VP9 with alpha and Opus sound, as the Electron app exports .webm (libvpx-vp9 `yuva420p`,
//! libopus 192 kbps). The container follows the Matroska / WebM specifications (RFC 8794 EBML, the WebM
//! guidelines) as EffectCraft's exporter writes it: an EBML header, a Segment whose size and Duration are patched
//! at the end, Info, Tracks, then a Cluster every two seconds. Every frame is a BlockGroup whose BlockAdditional
//! (BlockAddID 1) carries a second VP9 frame coding the alpha channel as luma (`AlphaMode` 1 on the track);
//! inter frames name the previous frame in a ReferenceBlock. VP9 comes from `effectcraft-vp9enc`, Opus from
//! `effectcraft-opusenc` (48 kHz stereo, 20 ms packets, `CodecDelay` = pre-skip).

use effectcraft_opusenc::OpusEncoder;
use effectcraft_vp9enc::{EncoderConfig, Vp9Encoder};
use std::fs::File;
use std::io::{BufWriter, Seek, SeekFrom, Write};

const RATE: u32 = 48_000;
/// Quality 60 of 100 (q index 120 of 255): libvpx's CRF 30 (cq level 30 of 63), which the Electron export uses.
pub const QUALITY: u8 = 60;
const OPUS_BPS: u32 = 192_000;

fn id_bytes(id: u32) -> Vec<u8> {
    let b = id.to_be_bytes();
    let skip = b.iter().position(|x| *x != 0).unwrap_or(3);
    b[skip..].to_vec()
}

/// An EBML variable-size integer (the shortest form).
fn vint(n: u64) -> Vec<u8> {
    for len in 1..=8u32 {
        let max = (1u64 << (7 * len)) - 2;
        if n <= max {
            let marked = n | (1u64 << (7 * len));
            return marked.to_be_bytes()[8 - len as usize..].to_vec();
        }
    }
    let mut v = vec![0x01];
    v.extend_from_slice(&n.to_be_bytes()[1..]);
    v
}

fn el(out: &mut Vec<u8>, id: u32, data: &[u8]) {
    out.extend(id_bytes(id));
    out.extend(vint(data.len() as u64));
    out.extend_from_slice(data);
}

fn el_uint(out: &mut Vec<u8>, id: u32, v: u64) {
    let b = v.to_be_bytes();
    let skip = b.iter().position(|x| *x != 0).unwrap_or(7);
    el(out, id, &b[skip..]);
}

fn el_str(out: &mut Vec<u8>, id: u32, s: &str) {
    el(out, id, s.as_bytes());
}

/// A block: track number, timestamp relative to the cluster, flags, frame.
fn block(track: u64, rel: i16, flags: u8, data: &[u8]) -> Vec<u8> {
    let mut b = vint(track);
    b.extend_from_slice(&rel.to_be_bytes());
    b.push(flags);
    b.extend_from_slice(data);
    b
}

struct Pending {
    ms: i64,
    track: u64,
    key: bool,
    prev_ms: Option<i64>,
    data: Vec<u8>,
    alpha: Option<Vec<u8>>,
}

fn cluster(frames: &mut [Pending]) -> Vec<u8> {
    frames.sort_by_key(|f| (f.ms, f.track));
    let base = frames.first().map_or(0, |f| f.ms);
    let mut body = vec![];
    el_uint(&mut body, 0xE7, base.max(0) as u64);
    for f in frames.iter() {
        let rel = (f.ms - base).clamp(i16::MIN as i64, i16::MAX as i64) as i16;
        match &f.alpha {
            None => el(&mut body, 0xA3, &block(f.track, rel, if f.key { 0x80 } else { 0x00 }, &f.data)),
            Some(a) => {
                let mut g = vec![];
                el(&mut g, 0xA1, &block(f.track, rel, 0x00, &f.data));
                if let (false, Some(p)) = (f.key, f.prev_ms) {
                    let d = (p - f.ms).clamp(i16::MIN as i64, -1) as i16;
                    el(&mut g, 0xFB, &d.to_be_bytes());
                }
                let mut more = vec![];
                el_uint(&mut more, 0xEE, 1);
                el(&mut more, 0xA5, a);
                let mut adds = vec![];
                el(&mut adds, 0xA6, &more);
                el(&mut g, 0x75A1, &adds);
                el(&mut body, 0xA0, &g);
            }
        }
    }
    let mut out = vec![];
    el(&mut out, 0x1F43_B675, &body);
    out
}

/// A WebM file being written.
pub struct Webm {
    file: BufWriter<File>,
    size_pos: u64,
    duration_pos: u64,
    seg_len: u64,
    color: Vp9Encoder,
    alpha: Vp9Encoder,
    w: u32,
    h: u32,
    fps: f64,
    keyint: usize,
    frames: usize,
    opus: Option<OpusEncoder>,
    /// Interleaved stereo waiting for a whole 20 ms packet.
    pcm: Vec<f32>,
    packets: u64,
    pending: Vec<Pending>,
}

fn io<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

impl Webm {
    pub fn create(out: &str, w: usize, h: usize, fps: f64, audio: bool) -> Result<Webm, String> {
        let (w, h) = (w as u32, h as u32);
        if w > 65_536 || h > 65_536 {
            return Err("VP9 frames are limited to 65536 px".into());
        }
        let keyint = (fps * 2.0).round().max(1.0) as u32;
        let cfg = EncoderConfig { width: w, height: h, quality: QUALITY, full_range: false, keyframe_interval: keyint, target_kbps: None, frame_rate: fps.max(1.0), loop_filter: true };
        let opus = audio.then(|| OpusEncoder::new(2, OPUS_BPS));
        let mut head = vec![];
        let mut eb = vec![];
        el_uint(&mut eb, 0x4286, 1);
        el_uint(&mut eb, 0x42F7, 1);
        el_uint(&mut eb, 0x42F2, 4);
        el_uint(&mut eb, 0x42F3, 8);
        el_str(&mut eb, 0x4282, "webm");
        el_uint(&mut eb, 0x4287, 4);
        el_uint(&mut eb, 0x4285, 2);
        el(&mut head, 0x1A45_DFA3, &eb);
        // The Segment, its 8-byte size patched at the end.
        head.extend(id_bytes(0x1853_8067));
        let size_pos = head.len() as u64;
        head.extend_from_slice(&[0x01, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF]);
        let seg_start = head.len() as u64;
        let mut info = vec![];
        el_uint(&mut info, 0x2AD7B1, 1_000_000);
        // Duration (ms, a float patched at the end): its 8 bytes are the last of the element.
        el(&mut info, 0x4489, &0f64.to_be_bytes());
        let duration_in_info = info.len() - 8;
        el_str(&mut info, 0x4D80, "moshpit-native");
        el_str(&mut info, 0x5741, "moshpit-native");
        head.extend(id_bytes(0x1549_A966));
        head.extend(vint(info.len() as u64));
        let duration_pos = (head.len() + duration_in_info) as u64;
        head.extend_from_slice(&info);
        let mut tracks = vec![];
        let mut v = vec![];
        el_uint(&mut v, 0xD7, 1);
        el_uint(&mut v, 0x73C5, 1);
        el_uint(&mut v, 0x83, 1);
        el_uint(&mut v, 0x9C, 0);
        el_str(&mut v, 0x86, "V_VP9");
        el_uint(&mut v, 0x23E383, (1e9 / fps.max(1.0)).round() as u64);
        el_uint(&mut v, 0x55EE, 1);
        let mut video = vec![];
        el_uint(&mut video, 0xB0, w as u64);
        el_uint(&mut video, 0xBA, h as u64);
        el_uint(&mut video, 0x53C0, 1);
        // Colour: BT.709 matrix, limited range, BT.709 transfer and primaries.
        let mut colour = vec![];
        el_uint(&mut colour, 0x55B1, 1);
        el_uint(&mut colour, 0x55B9, 1);
        el_uint(&mut colour, 0x55BA, 1);
        el_uint(&mut colour, 0x55BB, 1);
        el(&mut video, 0x55B0, &colour);
        el(&mut v, 0xE0, &video);
        el(&mut tracks, 0xAE, &v);
        if let Some(o) = &opus {
            let mut a = vec![];
            el_uint(&mut a, 0xD7, 2);
            el_uint(&mut a, 0x73C5, 2);
            el_uint(&mut a, 0x83, 2);
            el_uint(&mut a, 0x9C, 0);
            el_str(&mut a, 0x86, "A_OPUS");
            el(&mut a, 0x63A2, &o.opus_head());
            el_uint(&mut a, 0x56AA, o.pre_skip() as u64 * 1_000_000_000 / RATE as u64);
            el_uint(&mut a, 0x56BB, 80_000_000);
            let mut au = vec![];
            el(&mut au, 0xB5, &(RATE as f64).to_be_bytes());
            el_uint(&mut au, 0x9F, 2);
            el(&mut a, 0xE1, &au);
            el(&mut tracks, 0xAE, &a);
        }
        el(&mut head, 0x1654_AE6B, &tracks);
        let mut file = BufWriter::new(File::create(out).map_err(io)?);
        file.write_all(&head).map_err(io)?;
        let seg_len = head.len() as u64 - seg_start;
        Ok(Webm {
            file,
            size_pos,
            duration_pos,
            seg_len,
            color: Vp9Encoder::new(cfg.clone()),
            alpha: Vp9Encoder::new(cfg),
            w,
            h,
            fps: fps.max(1.0),
            keyint: keyint as usize,
            frames: 0,
            opus,
            pcm: vec![],
            packets: 0,
            pending: vec![],
        })
    }

    fn ms(&self, k: usize) -> i64 {
        (k as f64 * 1000.0 / self.fps).round() as i64
    }

    /// The next frame (w×h RGBA): colour and alpha encode side by side.
    pub fn write(&mut self, rgba: &[u8]) -> Result<(), String> {
        // A cluster every two seconds, each starting on a key frame.
        if self.frames > 0 && self.frames.is_multiple_of(self.keyint) {
            self.flush_cluster()?;
        }
        let (w, h) = (self.w, self.h);
        let (color, alpha) = (&mut self.color, &mut self.alpha);
        let (c, a) = rayon::join(
            || {
                let (y, u, v) = effectcraft_vp9enc::rgba_to_yuv420(rgba, w, h, false);
                color.encode_frame(&y, &u, &v, false)
            },
            || {
                let (y, u, v) = effectcraft_vp9enc::alpha_to_yuv420(rgba, w, h);
                alpha.encode_frame(&y, &u, &v, false).data
            },
        );
        let k = self.frames;
        let (ms, prev_ms) = (self.ms(k), (k > 0).then(|| self.ms(k - 1)));
        self.pending.push(Pending { ms, track: 1, key: c.key, prev_ms, data: c.data, alpha: Some(a) });
        self.frames += 1;
        Ok(())
    }

    /// Sound (48 kHz stereo, planar) following what came before; whole 20 ms packets are encoded.
    pub fn audio(&mut self, planar: [&[f32]; 2]) {
        if self.opus.is_some() {
            for i in 0..planar[0].len() {
                self.pcm.push(planar[0][i]);
                self.pcm.push(planar[1][i]);
            }
            self.encode_audio(false);
        }
    }

    fn encode_audio(&mut self, finish: bool) {
        let Some(enc) = self.opus.as_mut() else { return };
        let fs = OpusEncoder::FRAME_SIZE * 2;
        if finish && !self.pcm.is_empty() {
            // Pad the last packet (pre-skip and padding cover the encoder's delay).
            let pad = (fs - self.pcm.len() % fs) % fs + fs;
            self.pcm.extend(std::iter::repeat_n(0.0, pad));
        }
        while self.pcm.len() >= fs {
            let pkt = enc.encode_float(&self.pcm[..fs]);
            self.pcm.drain(..fs);
            self.pending.push(Pending { ms: self.packets as i64 * 20, track: 2, key: true, prev_ms: None, data: pkt, alpha: None });
            self.packets += 1;
        }
    }

    fn flush_cluster(&mut self) -> Result<(), String> {
        if self.pending.is_empty() {
            return Ok(());
        }
        let c = cluster(&mut self.pending);
        self.pending.clear();
        self.file.write_all(&c).map_err(io)?;
        self.seg_len += c.len() as u64;
        Ok(())
    }

    pub fn finish(mut self) -> Result<(), String> {
        self.encode_audio(true);
        self.flush_cluster()?;
        let duration = (self.frames as f64 * 1000.0 / self.fps).max(self.packets as f64 * 20.0);
        let mut size = [0u8; 8];
        size[0] = 0x01;
        size[1..].copy_from_slice(&self.seg_len.to_be_bytes()[1..]);
        self.file.seek(SeekFrom::Start(self.size_pos)).map_err(io)?;
        self.file.write_all(&size).map_err(io)?;
        self.file.seek(SeekFrom::Start(self.duration_pos)).map_err(io)?;
        self.file.write_all(&duration.to_be_bytes()).map_err(io)?;
        self.file.flush().map_err(io)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vints_and_ids() {
        assert_eq!(vint(0), vec![0x80]);
        assert_eq!(vint(126), vec![0xFE]);
        assert_eq!(vint(127), vec![0x40, 0x7F]);
        assert_eq!(id_bytes(0xA3), vec![0xA3]);
        assert_eq!(id_bytes(0x1A45_DFA3), vec![0x1A, 0x45, 0xDF, 0xA3]);
    }
}

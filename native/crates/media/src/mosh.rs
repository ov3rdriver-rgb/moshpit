//! Codec datamosh, in process (NATIVE-PLAN §5.3; the N0 spike's feed, made a clip operation): H.264 access units
//! from one or two clips handed to FilmCraft's decoder with keyframes left out, so later pictures predict from the
//! wrong ones. Nothing here touches pixels; the result is written as an H.264 MP4 the timeline plays like any video.
//!
//! - Drop keyframes: every keyframe after the first picture is skipped, so each new shot's motion smears the last
//!   shot's pixels (the bloom), right through the clip.
//! - Into the next clip: the second piece's predicted frames follow the first piece's last picture without its
//!   keyframe, so its motion moves the first clip's pixels.

use engine::Frame;
use filmcraft_isobmff::{CodecConfig, TrackKind};

/// One coded picture (length-prefixed NAL units, as the MP4 stores it), whether it's a keyframe, and when it shows.
struct Au {
    data: Vec<u8>,
    key: bool,
    seconds: f64,
}

/// An H.264 track in an MP4/MOV: its decoder configuration and its access units in decode order.
struct Track {
    avcc: Vec<u8>,
    width: u32,
    height: u32,
    aus: Vec<Au>,
}

fn open(path: &str) -> Result<Track, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{path}: {e}"))?;
    let file = filmcraft_isobmff::open(&bytes).map_err(|e| format!("{path}: {e}"))?;
    let (index, track) = file.tracks.iter().enumerate().find(|(_, t)| t.kind == TrackKind::Video && !t.samples.is_empty()).ok_or_else(|| format!("{path}: no video track"))?;
    let Some(CodecConfig::Avc(avc)) = track.entries.first().map(|e| &e.codec) else {
        return Err("Codec mosh needs H.264 video (an MP4 or MOV from a phone or camera; re-export others as H.264 first).".into());
    };
    let scale = track.timescale.max(1) as f64;
    let mut aus = Vec::with_capacity(track.samples.len());
    for (i, s) in track.samples.iter().enumerate() {
        let data = file.read_sample(&bytes, index, i).map_err(|e| format!("{path}: {e}"))?;
        aus.push(Au { data, key: s.is_sync, seconds: s.pts as f64 / scale });
    }
    Ok(Track { avcc: avc.to_bytes(), width: track.width, height: track.height, aus })
}

/// An avcC's SPS and PPS as length-prefixed NAL units, to hand the decoder inline (at a splice).
fn param_sets(avcc: &[u8], nal_len: usize) -> Vec<u8> {
    let mut out = Vec::new();
    if avcc.len() < 7 {
        return out;
    }
    let mut pos = 5;
    let take = |pos: &mut usize, count: usize, out: &mut Vec<u8>| {
        for _ in 0..count {
            if *pos + 2 > avcc.len() {
                return;
            }
            let len = u16::from_be_bytes([avcc[*pos], avcc[*pos + 1]]) as usize;
            *pos += 2;
            if *pos + len > avcc.len() {
                return;
            }
            let n = (len as u32).to_be_bytes();
            out.extend_from_slice(&n[4 - nal_len.clamp(1, 4)..]);
            out.extend_from_slice(&avcc[*pos..*pos + len]);
            *pos += len;
        }
    };
    let nsps = (avcc[pos] & 0x1f) as usize;
    pos += 1;
    take(&mut pos, nsps, &mut out);
    if pos < avcc.len() {
        let npps = avcc[pos] as usize;
        pos += 1;
        take(&mut pos, npps, &mut out);
    }
    out
}

/// A decoded picture as RGBA (BT.709 unless it says BT.601; limited range unless full), at `w`×`h` (the first
/// clip's size: a picture of another size is sampled to fit).
fn to_rgba(pic: &filmcraft_h264::Picture, w: usize, h: usize) -> Frame {
    let (kr, kb) = if matches!(pic.color.matrix, 5 | 6) { (0.299f32, 0.114f32) } else { (0.2126, 0.0722) };
    let kg = 1.0 - kr - kb;
    let (y0, ys, cs) = if pic.color.full_range { (0.0, 1.0, 1.0) } else { (16.0 / 255.0, 255.0 / 219.0, 255.0 / 224.0) };
    let (pw, ph) = (pic.width as usize, pic.height as usize);
    let mut out = Frame::new(w, h);
    for y in 0..h {
        let sy = (y * ph / h.max(1)).min(ph.saturating_sub(1));
        for x in 0..w {
            let sx = (x * pw / w.max(1)).min(pw.saturating_sub(1));
            let yy = (pic.y[sy * pic.y_stride + sx] as f32 / 255.0 - y0) * ys;
            let u = (pic.u[(sy / 2) * pic.uv_stride + sx / 2] as f32 / 255.0 - 0.5) * cs;
            let v = (pic.v[(sy / 2) * pic.uv_stride + sx / 2] as f32 / 255.0 - 0.5) * cs;
            let rgb = [yy + (2.0 - 2.0 * kr) * v, yy - (2.0 - 2.0 * kb) * kb / kg * u - (2.0 - 2.0 * kr) * kr / kg * v, yy + (2.0 - 2.0 * kb) * u];
            let i = (y * w + x) * 4;
            for c in 0..3 {
                out.data[i + c] = (rgb[c].clamp(0.0, 1.0) * 255.0).round() as u8;
            }
            out.data[i + 3] = 255;
        }
    }
    out
}

/// A stretch of a video: from `start` seconds, `seconds` long.
#[derive(Clone, Debug)]
pub struct Piece {
    pub path: String,
    pub start: f64,
    pub seconds: f64,
}

/// Mosh `pieces` (one: drop its keyframes; two: the second into the first) into an H.264 MP4 at `out`, `fps`
/// frames a second, as long as the pieces together; at most `long` pixels on the long side. `progress` hears the
/// share done (0–1). Returns the size written.
pub fn render(pieces: &[Piece], fps: f64, long: usize, out: &str, progress: &dyn Fn(f64)) -> Result<(usize, usize), String> {
    if pieces.is_empty() {
        return Err("Nothing to mosh.".into());
    }
    let tracks = pieces.iter().map(|p| open(&p.path)).collect::<Result<Vec<_>, _>>()?;
    let (sw, sh) = (tracks[0].width as f64, tracks[0].height as f64);
    let scale = (long as f64 / sw.max(sh)).min(1.0);
    let even = |v: f64| ((v * scale / 2.0).round() as usize * 2).max(2);
    let (w, h) = (even(sw), even(sh));
    let total: f64 = pieces.iter().map(|p| p.seconds.max(0.0)).sum();
    let frames = ((total * fps).round() as usize).max(1);
    let mut enc = crate::export::Exporter::create(crate::export::Format::H264, out, w, h, fps, None)?;

    let mut dec = filmcraft_h264::Decoder::new();
    dec.configure_avcc(&tracks[0].avcc).map_err(|e| e.to_string())?;
    let nal_len = dec.nal_length_size().unwrap_or(4);
    // The decoder hands pictures back with the timeline time (microseconds) each was fed with.
    let mut last: Option<Frame> = None;
    let mut written = 0usize;
    let mut emit = |pic: Option<&filmcraft_h264::Picture>, until: f64, enc: &mut crate::export::Exporter, last: &mut Option<Frame>| -> Result<(), String> {
        // Frames whose time has come show the last picture before them; then this picture is the last.
        while written < frames && (written as f64) / fps < until {
            match last.as_ref() {
                Some(f) => enc.write(f)?,
                None => enc.write(&Frame::new(w, h))?,
            }
            written += 1;
            if written % 15 == 0 {
                progress(written as f64 / frames as f64);
            }
        }
        if let Some(p) = pic {
            *last = Some(to_rgba(p, w, h));
        }
        Ok(())
    };
    let mut fed_any = false;
    let mut offset = 0.0;
    for (pi, (piece, track)) in pieces.iter().zip(&tracks).enumerate() {
        // The first piece starts at the keyframe at or before its start (pictures before it only prime the
        // decoder); the next piece starts at its start, without its keyframes, after the first's parameter sets.
        let from = if pi == 0 { track.aus.iter().rposition(|a| a.key && a.seconds <= piece.start + 1e-6).unwrap_or(0) } else { track.aus.iter().position(|a| a.seconds >= piece.start - 1e-6).unwrap_or(track.aus.len()) };
        let mut inject = (pi > 0).then(|| param_sets(&track.avcc, nal_len));
        for au in &track.aus[from..] {
            let t = au.seconds - piece.start;
            if t >= piece.seconds {
                // Decode order runs a little ahead of display: stop once well past the end.
                if t > piece.seconds + 1.0 {
                    break;
                }
                continue;
            }
            // Keyframes after the first picture fed are left out: that is the mosh.
            if au.key && fed_any {
                continue;
            }
            let mut data = inject.take().unwrap_or_default();
            data.extend_from_slice(&au.data);
            let at = offset + t;
            match dec.decode(&data, (at * 1e6).round() as i64) {
                Ok(pics) => {
                    for p in &pics {
                        let pt = p.pts as f64 / 1e6;
                        emit(Some(p), pt, &mut enc, &mut last)?;
                    }
                }
                // A broken picture is part of the look: the decoder keeps going from what it has.
                Err(_) => {}
            }
            fed_any = true;
        }
        offset += piece.seconds.max(0.0);
    }
    for p in dec.flush() {
        let pt = p.pts as f64 / 1e6;
        emit(Some(&p), pt, &mut enc, &mut last)?;
    }
    emit(None, f64::INFINITY, &mut enc, &mut last)?;
    enc.finish()?;
    progress(1.0);
    Ok((w, h))
}

/// Every picture of an H.264 MP4, decoded plainly in display order (for tests and checks).
pub fn decode_all(path: &str) -> Result<Vec<Frame>, String> {
    let track = open(path)?;
    let (w, h) = (track.width as usize, track.height as usize);
    let mut dec = filmcraft_h264::Decoder::new();
    dec.configure_avcc(&track.avcc).map_err(|e| e.to_string())?;
    let mut out = vec![];
    for au in &track.aus {
        out.extend(dec.decode(&au.data, (au.seconds * 1e6) as i64).map_err(|e| e.to_string())?.iter().map(|p| to_rgba(p, w, h)));
    }
    out.extend(dec.flush().iter().map(|p| to_rgba(p, w, h)));
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn param_sets_come_out_length_prefixed() {
        // avcC: version, profile, compat, level, 0xff (4-byte lengths), 1 SPS of 3 bytes, 1 PPS of 2 bytes.
        let avcc = [1, 66, 0, 30, 0xff, 0xe1, 0, 3, 0x67, 1, 2, 1, 0, 2, 0x68, 9];
        assert_eq!(param_sets(&avcc, 4), vec![0, 0, 0, 3, 0x67, 1, 2, 0, 0, 0, 2, 0x68, 9]);
    }
}

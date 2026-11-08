//! The OS's hardware H.264 encoder (Windows: a Media Foundation hardware encoder transform, the one ffmpeg's
//! `h264_mf` uses and the Electron app exported with). NV12 frames in, Annex-B access units out; the exporter
//! turns those into MP4 samples. Hardware transforms are asynchronous: they ask for input and announce output
//! through events.

#![cfg(windows)]

use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
use windows::core::Interface;

/// One encoded access unit (Annex-B, start codes), its presentation time in 100 ns units, and whether it's a keyframe.
pub struct Packet {
    pub data: Vec<u8>,
    pub time: i64,
    pub key: bool,
}

pub struct HwEncoder {
    mft: IMFTransform,
    events: IMFMediaEventGenerator,
    width: usize,
    height: usize,
    /// 100 ns per frame.
    frame_100ns: i64,
    provides_samples: bool,
    out_size: u32,
    /// Input requests not yet answered.
    need_input: u32,
    /// The encoder's name (for messages).
    pub name: String,
}

fn e<T>(r: windows::core::Result<T>, what: &str) -> Result<T, String> {
    r.map_err(|err| format!("hardware encoder: {what}: {err}"))
}

fn pack(hi: u32, lo: u32) -> u64 {
    ((hi as u64) << 32) | lo as u64
}

impl HwEncoder {
    /// The first hardware H.264 encoder that takes these settings, or None (no hardware encoder, or it refused).
    pub fn new(width: usize, height: usize, fps_num: u32, fps_den: u32, bitrate: u32, keyint: u32) -> Result<HwEncoder, String> {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            e(MFStartup(MF_VERSION, MFSTARTUP_FULL), "MFStartup")?;
            let input = MFT_REGISTER_TYPE_INFO { guidMajorType: MFMediaType_Video, guidSubtype: MFVideoFormat_NV12 };
            let output = MFT_REGISTER_TYPE_INFO { guidMajorType: MFMediaType_Video, guidSubtype: MFVideoFormat_H264 };
            let mut list: *mut Option<IMFActivate> = std::ptr::null_mut();
            let mut count = 0u32;
            e(MFTEnumEx(MFT_CATEGORY_VIDEO_ENCODER, MFT_ENUM_FLAG_HARDWARE | MFT_ENUM_FLAG_SORTANDFILTER, Some(&input), Some(&output), &mut list, &mut count), "MFTEnumEx")?;
            let acts: Vec<IMFActivate> = (0..count as usize).filter_map(|i| (*list.add(i)).take()).collect();
            windows::Win32::System::Com::CoTaskMemFree(Some(list as *const _));
            let mut why = "no hardware H.264 encoder".to_string();
            for act in acts {
                match Self::open(&act, width, height, fps_num, fps_den, bitrate, keyint) {
                    Ok(enc) => return Ok(enc),
                    Err(err) => why = err,
                }
            }
            Err(why)
        }
    }

    unsafe fn open(act: &IMFActivate, width: usize, height: usize, fps_num: u32, fps_den: u32, bitrate: u32, keyint: u32) -> Result<HwEncoder, String> {
        unsafe {
            let name = {
                let mut buf = [0u16; 256];
                let mut len = 0u32;
                if act.GetString(&MFT_FRIENDLY_NAME_Attribute, &mut buf, Some(&mut len)).is_ok() { String::from_utf16_lossy(&buf[..len as usize]) } else { "hardware encoder".into() }
            };
            let mft: IMFTransform = e(act.ActivateObject(), "activate")?;
            let attrs = e(mft.GetAttributes(), "attributes")?;
            e(attrs.SetUINT32(&MF_TRANSFORM_ASYNC_UNLOCK, 1), "unlock")?;
            let _ = attrs.SetUINT32(&MF_LOW_LATENCY, 0);
            let (w, h) = (width as u32, height as u32);
            let colour = |t: &IMFMediaType| -> windows::core::Result<()> {
                t.SetUINT32(&MF_MT_YUV_MATRIX, MFVideoTransferMatrix_BT709.0 as u32)?;
                t.SetUINT32(&MF_MT_VIDEO_PRIMARIES, MFVideoPrimaries_BT709.0 as u32)?;
                t.SetUINT32(&MF_MT_TRANSFER_FUNCTION, MFVideoTransFunc_709.0 as u32)?;
                t.SetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE, MFNominalRange_16_235.0 as u32)
            };
            // The output type goes first: H.264 High, the size, rate and bitrate.
            let out = e(MFCreateMediaType(), "media type")?;
            e(out.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video), "type")?;
            e(out.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264), "type")?;
            e(out.SetUINT32(&MF_MT_AVG_BITRATE, bitrate), "bitrate")?;
            e(out.SetUINT64(&MF_MT_FRAME_SIZE, pack(w, h)), "size")?;
            e(out.SetUINT64(&MF_MT_FRAME_RATE, pack(fps_num, fps_den)), "rate")?;
            e(out.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pack(1, 1)), "aspect")?;
            e(out.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32), "progressive")?;
            e(out.SetUINT32(&MF_MT_MPEG2_PROFILE, eAVEncH264VProfile_High.0 as u32), "profile")?;
            let _ = colour(&out);
            e(mft.SetOutputType(0, &out, 0), "output type")?;
            let inp = e(MFCreateMediaType(), "media type")?;
            e(inp.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video), "type")?;
            e(inp.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12), "type")?;
            e(inp.SetUINT64(&MF_MT_FRAME_SIZE, pack(w, h)), "size")?;
            e(inp.SetUINT64(&MF_MT_FRAME_RATE, pack(fps_num, fps_den)), "rate")?;
            e(inp.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pack(1, 1)), "aspect")?;
            e(inp.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32), "progressive")?;
            let _ = colour(&inp);
            e(mft.SetInputType(0, &inp, 0), "input type")?;
            // A keyframe every `keyint` frames, and no B-frames (samples in order, no composition offsets).
            if let Ok(api) = mft.cast::<ICodecAPI>() {
                let _ = api.SetValue(&CODECAPI_AVEncMPVGOPSize, &ui4(keyint));
                let _ = api.SetValue(&CODECAPI_AVEncMPVDefaultBPictureCount, &ui4(0));
                let _ = api.SetValue(&CODECAPI_AVEncCommonMeanBitRate, &ui4(bitrate));
            }
            let info = e(mft.GetOutputStreamInfo(0), "stream info")?;
            let provides_samples = info.dwFlags & (MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0 as u32 | MFT_OUTPUT_STREAM_CAN_PROVIDE_SAMPLES.0 as u32) != 0;
            let events: IMFMediaEventGenerator = e(mft.cast(), "events")?;
            e(mft.ProcessMessage(MFT_MESSAGE_COMMAND_FLUSH, 0), "flush")?;
            e(mft.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0), "begin")?;
            e(mft.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0), "start")?;
            let frame_100ns = (10_000_000u64 * fps_den as u64 / fps_num.max(1) as u64) as i64;
            Ok(HwEncoder { mft, events, width, height, frame_100ns, provides_samples, out_size: info.cbSize.max((width * height * 3) as u32), need_input: 0, name })
        }
    }

    /// Wait for the next event: whether it asked for input, and any output it announced.
    fn pump(&mut self, out: &mut Vec<Packet>) -> Result<GUIDEvent, String> {
        unsafe {
            let ev = e(self.events.GetEvent(MEDIA_EVENT_GENERATOR_GET_EVENT_FLAGS(0)), "event")?;
            let kind = e(ev.GetType(), "event type")?;
            match kind as i32 {
                x if x == METransformNeedInput.0 => {
                    self.need_input += 1;
                    Ok(GUIDEvent::NeedInput)
                }
                x if x == METransformHaveOutput.0 => {
                    self.output(out)?;
                    Ok(GUIDEvent::Output)
                }
                x if x == METransformDrainComplete.0 => Ok(GUIDEvent::Drained),
                _ => Ok(GUIDEvent::Other),
            }
        }
    }

    fn output(&mut self, out: &mut Vec<Packet>) -> Result<(), String> {
        unsafe {
            let sample = if self.provides_samples {
                None
            } else {
                let s = e(MFCreateSample(), "sample")?;
                let b = e(MFCreateMemoryBuffer(self.out_size), "buffer")?;
                e(s.AddBuffer(&b), "buffer")?;
                Some(s)
            };
            let mut buf = [MFT_OUTPUT_DATA_BUFFER { dwStreamID: 0, pSample: std::mem::ManuallyDrop::new(sample), dwStatus: 0, pEvents: std::mem::ManuallyDrop::new(None) }];
            let mut status = 0u32;
            let r = self.mft.ProcessOutput(0, &mut buf, &mut status);
            let sample = std::mem::ManuallyDrop::take(&mut buf[0].pSample);
            drop(std::mem::ManuallyDrop::take(&mut buf[0].pEvents));
            if let Err(err) = r {
                if err.code() == MF_E_TRANSFORM_STREAM_CHANGE {
                    // The encoder renegotiated its output type: take it as it is and carry on.
                    if let Ok(t) = self.mft.GetOutputAvailableType(0, 0) {
                        let _ = self.mft.SetOutputType(0, &t, 0);
                    }
                    return Ok(());
                }
                return e(Err(err), "output");
            }
            let Some(sample) = sample else { return Ok(()) };
            let time = sample.GetSampleTime().unwrap_or(0);
            let key = sample.GetUINT32(&MFSampleExtension_CleanPoint).unwrap_or(0) != 0;
            let b = e(sample.ConvertToContiguousBuffer(), "buffer")?;
            let mut p = std::ptr::null_mut();
            let mut len = 0u32;
            e(b.Lock(&mut p, None, Some(&mut len)), "lock")?;
            let data = std::slice::from_raw_parts(p, len as usize).to_vec();
            let _ = b.Unlock();
            out.push(Packet { data, time, key });
            Ok(())
        }
    }

    /// Encode frame `i` (NV12: the Y plane, then the interleaved CbCr plane), returning what came out meanwhile.
    pub fn encode(&mut self, nv12: &[u8], i: i64) -> Result<Vec<Packet>, String> {
        let mut out = vec![];
        while self.need_input == 0 {
            self.pump(&mut out)?;
        }
        unsafe {
            let len = (self.width * self.height * 3 / 2) as u32;
            let b = e(MFCreateMemoryBuffer(len), "buffer")?;
            let mut p = std::ptr::null_mut();
            e(b.Lock(&mut p, None, None), "lock")?;
            std::ptr::copy_nonoverlapping(nv12.as_ptr(), p, (len as usize).min(nv12.len()));
            let _ = b.Unlock();
            e(b.SetCurrentLength(len), "length")?;
            let s = e(MFCreateSample(), "sample")?;
            e(s.AddBuffer(&b), "buffer")?;
            e(s.SetSampleTime(i * self.frame_100ns), "time")?;
            e(s.SetSampleDuration(self.frame_100ns), "duration")?;
            e(self.mft.ProcessInput(0, &s, 0), "input")?;
        }
        self.need_input -= 1;
        Ok(out)
    }

    /// Finish: everything still inside the encoder.
    pub fn flush(&mut self) -> Result<Vec<Packet>, String> {
        let mut out = vec![];
        unsafe {
            e(self.mft.ProcessMessage(MFT_MESSAGE_NOTIFY_END_OF_STREAM, 0), "end")?;
            e(self.mft.ProcessMessage(MFT_MESSAGE_COMMAND_DRAIN, 0), "drain")?;
        }
        loop {
            if let GUIDEvent::Drained = self.pump(&mut out)? {
                return Ok(out);
            }
        }
    }
}

enum GUIDEvent {
    NeedInput,
    Output,
    Drained,
    Other,
}

/// A VT_UI4 VARIANT (the codec API's numbers).
fn ui4(v: u32) -> windows::Win32::System::Variant::VARIANT {
    let mut x = windows::Win32::System::Variant::VARIANT::default();
    unsafe {
        let inner = &mut *x.Anonymous.Anonymous;
        inner.vt = windows::Win32::System::Variant::VT_UI4;
        inner.Anonymous.ulVal = v;
    }
    x
}

/// Annex-B → NAL units (without start codes).
pub fn nal_units(b: &[u8]) -> Vec<&[u8]> {
    let mut out = vec![];
    let mut i = 0;
    let mut start = None;
    while i + 3 <= b.len() {
        if b[i] == 0 && b[i + 1] == 0 && b[i + 2] == 1 {
            if let Some(s) = start {
                let mut e = i;
                while e > s && b[e - 1] == 0 {
                    e -= 1;
                }
                out.push(&b[s..e]);
            }
            i += 3;
            start = Some(i);
            continue;
        }
        i += 1;
    }
    if let Some(s) = start {
        out.push(&b[s..]);
    }
    out
}

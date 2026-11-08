//! Live cameras and capture cards (perform.ts): each open camera runs a reader thread that keeps its newest frame;
//! a render reads whatever the camera shows now. On Windows through Media Foundation's source reader (video
//! processing on, so any camera format arrives as RGB32); elsewhere not yet.

use engine::Frame;
use engine::canvas::Canvas;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

struct Cam {
    latest: Mutex<Option<Frame>>,
    stop: AtomicBool,
}

fn cams() -> &'static Mutex<HashMap<String, Arc<Cam>>> {
    static C: OnceLock<Mutex<HashMap<String, Arc<Cam>>>> = OnceLock::new();
    C.get_or_init(Default::default)
}

/// The camera's newest frame (None until it has one, or when it isn't open).
pub fn frame(label: &str) -> Option<Frame> {
    let c = cams().lock().unwrap().get(label).cloned()?;
    c.latest.lock().unwrap().clone()
}

/// Whether a camera is open.
pub fn is_open(label: &str) -> bool {
    cams().lock().unwrap().contains_key(label)
}

/// Stop a camera.
pub fn close(label: &str) {
    if let Some(c) = cams().lock().unwrap().remove(label) {
        c.stop.store(true, Ordering::Relaxed);
    }
}

/// Open a camera by name (or reuse it) and wait for its first frame: its size.
pub fn open(label: &str) -> Result<(usize, usize), String> {
    if let Some(f) = frame(label) {
        return Ok((f.width, f.height));
    }
    close(label);
    let cam = Arc::new(Cam { latest: Mutex::new(None), stop: AtomicBool::new(false) });
    let (tx, rx) = std::sync::mpsc::channel();
    let (name, c) = (label.to_string(), cam.clone());
    std::thread::Builder::new().name(format!("camera {label}")).spawn(move || if name == FAKE && fake() { run_fake(&c, tx) } else { imp::run(&name, &c, tx) }).map_err(|e| e.to_string())?;
    let size = rx.recv_timeout(std::time::Duration::from_secs(8)).map_err(|_| format!("{label} didn't send a picture."))??;
    cams().lock().unwrap().insert(label.to_string(), cam);
    Ok(size)
}

/// A frame cover-fitted to w×h (centred, cropped), as the Electron app draws a camera.
pub fn cover(f: &Frame, w: usize, h: usize) -> Frame {
    let src = Canvas::from_frame(f);
    let mut c = Canvas::new(w, h);
    let sc = (w as f64 / f.width as f64).max(h as f64 / f.height as f64);
    let (dw, dh) = (f.width as f64 * sc, f.height as f64 * sc);
    c.ctx().draw_image_sized(&src.pix, (w as f64 - dw) / 2.0, (h as f64 - dh) / 2.0, dw, dh);
    c.to_frame()
}

type Ready = std::sync::mpsc::Sender<Result<(usize, usize), String>>;

#[cfg(not(windows))]
mod imp {
    pub fn list() -> Result<Vec<String>, String> {
        Err("Cameras work on Windows so far.".into())
    }
    pub fn run(_: &str, _: &super::Cam, ready: super::Ready) {
        let _ = ready.send(Err("Cameras work on Windows so far.".into()));
    }
}

/// With MOSHPIT_FAKE_MEDIA set, a fake camera (a moving test pattern) is listed first, for tests.
pub const FAKE: &str = "Fake camera";

fn fake() -> bool {
    std::env::var_os("MOSHPIT_FAKE_MEDIA").is_some()
}

/// The cameras and capture cards connected.
pub fn list() -> Result<Vec<String>, String> {
    let mut out = if fake() { vec![FAKE.to_string()] } else { vec![] };
    match imp::list() {
        Ok(l) => out.extend(l),
        Err(e) if out.is_empty() => return Err(e),
        Err(_) => {}
    }
    Ok(out)
}

/// The fake camera: 640×360 bars that scroll, 30 frames a second.
fn run_fake(cam: &Cam, ready: Ready) {
    let (w, h) = (640usize, 360usize);
    let mut ready = Some(ready);
    let mut n = 0usize;
    while !cam.stop.load(Ordering::Relaxed) {
        let mut data = vec![255u8; w * h * 4];
        for y in 0..h {
            for x in 0..w {
                let i = (y * w + x) * 4;
                let bar = ((x + n * 8) / 80) % 4;
                data[i..i + 3].copy_from_slice(&[[230, 40, 90], [40, 200, 120], [60, 90, 230], [240, 220, 60]][bar]);
            }
        }
        *cam.latest.lock().unwrap() = Some(Frame::from_data(w, h, data));
        if let Some(tx) = ready.take() {
            let _ = tx.send(Ok((w, h)));
        }
        n += 1;
        std::thread::sleep(std::time::Duration::from_millis(33));
    }
}

#[cfg(windows)]
mod imp {
    use super::{Cam, Ready};
    use engine::Frame;
    use std::sync::atomic::Ordering;
    use windows::Win32::Media::MediaFoundation::*;
    use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoTaskMemFree};
    use windows::core::Interface;

    fn e<T>(r: windows::core::Result<T>, what: &str) -> Result<T, String> {
        r.map_err(|err| format!("camera {what}: {err}"))
    }

    unsafe fn devices() -> Result<Vec<(String, IMFActivate)>, String> {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            e(MFStartup(MF_VERSION, MFSTARTUP_FULL), "startup")?;
            let mut attrs = None;
            e(MFCreateAttributes(&mut attrs, 1), "attributes")?;
            let attrs = attrs.ok_or("camera attributes")?;
            e(attrs.SetGUID(&MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE, &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID), "source type")?;
            let mut list: *mut Option<IMFActivate> = std::ptr::null_mut();
            let mut count = 0u32;
            e(MFEnumDeviceSources(&attrs, &mut list, &mut count), "enumerate")?;
            let acts: Vec<IMFActivate> = (0..count as usize).filter_map(|i| (*list.add(i)).take()).collect();
            CoTaskMemFree(Some(list as *const _));
            Ok(acts
                .into_iter()
                .map(|a| {
                    let mut buf = [0u16; 256];
                    let mut len = 0u32;
                    let name = if a.GetString(&MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME, &mut buf, Some(&mut len)).is_ok() { String::from_utf16_lossy(&buf[..len as usize]) } else { "Camera".into() };
                    (name, a)
                })
                .collect())
        }
    }

    pub fn list() -> Result<Vec<String>, String> {
        unsafe { Ok(devices()?.into_iter().map(|(n, _)| n).collect()) }
    }

    fn unpack(v: u64) -> (u32, u32) {
        ((v >> 32) as u32, v as u32)
    }

    unsafe fn reader(label: &str) -> Result<(IMFSourceReader, usize, usize), String> {
        unsafe {
            let act = devices()?.into_iter().find(|(n, _)| n == label).map(|(_, a)| a).ok_or(format!("No camera called {label}."))?;
            let source: IMFMediaSource = e(act.ActivateObject(), "activate")?;
            let mut attrs = None;
            e(MFCreateAttributes(&mut attrs, 1), "attributes")?;
            let attrs = attrs.ok_or("camera attributes")?;
            e(attrs.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1), "video processing")?;
            let r = e(MFCreateSourceReaderFromMediaSource(&source, &attrs), "reader")?;
            let stream = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
            // The largest native format up to 1920 wide (the Electron app asks for 1080p).
            let mut best: Option<(u32, IMFMediaType)> = None;
            let mut i = 0;
            while let Ok(t) = r.GetNativeMediaType(stream, i) {
                i += 1;
                let (w, _) = unpack(t.GetUINT64(&MF_MT_FRAME_SIZE).unwrap_or(0));
                if w <= 1920 && best.as_ref().is_none_or(|(bw, _)| w > *bw) {
                    best = Some((w, t));
                }
            }
            if let Some((_, t)) = &best {
                let _ = r.SetCurrentMediaType(stream, None, t);
            }
            let out = e(MFCreateMediaType(), "type")?;
            e(out.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video), "major")?;
            e(out.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32), "subtype")?;
            e(r.SetCurrentMediaType(stream, None, &out), "RGB output")?;
            let cur = e(r.GetCurrentMediaType(stream), "current type")?;
            let (w, h) = unpack(e(cur.GetUINT64(&MF_MT_FRAME_SIZE), "size")?);
            Ok((r, w as usize, h as usize))
        }
    }

    /// One sample as RGBA (RGB32 is BGRX; Lock2D gives the first row and the pitch, bottom-up or not).
    unsafe fn rgba(sample: &IMFSample, w: usize, h: usize) -> Option<Frame> {
        unsafe {
            let buf = sample.ConvertToContiguousBuffer().ok()?;
            let mut out = vec![0u8; w * h * 4];
            let copy = |p: *const u8, pitch: isize, out: &mut [u8]| {
                for y in 0..h {
                    let row = std::slice::from_raw_parts(p.offset(pitch * y as isize), w * 4);
                    for (d, s) in out[y * w * 4..(y + 1) * w * 4].chunks_exact_mut(4).zip(row.chunks_exact(4)) {
                        d.copy_from_slice(&[s[2], s[1], s[0], 255]);
                    }
                }
            };
            if let Ok(b2) = buf.cast::<IMF2DBuffer>() {
                let (mut p, mut pitch) = (std::ptr::null_mut(), 0i32);
                if b2.Lock2D(&mut p, &mut pitch).is_ok() {
                    copy(p, pitch as isize, &mut out);
                    let _ = b2.Unlock2D();
                    return Some(Frame::from_data(w, h, out));
                }
            }
            let (mut p, mut len) = (std::ptr::null_mut(), 0u32);
            buf.Lock(&mut p, None, Some(&mut len)).ok()?;
            if (len as usize) >= w * h * 4 {
                // A plain buffer holds RGB32 bottom-up.
                copy(p.add((h - 1) * w * 4), -((w * 4) as isize), &mut out);
            }
            let _ = buf.Unlock();
            Some(Frame::from_data(w, h, out))
        }
    }

    pub fn run(label: &str, cam: &Cam, ready: Ready) {
        unsafe {
            let (r, w, h) = match reader(label) {
                Ok(x) => x,
                Err(err) => {
                    let _ = ready.send(Err(err));
                    return;
                }
            };
            let stream = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
            let mut ready = Some(ready);
            let mut fails = 0;
            while !cam.stop.load(Ordering::Relaxed) {
                let (mut flags, mut sample) = (0u32, None);
                if r.ReadSample(stream, 0, None, Some(&mut flags), None, Some(&mut sample)).is_err() || flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                    fails += 1;
                    if fails > 50 {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(20));
                    continue;
                }
                let Some(f) = sample.and_then(|s| rgba(&s, w, h)) else { continue };
                fails = 0;
                *cam.latest.lock().unwrap() = Some(f);
                if let Some(tx) = ready.take() {
                    let _ = tx.send(Ok((w, h)));
                }
            }
            if let Some(tx) = ready.take() {
                let _ = tx.send(Err(format!("{label} stopped sending pictures.")));
            }
        }
    }
}

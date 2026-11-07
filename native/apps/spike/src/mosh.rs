//! The mosh feed: hands a decoder access units from one or more clips, and moshes them by what it leaves
//! out or swaps in. Nothing here touches pixels: the "glitch" is the decoder predicting from pictures the
//! stream never meant it to.
//!
//! - Drop keys: keyframes (IDR) after the first are skipped, so later frames keep predicting from old
//!   pictures (the classic bloom, and it carries across the loop point).
//! - Splice: switch to another clip mid-stream without its keyframe. The decoder gets that clip's
//!   parameter sets and its predicted frames, but keeps the old reference pictures, so the new clip's
//!   motion moves the old clip's pixels.

use crate::clip::Clip;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, TryRecvError, sync_channel};

#[derive(Clone, Copy, Debug)]
pub enum Cmd {
    /// Toggle skipping keyframes after the first.
    DropKeys,
    /// Continue from another clip, without its keyframe.
    Splice(usize),
    /// Start clean: reset the decoder and play the current clip from its first frame.
    Restart,
}

/// A decoded picture on its way to the screen.
pub struct Frame {
    pub pic: filmcraft_h264::Picture,
    /// Which clip's bitstream made it, and the command generation it was decoded under.
    pub clip: usize,
    pub generation: u64,
}

/// What the decode thread reports back (for the HUD and the measurements).
#[derive(Default)]
pub struct Stats {
    pub decoded: AtomicU64,
    pub errors: AtomicU64,
    pub skipped_keys: AtomicU64,
    pub generation: AtomicU64,
    pub drop_keys: AtomicBool,
    pub clip: AtomicUsize,
    pub last_error: std::sync::Mutex<String>,
}

pub struct Feed {
    clips: Vec<Arc<Clip>>,
    cur: usize,
    pos: usize,
    drop_keys: bool,
    /// Parameter sets to prepend to the next access unit (after a splice).
    inject: Option<Vec<u8>>,
    /// The decoder has seen a keyframe since the last restart.
    started: bool,
    nal_len: usize,
}

impl Feed {
    pub fn new(clips: Vec<Arc<Clip>>) -> Self {
        Self { clips, cur: 0, pos: 0, drop_keys: false, inject: None, started: false, nal_len: 4 }
    }

    pub fn decoder(&mut self) -> filmcraft_h264::Decoder {
        // Fewer worker threads means fewer pictures in flight (threads + 2), so a key acts sooner.
        let threads = std::env::var("SPIKE_THREADS").ok().and_then(|v| v.parse().ok()).unwrap_or(0usize);
        let mut dec = if threads > 0 { filmcraft_h264::Decoder::with_threads(threads) } else { filmcraft_h264::Decoder::new() };
        let _ = dec.configure_avcc(&self.clips[self.cur].avcc);
        self.nal_len = dec.nal_length_size().unwrap_or(4);
        dec
    }

    pub fn apply(&mut self, cmd: Cmd) -> bool {
        match cmd {
            Cmd::DropKeys => self.drop_keys = !self.drop_keys,
            Cmd::Splice(i) if i < self.clips.len() && i != self.cur => {
                self.cur = i;
                self.pos %= self.clips[i].aus.len().max(1);
                self.inject = Some(param_sets(&self.clips[i].avcc, self.nal_len));
            }
            Cmd::Splice(_) => return false,
            Cmd::Restart => {
                self.pos = 0;
                self.started = false;
                self.inject = None;
                return true; // the caller resets the decoder
            }
        }
        false
    }

    /// The next access unit to decode (looping), with what was skipped on the way.
    pub fn next(&mut self, stats: &Stats) -> (Vec<u8>, i64) {
        let clip = self.clips[self.cur].clone();
        loop {
            let i = self.pos % clip.aus.len();
            self.pos = i + 1;
            let au = &clip.aus[i];
            // A splice lands on a predicted frame: skip ahead past the new clip's keyframe if we hit one.
            if au.key && (self.inject.is_some() || (self.drop_keys && self.started)) {
                stats.skipped_keys.fetch_add(1, Ordering::Relaxed);
                continue;
            }
            if au.key {
                self.started = true;
            }
            let mut data = self.inject.take().unwrap_or_default();
            data.extend_from_slice(&au.data);
            return (data, au.pts);
        }
    }
}

/// An avcC's SPS and PPS as length-prefixed NAL units, to hand the decoder inline.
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
            out.extend_from_slice(&n[4 - nal_len..]);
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

/// Run the feed and decoder on their own thread. Frames go out through a small bounded queue (the
/// back-pressure paces decoding to display), commands come in through `cmds`.
pub fn spawn(clips: Vec<Arc<Clip>>, depth: usize) -> (SyncSender<Cmd>, Receiver<Frame>, Arc<Stats>) {
    let (cmd_tx, cmd_rx) = sync_channel::<Cmd>(16);
    let (frame_tx, frame_rx) = sync_channel::<Frame>(depth);
    let stats = Arc::new(Stats::default());
    let st = stats.clone();
    std::thread::Builder::new()
        .name("decode".into())
        .spawn(move || {
            let mut feed = Feed::new(clips);
            let mut dec = feed.decoder();
            let mut generation = 0u64;
            loop {
                loop {
                    match cmd_rx.try_recv() {
                        Ok(c) => {
                            generation += 1;
                            if feed.apply(c) {
                                dec = feed.decoder();
                            }
                            st.generation.store(generation, Ordering::Relaxed);
                            st.drop_keys.store(feed.drop_keys, Ordering::Relaxed);
                            st.clip.store(feed.cur, Ordering::Relaxed);
                        }
                        Err(TryRecvError::Empty) => break,
                        Err(TryRecvError::Disconnected) => return,
                    }
                }
                let (au, pts) = feed.next(&st);
                // The command generation rides in the timestamp's high bits, so each picture says which
                // commands had been applied when its access unit went in (exact key-to-screen latency).
                match dec.decode(&au, ((generation as i64) << 40) | (pts & ((1 << 40) - 1))) {
                    Ok(pics) => {
                        for pic in pics {
                            st.decoded.fetch_add(1, Ordering::Relaxed);
                            let generation = (pic.pts >> 40) as u64;
                            if frame_tx.send(Frame { pic, clip: feed.cur, generation }).is_err() {
                                return;
                            }
                        }
                    }
                    Err(e) => {
                        st.errors.fetch_add(1, Ordering::Relaxed);
                        if let Ok(mut m) = st.last_error.lock() {
                            *m = e.to_string();
                        }
                    }
                }
            }
        })
        .expect("spawn decode thread");
    (cmd_tx, frame_rx, stats)
}

//! Spout output: the picture as a Spout sender other apps (Resolume, TouchDesigner, OBS with its Spout plugin, VDMX
//! on Windows…) can receive. The sender owns a DirectX 11 texture shared with a legacy shared handle, registers its
//! name and texture in Spout's shared memory (`SpoutSenderNames`, the sender's own `SharedTextureInfo`,
//! `ActiveSenderName`) and guards each write with the sender's access mutex, as the Spout 2 SDK does; no Spout code
//! is used. Frames arrive as RGBA8 on the CPU and are written to the texture on a thread of the sender's own, so a
//! slow receiver never holds up the app; a frame that comes while the last is still being written is dropped.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{SyncSender, TrySendError, sync_channel};
use std::sync::{Arc, Mutex};

#[cfg(windows)]
mod win;

/// The name a sender takes when nothing else is asked for (`MOSHPIT_SPOUT_NAME` changes it).
pub const DEFAULT_NAME: &str = "moshpit-native";

/// What a running sender has done.
#[derive(Default)]
pub struct Stats {
    pub frames: AtomicU64,
    pub dropped: AtomicU64,
    pub error: Mutex<String>,
    /// The size of the last frame sent.
    pub size: Mutex<(usize, usize)>,
}

struct Frame {
    width: usize,
    height: usize,
    rgba: Vec<u8>,
}

/// A running Spout sender. Dropping it stops the thread and takes the name out of Spout's list.
pub struct Sender {
    name: String,
    tx: Option<SyncSender<Frame>>,
    thread: Option<std::thread::JoinHandle<()>>,
    stats: Arc<Stats>,
}

impl Sender {
    /// Start a sender called `name` (or `name_2`, `name_3`… when another sender has it).
    pub fn start(name: &str) -> Result<Sender, String> {
        #[cfg(windows)]
        {
            let (tx, rx) = sync_channel::<Frame>(1);
            let (ready_tx, ready_rx) = std::sync::mpsc::channel();
            let stats = Arc::new(Stats::default());
            let st = stats.clone();
            let want = name.to_string();
            let thread = std::thread::Builder::new()
                .name("spout".into())
                .spawn(move || {
                    let mut s = match win::Spout::new(&want) {
                        Ok(s) => {
                            let _ = ready_tx.send(Ok(s.name().to_string()));
                            s
                        }
                        Err(e) => {
                            let _ = ready_tx.send(Err(e));
                            return;
                        }
                    };
                    while let Ok(f) = rx.recv() {
                        match s.send(f.width, f.height, &f.rgba) {
                            Ok(true) => {
                                st.frames.fetch_add(1, Ordering::Relaxed);
                                *st.size.lock().unwrap() = (f.width, f.height);
                            }
                            Ok(false) => {
                                st.dropped.fetch_add(1, Ordering::Relaxed);
                            }
                            Err(e) => *st.error.lock().unwrap() = e,
                        }
                    }
                })
                .map_err(|e| e.to_string())?;
            let name = ready_rx.recv().map_err(|_| "the Spout thread stopped".to_string())??;
            Ok(Sender { name, tx: Some(tx), thread: Some(thread), stats })
        }
        #[cfg(not(windows))]
        {
            let _ = (name, sync_channel::<Frame>, TrySendError::<Frame>::Full);
            Err("Spout output is Windows only (Syphon on macOS follows).".into())
        }
    }

    /// The name receivers see.
    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn stats(&self) -> &Stats {
        &self.stats
    }

    /// Send a frame (RGBA8, straight alpha, rows top to bottom). Dropped when the last one is still being written.
    pub fn send(&self, width: usize, height: usize, rgba: Vec<u8>) {
        if width == 0 || height == 0 || rgba.len() < width * height * 4 {
            return;
        }
        if let Some(tx) = &self.tx {
            match tx.try_send(Frame { width, height, rgba }) {
                Ok(()) => {}
                Err(TrySendError::Full(_)) => {
                    self.stats.dropped.fetch_add(1, Ordering::Relaxed);
                }
                Err(TrySendError::Disconnected(_)) => {}
            }
        }
    }
}

impl Drop for Sender {
    fn drop(&mut self) {
        self.tx = None;
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// The senders Spout knows of, in its order (empty where there is no Spout).
pub fn senders() -> Vec<String> {
    #[cfg(windows)]
    {
        win::senders()
    }
    #[cfg(not(windows))]
    {
        Vec::new()
    }
}

/// The active sender (the one receivers take when they aren't given a name).
pub fn active() -> Option<String> {
    #[cfg(windows)]
    {
        win::active()
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// Receive a sender's current picture as a Spout receiver does (open its shared texture and copy it): width,
/// height and RGBA8. For tests and diagnostics.
pub fn receive(name: &str) -> Result<(usize, usize, Vec<u8>), String> {
    #[cfg(windows)]
    {
        win::receive(name)
    }
    #[cfg(not(windows))]
    {
        let _ = name;
        Err("Spout is Windows only.".into())
    }
}

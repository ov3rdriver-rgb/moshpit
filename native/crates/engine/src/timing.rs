//! Per-effect render times (the Electron rack's "ms" badges): off unless a host turns it on (the desktop app does,
//! for its rack), so renders and tests pay nothing. Each effect instance keeps a smoothed time, by its id.

use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

static ON: AtomicBool = AtomicBool::new(false);
static TIMES: Mutex<Option<HashMap<String, f64>>> = Mutex::new(None);

/// Start (or stop) keeping times.
pub fn enable(on: bool) {
    ON.store(on, Ordering::Relaxed);
}

/// The time an effect step starts, when timing is on.
pub fn start() -> Option<Instant> {
    ON.load(Ordering::Relaxed).then(Instant::now)
}

/// An effect step finished: fold its time into the instance's average (a third new, two thirds old).
pub fn record(id: &str, t0: Option<Instant>) {
    let Some(t0) = t0 else { return };
    let ms = t0.elapsed().as_secs_f64() * 1000.0;
    let mut g = TIMES.lock().unwrap_or_else(|e| e.into_inner());
    let m = g.get_or_insert_with(HashMap::new);
    let v = m.entry(id.to_string()).or_insert(ms);
    *v = *v * (2.0 / 3.0) + ms / 3.0;
}

/// An effect instance's smoothed render time in ms (None: not rendered since timing started).
pub fn ms(id: &str) -> Option<f64> {
    TIMES.lock().unwrap_or_else(|e| e.into_inner()).as_ref()?.get(id).copied()
}

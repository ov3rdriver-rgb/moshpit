//! Fresh ids, as the TypeScript code makes them from `crypto.randomUUID()`: `uid(prefix)` is the prefix and 10
//! hex digits, effect instances are `fx_` and 12. Tests can make them count up (`counting`), as the command
//! oracle does in TypeScript, so a recorded command replays with the same ids.

use std::cell::Cell;
use std::sync::atomic::{AtomicU64, Ordering};

thread_local! {
    static COUNT: Cell<Option<u64>> = const { Cell::new(None) };
}

/// From now on (on this thread) ids count up from `n`; None goes back to random ids.
pub fn counting(n: Option<u64>) {
    COUNT.with(|c| c.set(n));
}

/// A uuid's 32 hex digits (no dashes).
pub fn uuid_hex() -> String {
    if let Some(n) = COUNT.with(|c| c.get()) {
        COUNT.with(|c| c.set(Some(n + 1)));
        return format!("{n:010x}0040008000000000000000");
    }
    static N: AtomicU64 = AtomicU64::new(0);
    let mix = |mut x: u64| {
        x ^= x >> 33;
        x = x.wrapping_mul(0xff51afd7ed558ccd);
        x ^= x >> 33;
        x = x.wrapping_mul(0xc4ceb9fe1a85ec53);
        x ^ (x >> 33)
    };
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(0);
    let n = N.fetch_add(1, Ordering::Relaxed);
    let a = mix(t ^ n.wrapping_mul(0x9e3779b97f4a7c15) ^ (std::process::id() as u64).rotate_left(32));
    let b = mix(a ^ n.rotate_left(17) ^ 0x5851f42d4c957f2d);
    format!("{a:016x}{b:016x}")
}

/// `<prefix>_` and 10 hex digits.
pub fn uid(prefix: &str) -> String {
    format!("{prefix}_{}", &uuid_hex()[..10])
}

/// An effect instance id: `fx_` and 12 hex digits.
pub fn instance_id() -> String {
    format!("fx_{}", &uuid_hex()[..12])
}

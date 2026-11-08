//! OS-specific pieces kept in one place: Spout output on Windows (`spout`). Syphon on macOS follows; until then
//! `spout::Sender::start` says it isn't available there.

pub mod spout;

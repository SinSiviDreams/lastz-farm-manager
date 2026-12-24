//! Reads the state of Last Z farm accounts running in LDPlayer.
//!
//! Nothing in this crate taps the screen or sends game messages: it restarts the game, listens to what the server
//! sends at login, and turns that into a [`state::FarmState`].

pub mod adb;
pub mod advice;
pub mod emulator;
pub mod manager;
pub mod net;
pub mod process;
pub mod refresh;
pub mod settings;
pub mod sfs;
pub mod state;
pub mod store;

/// Milliseconds since the Unix epoch, the unit the game uses.
pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

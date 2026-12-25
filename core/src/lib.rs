//! Reads the state of Last Z farm accounts running in LDPlayer.
//!
//! Reading a farm needs no taps: [`refresh`] restarts the game, listens to what the server sends at login, and turns that
//! into a [`state::FarmState`]. Everything that does tap is in [`actions`], which never sends messages of its own either:
//! it presses the game's buttons and checks the server's reply.

pub mod actions;
pub mod adb;
pub mod advice;
pub mod alerts;
pub mod base;
pub mod client_key;
pub mod emulator;
pub mod events;
pub mod growth;
pub mod items;
pub mod manager;
pub mod marches;
pub mod trucks;
pub mod arena;
pub mod shop;
pub mod missions;
pub mod net;
pub mod ocr;
pub mod play_store;
pub mod process;
pub mod profile;
pub mod refresh;
pub mod schedule;
pub mod screen;
pub mod session;
pub mod harvest;
mod rallies;
pub mod shield;
pub mod speed;
pub mod settings;
pub mod sfs;
pub mod state;
pub mod store;
pub mod tasks;

/// Milliseconds since the Unix epoch, the unit the game uses.
pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

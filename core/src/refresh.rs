//! One reading of one farm: start the VM, restart the game, listen until login is complete, shut down again.

use crate::adb::Device;
use crate::emulator::LdPlayer;
use crate::net::Decoder;
use crate::settings::{data_dir, Settings};
use crate::state::{Collector, FarmState};
use crate::now_ms;
use anyhow::{anyhow, bail, Result};
use std::io::Read;
use std::sync::mpsc::{channel, RecvTimeoutError};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, Default)]
pub struct Options {
    /// Restart the game even if it is already open, which interrupts whoever is playing.
    pub takeover: bool,
    pub keep_open: bool,
}

/// The game was already open. Not an error to alarm about: somebody may be playing.
#[derive(Debug)]
pub struct InUse;

impl std::fmt::Display for InUse {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Last Z is already open there, so someone may be playing. Nothing was touched.")
    }
}
impl std::error::Error for InUse {}

pub fn refresh(
    index: u32,
    cfg: &Settings,
    opt: Options,
    progress: &dyn Fn(&str),
    cancelled: &dyn Fn() -> bool,
) -> Result<FarmState> {
    let ld = LdPlayer::new(&cfg.ldconsole);
    let before = ld.get(index)?;
    if !before.rooted {
        bail!("Root is off for this VM, so its game data can't be read. Turn it on in LDPlayer: Settings > Other settings > Root permission.");
    }
    if cfg.decoder_key.trim().is_empty() {
        bail!("The decoder key is missing. Add it in Settings.");
    }
    // From here on the VM is ours to close if we were the ones who started it.
    let _quit = Quit { ld: &ld, index, active: !before.running && !opt.keep_open };

    progress(if before.running { "Connecting" } else { "Starting the emulator" });
    ld.launch(index, cfg.window, cancelled)?;
    let dev = Device::connect(ld.adb_path(), index, Duration::from_secs(120), cancelled)?;
    if !dev.has_root() {
        bail!("Root is on in LDPlayer's settings but not active. Restart this VM.");
    }
    if !dev.game_installed() {
        bail!("Last Z is not installed on this VM.");
    }
    let was_open = dev.game_running();
    if before.running && was_open && !opt.takeover {
        return Err(InUse.into());
    }

    let result = login(&dev, cfg, progress, cancelled);
    if before.running && !was_open && !opt.keep_open {
        let _ = dev.stop_game(); // leave a VM that was already on the way we found it
    }
    result.map_err(|e| {
        if cancelled() {
            return anyhow!("cancelled");
        }
        match save_screenshot(&dev, index) {
            Ok(path) => anyhow!("{e} Screenshot: {path}"),
            Err(_) => e,
        }
    })
}

fn login(dev: &Device, cfg: &Settings, progress: &dyn Fn(&str), cancelled: &dyn Fn() -> bool) -> Result<FarmState> {
    dev.stop_game()?;
    let mut stream = dev.stream_packets()?;
    let mut pipe = stream.child.stdout.take().expect("piped");
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let mut buf = vec![0u8; 1 << 16];
        while let Ok(n) = pipe.read(&mut buf) {
            if n == 0 || tx.send(buf[..n].to_vec()).is_err() {
                break;
            }
        }
    });

    let mut decoder = Decoder::new(&cfg.decoder_key);
    let mut seen = Collector::default();
    // tcpdump announces itself with a file header; only then is it safe to start the game without missing the login.
    let first = rx
        .recv_timeout(Duration::from_secs(15))
        .map_err(|_| anyhow!("Could not listen to the game's traffic (tcpdump did not start)."))?;
    decoder.feed(&first)?;

    progress("Logging in");
    dev.start_game()?;
    let deadline = Instant::now() + Duration::from_secs(cfg.login_timeout_secs);
    let mut logged_in: Option<Instant> = None;
    loop {
        if cancelled() {
            bail!("cancelled");
        }
        match rx.recv_timeout(Duration::from_millis(500)) {
            Ok(bytes) => decoder.feed(&bytes)?.into_iter().for_each(|m| seen.add(m)),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => bail!("The connection to the emulator was lost."),
        }
        if seen.logged_in() && logged_in.is_none() {
            progress("Reading");
            logged_in = Some(Instant::now());
        }
        // Not every account gets every message (no alliance, low level), so don't wait for all of them forever.
        if seen.complete() || logged_in.is_some_and(|t| t.elapsed() > Duration::from_secs(25)) {
            return seen.state(now_ms()).ok_or_else(|| anyhow!("The login data could not be understood."));
        }
        if Instant::now() > deadline {
            match &decoder.last_error {
                Some(e) if decoder.failed > 0 => bail!("The game answered, but its messages could not be read: {e}."),
                _ => bail!(
                    "The game did not log in within {} seconds. It may need an update or be under maintenance.",
                    cfg.login_timeout_secs
                ),
            }
        }
    }
}

fn save_screenshot(dev: &Device, index: u32) -> Result<String> {
    let dir = data_dir()?.join("failures");
    std::fs::create_dir_all(&dir)?;
    let path = dir.join(format!("vm{index}.png")); // one per VM: the last failure is the useful one
    std::fs::write(&path, dev.screenshot_png()?)?;
    Ok(path.display().to_string())
}

struct Quit<'a> {
    ld: &'a LdPlayer,
    index: u32,
    active: bool,
}

impl Drop for Quit<'_> {
    fn drop(&mut self) {
        if self.active {
            let _ = self.ld.quit(self.index);
        }
    }
}

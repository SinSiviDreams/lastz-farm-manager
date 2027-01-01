//! One reading of one farm: start the VM, restart the game, listen until login is complete, shut down again.

use crate::actions::GameClosed;
use crate::adb::Device;
use crate::emulator::LdPlayer;
use crate::screen::not_responding;
use crate::session::Session;
use crate::{client_key, ocr, play_store};
use crate::settings::{data_dir, Settings};
use crate::state::FarmState;
use crate::now_ms;
use anyhow::{anyhow, bail, Result};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, Default)]
pub struct Options {
    /// Restart the game even if it is already open, which interrupts whoever is playing.
    pub takeover: bool,
    pub keep_open: bool,
    /// Leave a VM alone if it is open at all: whoever opened it is about to use it.
    pub only_if_closed: bool,
}

/// Somebody may be playing. Not an error to alarm about.
#[derive(Debug)]
pub enum InUse {
    /// The game was already open.
    Open,
    /// The account logged in on another device, which ended the app's login.
    Elsewhere,
}

impl std::fmt::Display for InUse {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            InUse::Open => "Last Z is already open there, so someone may be playing. Nothing was touched.",
            InUse::Elsewhere => "This account logged in on another device, so someone may be playing. The app stopped there.",
        })
    }
}
impl std::error::Error for InUse {}

/// The game's servers are closed for now. Worth trying again later, and not a fault.
#[derive(Debug)]
pub struct Maintenance;

impl std::fmt::Display for Maintenance {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Last Z is under maintenance.")
    }
}
impl std::error::Error for Maintenance {}

pub struct Reading {
    pub state: FarmState,
    /// Set when the game had a new decoder key; it belongs in the settings.
    pub new_key: Option<String>,
}

/// What to do in the game once it is logged in. Returns whether anything changed, in which case the farm is read again.
pub type Work<'w> = &'w mut dyn FnMut(&mut Session, &FarmState) -> Result<bool>;

/// For when there is nothing to do but read.
pub fn only_read(_: &mut Session, _: &FarmState) -> Result<bool> {
    Ok(false)
}

pub fn refresh(
    index: u32,
    cfg: &Settings,
    opt: Options,
    progress: &dyn Fn(&str),
    cancelled: &dyn Fn() -> bool,
    work: Work,
) -> Result<Reading> {
    let ld = LdPlayer::new(&cfg.ldconsole);
    let before = ld.get(index)?;
    if before.running && opt.only_if_closed {
        return Err(InUse::Open.into());
    }
    if !before.rooted {
        if !cfg.auto_root {
            bail!("Root is off for this VM, so its game data can't be read. Allow the app to turn it on in Settings.");
        }
        if before.running {
            bail!("Root is off for this VM and it is open now. Close it, then check again: root is turned on at the next start.");
        }
        progress("Turning on root");
        ld.enable_root(index)?;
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
        return Err(InUse::Open.into());
    }

    let result = read(&dev, index, cfg, progress, cancelled, work);
    if before.running && !was_open && !opt.keep_open {
        let _ = dev.stop_game(); // leave a VM that was already on the way we found it
    }
    result.map_err(|e| if cancelled() { anyhow!("cancelled") } else { e })
}

/// How long the first start after an update may take: the game then downloads more files itself.
const AFTER_UPDATE: Duration = Duration::from_secs(20 * 60);

fn read(
    dev: &Device,
    index: u32,
    cfg: &Settings,
    progress: &dyn Fn(&str),
    cancelled: &dyn Fn() -> bool,
    work: Work,
) -> Result<Reading> {
    // Shows what was on screen when it went wrong.
    let with_screenshot = |e: anyhow::Error| match save_screenshot(dev, index) {
        Ok(path) if !cancelled() => anyhow!("{e:#} Screenshot: {path}"),
        _ => e,
    };
    let mut key = cfg.decoder_key.trim().to_string();
    let mut new_key = None;
    if key.is_empty() {
        progress("Reading the decoder key from the game");
        key = client_key::from_device(dev)?;
        new_key = Some(key.clone());
    }
    let mut before_work = None;
    let mut reopened = false;
    let mut restarted = false;
    progress("Logging in");
    let mut limit = Duration::from_secs(cfg.login_timeout_secs);
    let mut updated = false;
    loop {
        let why = match login(dev, &key, limit, progress, cancelled).map_err(with_screenshot)? {
            Login::Done(state, mut session) => {
                if before_work.is_none() {
                    match work(&mut session, &state) {
                        Ok(false) => {}
                        Ok(true) => {
                            // Only a fresh login shows for certain what the actions changed.
                            before_work = Some(state);
                            progress("Checking the result");
                            continue;
                        }
                        // What is done by now is in the log, so the rest follows.
                        Err(e) if e.is::<GameClosed>() && !reopened => {
                            reopened = true;
                            progress("The game closed by itself; logging in again");
                            continue;
                        }
                        Err(e) => return Err(e),
                    }
                }
                return Ok(Reading { state: *state, new_key });
            }
            // The farm was read and worked on; not getting in again is no reason to throw that away.
            _ if before_work.is_some() => {
                let state = *before_work.expect("checked");
                return Ok(Reading { state, new_key });
            }
            Login::Maintenance => return Err(Maintenance.into()),
            Login::Unreadable(e) => {
                // A game update may have changed the key. The game itself knows the new one.
                let found = client_key::from_device(dev)?;
                if found == key {
                    return Err(with_screenshot(anyhow!("The game answered, but its messages could not be read: {e}.")));
                }
                progress("The decoder key changed; logging in again");
                key = found.clone();
                new_key = Some(found);
                continue;
            }
            Login::WantsUpdate if updated => {
                return Err(with_screenshot(anyhow!("The game was updated but still asks for an update.")));
            }
            Login::WantsUpdate => anyhow!("The game asks for an update."),
            // Loading sometimes gets stuck, above all when several emulators are busy. A new start helps then.
            Login::TimedOut if !updated && !restarted => {
                restarted = true;
                progress("The game did not finish loading; starting it again");
                continue;
            }
            Login::TimedOut if updated => {
                return Err(with_screenshot(anyhow!("The game was updated but did not log in within 20 minutes.")));
            }
            // An update that can't be skipped may look different, so the Play Store is asked in this case too.
            Login::TimedOut => anyhow!(
                "The game did not log in within {} seconds. It may be under maintenance or need an update.",
                cfg.login_timeout_secs
            ),
        };
        let why = with_screenshot(why); // before the Play Store covers the game
        if !cfg.auto_update {
            return Err(why);
        }
        match play_store::update(dev, progress, cancelled) {
            Ok(true) => {}
            Ok(false) => return Err(why.context("The Play Store has no newer version yet.")),
            Err(e) => return Err(with_screenshot(e.context("The Play Store update did not work"))),
        }
        progress("Starting the updated game");
        updated = true;
        limit = AFTER_UPDATE;
    }
}

enum Login<'a> {
    Done(Box<FarmState>, Box<Session<'a>>),
    /// The game says there is a new version.
    WantsUpdate,
    /// The game says its servers are closed.
    Maintenance,
    /// Messages arrive but don't decode.
    Unreadable(String),
    TimedOut,
}

/// What the text on the screen says about why there is no login. Only the middle counts, where pop-ups are: the bottom
/// shows gameplay tips, which can mention anything.
fn trouble(lines: &[ocr::Line]) -> Option<Login<'static>> {
    let text: Vec<String> = lines.iter().filter(|l| (250..780).contains(&l.y)).map(|l| l.text.to_lowercase()).collect();
    let text = text.join(" ");
    if text.contains("maintenance") {
        Some(Login::Maintenance)
    } else if text.contains("new version") || (text.contains("version") && text.contains("update")) {
        Some(Login::WantsUpdate)
    } else {
        None
    }
}

fn login<'a>(
    dev: &'a Device,
    key: &str,
    limit: Duration,
    progress: &dyn Fn(&str),
    cancelled: &'a dyn Fn() -> bool,
) -> Result<Login<'a>> {
    let mut s = Session::start(dev, key, cancelled)?;
    let deadline = Instant::now() + limit;
    let mut next_look = Instant::now() + Duration::from_secs(20);
    let mut logged_in: Option<Instant> = None;
    loop {
        s.listen(Duration::from_millis(500))?;
        if s.seen.logged_in() && logged_in.is_none() {
            progress("Reading");
            logged_in = Some(Instant::now());
        }
        // Not every account gets every message (no alliance, low level), so don't wait for all of them forever.
        if s.seen.complete() || logged_in.is_some_and(|t| t.elapsed() > Duration::from_secs(25)) {
            let state = s.seen.state(now_ms()).ok_or_else(|| anyhow!("The login data could not be understood."))?;
            return Ok(Login::Done(Box::new(state), Box::new(s)));
        }
        if logged_in.is_none() && Instant::now() > next_look {
            if let Some(e) = s.decoder.last_error.as_ref().filter(|_| s.decoder.failed > 3) {
                return Ok(Login::Unreadable(e.clone()));
            }
            dev.close_ads();
            // Without text recognition a pop-up is not seen; the time limit still applies.
            let lines = dev.screenshot_png().and_then(|png| ocr::read(&png)).unwrap_or_default();
            if let Some(found) = trouble(&lines) {
                return Ok(found);
            }
            if let Some(wait) = not_responding(&lines) {
                dev.tap(wait.0, wait.1)?;
            }
            next_look = Instant::now() + Duration::from_secs(10);
        }
        if Instant::now() > deadline {
            return Ok(match &s.decoder.last_error {
                Some(e) if s.decoder.failed > 0 => Login::Unreadable(e.clone()),
                _ => Login::TimedOut,
            });
        }
    }
}

fn save_screenshot(dev: &Device, index: u32) -> Result<String> {
    save_picture(&format!("vm{index}"), &dev.screenshot_png()?)
}

/// Keeps one picture per name: the last failure is the useful one.
pub fn save_picture(name: &str, png: &[u8]) -> Result<String> {
    let dir = data_dir()?.join("failures");
    std::fs::create_dir_all(&dir)?;
    let path = dir.join(format!("{name}.png"));
    std::fs::write(&path, png)?;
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

#[cfg(test)]
mod tests {
    use super::*;

    fn says(lines: &[(i32, &str)]) -> &'static str {
        let l: Vec<_> = lines.iter().map(|(y, t)| ocr::Line { text: t.to_string(), x: 0, y: *y, w: 9, h: 9, words: vec![] }).collect();
        match trouble(&l) {
            Some(Login::WantsUpdate) => "update",
            Some(Login::Maintenance) => "maintenance",
            _ => "nothing",
        }
    }

    #[test]
    fn reads_popups_but_not_tips() {
        assert_eq!(says(&[(438, "A new version detected. Visiting Google Play"), (457, "to update the game is recommended.")]), "update");
        assert_eq!(says(&[(430, "Server under maintenance. Please"), (450, "log in later.")]), "maintenance");
        assert_eq!(says(&[(916, "Tip: maintenance of your walls matters"), (859, "Loading...")]), "nothing");
        assert_eq!(says(&[(440, "Update your buildings")]), "nothing");
    }

    /// Real screenshots stay out of git (they show other players), so this only runs where they exist.
    #[test]
    fn matches_real_screens() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../research/screens");
        for f in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let name = f.file_name().into_string().unwrap();
            if name.starts_with("vm") || name.contains("_live") || name.starts_with(['1', '2', '3']) {
                let lines = ocr::read(&std::fs::read(f.path()).unwrap()).unwrap();
                assert_eq!(matches!(trouble(&lines), Some(Login::WantsUpdate)), name.starts_with("vm"), "{name}");
            }
        }
    }
}

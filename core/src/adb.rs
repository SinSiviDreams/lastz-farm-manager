//! adb commands for one emulator instance.

use crate::process::{command, run, Output};
use anyhow::{bail, Result};
use std::path::PathBuf;
use std::process::{Child, Stdio};
use std::time::{Duration, Instant};

pub const PACKAGE: &str = "com.readygo.barrel.gp";
const ACTIVITY: &str = "com.im30.aps.debug.UnityPlayerActivityCustom";
/// LDPlayer's own store app, which now and then covers the whole screen with a top-up offer after a game was started.
const AD_PACKAGE: &str = "com.android.ld.appstore";

pub struct Device {
    adb: PathBuf,
    serial: String,
}

impl Device {
    /// Waits until the instance answers. LDPlayer puts instance N on port 5554+2N (emulator) and 5555+2N (tcp).
    pub fn connect(adb: PathBuf, index: u32, timeout: Duration, cancelled: &dyn Fn() -> bool) -> Result<Self> {
        let emulator = format!("emulator-{}", 5554 + 2 * index);
        let tcp = format!("127.0.0.1:{}", 5555 + 2 * index);
        let host = |args: &[&str]| {
            let mut c = command(&adb);
            c.args(args);
            run(c, Duration::from_secs(20)).map(|o| o.text()).unwrap_or_default()
        };
        start_server(&adb);
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            if cancelled() {
                bail!("cancelled");
            }
            let mut devices = host(&["devices"]);
            if !online(&devices, &emulator) && !online(&devices, &tcp) {
                host(&["connect", &tcp]);
                devices = host(&["devices"]);
            }
            if let Some(serial) = [&emulator, &tcp].into_iter().find(|s| online(&devices, s)) {
                let d = Device { adb: adb.clone(), serial: serial.clone() };
                if d.shell("getprop sys.boot_completed").is_ok_and(|s| s == "1") {
                    return Ok(d);
                }
            }
            std::thread::sleep(Duration::from_secs(1));
        }
        bail!("Android did not answer on {tcp}")
    }

    fn exec(&self, args: &[&str], timeout: Duration) -> Result<Output> {
        let mut c = command(&self.adb);
        c.args(["-s", &self.serial]).args(args);
        run(c, timeout)
    }

    pub fn shell(&self, cmd: &str) -> Result<String> {
        Ok(self.exec(&["shell", cmd], Duration::from_secs(30))?.text())
    }

    pub fn has_root(&self) -> bool {
        self.shell("su -c id").is_ok_and(|s| s.contains("uid=0"))
    }

    pub fn game_running(&self) -> bool {
        self.shell(&format!("pidof {PACKAGE}")).is_ok_and(|s| !s.is_empty())
    }

    /// Whether Android answers and says that the game is gone. When it does not answer, nothing is known.
    pub fn game_closed(&self) -> bool {
        self.shell(&format!("pidof {PACKAGE} || echo gone")).is_ok_and(|s| s.trim() == "gone")
    }

    pub fn game_installed(&self) -> bool {
        self.shell(&format!("pm path {PACKAGE}")).is_ok_and(|s| s.contains("package:"))
    }

    pub fn stop_game(&self) -> Result<()> {
        self.shell(&format!("am force-stop {PACKAGE}")).map(|_| ())
    }

    pub fn start_game(&self) -> Result<()> {
        self.shell(&format!("am start -n {PACKAGE}/{ACTIVITY}")).map(|_| ())
    }

    pub fn tap(&self, x: i32, y: i32) -> Result<()> {
        self.shell(&format!("input tap {x} {y}")).map(|_| ())
    }

    pub fn back(&self) -> Result<()> {
        self.shell("input keyevent 4").map(|_| ())
    }

    pub fn swipe(&self, from: (i32, i32), to: (i32, i32), ms: u32) -> Result<()> {
        self.shell(&format!("input swipe {} {} {} {} {ms}", from.0, from.1, to.0, to.1)).map(|_| ())
    }

    /// Clears LDPlayer's advertising off the screen and leaves the app under it as it was. Returns whether there was any.
    ///
    /// The app that shows it is stopped, so nothing in the offer is ever tapped. Stopping it beforehand does not help:
    /// LDPlayer wakes it at every start of a game, and the offer comes some seconds later, even over another app.
    pub fn close_ads(&self) -> bool {
        let found = self.shell("dumpsys window windows | grep -E ' package=|isVisible='").is_ok_and(|s| shows_ad(&s));
        if found {
            let _ = self.shell(&format!("am force-stop {AD_PACKAGE}"));
            std::thread::sleep(Duration::from_millis(500)); // until it has faded out
        }
        found
    }

    /// Installed version number; it goes up with every Play Store update.
    pub fn game_version(&self) -> Option<i64> {
        let s = self.shell(&format!("dumpsys package {PACKAGE} | grep -m1 versionCode=")).ok()?;
        s.split_once("versionCode=")?.1.split_whitespace().next()?.parse().ok()
    }

    /// Raw output of a command, for files of up to some tens of megabytes.
    pub fn read_file(&self, cmd: &str) -> Result<Vec<u8>> {
        Ok(self.exec(&["exec-out", cmd], Duration::from_secs(60))?.stdout)
    }

    pub fn screenshot_png(&self) -> Result<Vec<u8>> {
        let o = self.exec(&["exec-out", "screencap", "-p"], Duration::from_secs(20))?;
        if !o.stdout.starts_with(b"\x89PNG") {
            bail!("no screenshot: {}", o.stderr);
        }
        Ok(o.stdout)
    }

    /// Streams the game's packets to this process. They are never written to disk, because login holds the account token.
    pub fn stream_packets(&self) -> Result<PacketStream> {
        // The game server's port is 8100 + state number.
        let script = format!(
            "echo $$ > {PID_FILE}; exec tcpdump -i any -s 0 -U -w - tcp portrange 8101-12000 2>/dev/null"
        );
        let child = command(&self.adb)
            // The outer `cat` matters: without a pipe, LDPlayer's `su` writes to a terminal, which turns every
            // 0x0A byte into 0x0D 0x0A and corrupts the packets.
            .args(["-s", &self.serial, "exec-out", &format!("su -c '{script}' | cat")])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        Ok(PacketStream { child, adb: self.adb.clone(), serial: self.serial.clone() })
    }
}

const PID_FILE: &str = "/data/local/tmp/lzfm-tcpdump.pid";

pub struct PacketStream {
    pub child: Child,
    adb: PathBuf,
    serial: String,
}

impl Drop for PacketStream {
    fn drop(&mut self) {
        let mut c = command(&self.adb);
        // Only our own tcpdump: another tool may be capturing too.
        c.args(["-s", &self.serial, "shell", &format!("su -c 'kill $(cat {PID_FILE}); rm -f {PID_FILE}'")]);
        let _ = run(c, Duration::from_secs(10));
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn online(devices: &str, serial: &str) -> bool {
    devices.lines().any(|l| {
        let mut p = l.split_whitespace();
        p.next() == Some(serial) && p.next() == Some("device")
    })
}

/// Whether a window of the advertising app is showing. Each window has a line with its owner, then one with its visibility.
fn shows_ad(windows: &str) -> bool {
    let mut ad = false;
    for word in windows.split_whitespace() {
        if let Some(owner) = word.strip_prefix("package=") {
            ad = owner == AD_PACKAGE;
        } else if ad && word == "isVisible=true" {
            return true;
        }
    }
    false
}

/// Started with no pipes attached: a server started by a piped command inherits the pipe and never lets go of it.
fn start_server(adb: &PathBuf) {
    if let Ok(mut c) = command(adb)
        .arg("start-server")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    {
        let deadline = Instant::now() + Duration::from_secs(20);
        while Instant::now() < deadline {
            if !matches!(c.try_wait(), Ok(None)) {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let _ = c.kill();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sees_ads_over_other_apps() {
        let window = |package: &str, visible: bool| {
            format!("    mOwnerUid=10029 showForAllUsers=false package={package} appop=NONE\n    isVisible={visible}\n")
        };
        let store = window("com.android.vending", true);
        assert!(shows_ad(&(window(AD_PACKAGE, true) + &store)));
        assert!(!shows_ad(&(window(AD_PACKAGE, false) + &store)), "open in the background, covering nothing");
        assert!(!shows_ad(&(store + &window("com.ldmnq.launcher3", true))));
        assert!(!shows_ad(""));
    }
}

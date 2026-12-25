//! adb commands for one emulator instance.

use crate::process::{command, run, Output};
use anyhow::{bail, Result};
use std::path::PathBuf;
use std::process::{Child, Stdio};
use std::time::{Duration, Instant};

pub const PACKAGE: &str = "com.readygo.barrel.gp";
const ACTIVITY: &str = "com.im30.aps.debug.UnityPlayerActivityCustom";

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

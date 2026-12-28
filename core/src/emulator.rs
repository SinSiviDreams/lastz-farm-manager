//! LDPlayer, driven through its `ldconsole.exe`.

use crate::process::{command, run};
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Serialize)]
pub struct Instance {
    pub index: u32,
    pub name: String,
    #[serde(skip)]
    pub window: isize,
    pub booted: bool,
    pub running: bool,
    /// From LDPlayer's own settings file; packets can only be read with root on.
    pub rooted: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WindowMode {
    Normal,
    Minimized,
    Hidden,
}

pub struct LdPlayer {
    exe: PathBuf,
}

impl LdPlayer {
    pub fn new(ldconsole: impl Into<PathBuf>) -> Self {
        Self { exe: ldconsole.into() }
    }

    /// LDPlayer's own adb. A different version (e.g. platform-tools on PATH) fights it over the adb server.
    pub fn adb_path(&self) -> PathBuf {
        self.exe.with_file_name("adb.exe")
    }

    fn call(&self, args: &[&str]) -> Result<String> {
        if !self.exe.exists() {
            bail!("LDPlayer was not found at {}. Set its location in Settings.", self.exe.display());
        }
        let mut c = command(&self.exe);
        c.args(args);
        Ok(run(c, Duration::from_secs(60))?.text())
    }

    pub fn list(&self) -> Result<Vec<Instance>> {
        let mut list = parse_list(&self.call(&["list2"])?);
        for i in &mut list {
            i.rooted = self.rooted(i.index);
        }
        Ok(list)
    }

    pub fn get(&self, index: u32) -> Result<Instance> {
        self.list()?
            .into_iter()
            .find(|i| i.index == index)
            .with_context(|| format!("LDPlayer has no instance number {index}"))
    }

    fn rooted(&self, index: u32) -> bool {
        let dir = self.exe.parent().unwrap_or(Path::new("."));
        std::fs::read_to_string(dir.join(format!("vms/config/leidian{index}.config")))
            .ok()
            .and_then(|s| serde_json::from_str::<serde_json::Value>(s.trim_start_matches('\u{feff}')).ok())
            .and_then(|v| v.get("basicSettings.rootMode")?.as_bool())
            .unwrap_or(false)
    }

    /// Starts the instance if needed and waits until Android is up.
    pub fn launch(&self, index: u32, window: WindowMode, cancelled: &dyn Fn() -> bool) -> Result<Instance> {
        // Usually it takes less than a minute.
        const BOOT: Duration = Duration::from_secs(120);
        if self.get(index)?.running {
            // Whoever opened it may be using it, so it is only waited for.
            let up = self.wait_until(index, window, Duration::from_secs(180), cancelled, |i| i.booted)?;
            return up.context("the emulator is open but did not finish starting within 3 minutes");
        }
        for again in [false, true] {
            if again {
                // Now and then one hangs while it starts, and works the next time.
                self.quit(index)?;
                self.wait_until(index, window, Duration::from_secs(30), cancelled, |i| !i.running)?;
            }
            self.start(index, window, cancelled)?;
            if let Some(up) = self.wait_until(index, window, BOOT, cancelled, |i| i.booted)? {
                return Ok(up);
            }
        }
        bail!("the emulator did not finish starting, also not at the second try")
    }

    /// Only one at a time: LDPlayer sometimes hangs when several are started at the same moment.
    fn start(&self, index: u32, window: WindowMode, cancelled: &dyn Fn() -> bool) -> Result<()> {
        static STARTING: Mutex<()> = Mutex::new(());
        let _turn = STARTING.lock().unwrap_or_else(PoisonError::into_inner);
        if cancelled() {
            bail!("cancelled");
        }
        self.call(&["launch", "--index", &index.to_string()])?;
        self.wait_until(index, window, Duration::from_secs(20), cancelled, |i| i.booted).map(|_| ())
    }

    /// Looks at the instance until it is as wanted. `None` if that took too long.
    fn wait_until(
        &self,
        index: u32,
        window: WindowMode,
        limit: Duration,
        cancelled: &dyn Fn() -> bool,
        ok: impl Fn(&Instance) -> bool,
    ) -> Result<Option<Instance>> {
        let deadline = Instant::now() + limit;
        while Instant::now() < deadline {
            if cancelled() {
                bail!("cancelled");
            }
            let inst = self.get(index)?;
            // Repeated on purpose: LDPlayer shows its window again while it boots.
            set_window(inst.window, window);
            if ok(&inst) {
                return Ok(Some(inst));
            }
            std::thread::sleep(Duration::from_millis(400));
        }
        Ok(None)
    }

    /// Turns root on in LDPlayer's settings. The VM must be closed: LDPlayer only applies it at the next start.
    pub fn enable_root(&self, index: u32) -> Result<()> {
        self.call(&["modify", "--index", &index.to_string(), "--root", "1"])?;
        if !self.rooted(index) {
            bail!("LDPlayer did not accept turning root on. Turn it on in LDPlayer: Settings > Other settings > Root permission.");
        }
        Ok(())
    }

    pub fn quit(&self, index: u32) -> Result<()> {
        self.call(&["quit", "--index", &index.to_string()]).map(|_| ())
    }
}

fn parse_list(text: &str) -> Vec<Instance> {
    text.lines()
        .filter_map(|line| {
            // index,name,top window,bound window,android started,pid,vbox pid,width,height,dpi
            // The name may contain commas, so count the other fields from the right.
            let (index, rest) = line.trim().split_once(',')?;
            let mut right: Vec<&str> = rest.rsplitn(9, ',').collect();
            right.reverse();
            let [name, top, _bound, started, pid, ..] = right[..] else { return None };
            if right.len() != 9 {
                return None;
            }
            Some(Instance {
                index: index.parse().ok()?,
                name: name.to_string(),
                window: top.parse().ok()?,
                booted: started == "1",
                running: pid.parse::<i64>().ok()? > 0,
                rooted: false,
            })
        })
        .collect()
}

#[cfg(windows)]
fn set_window(hwnd: isize, mode: WindowMode) {
    use windows_sys::Win32::UI::WindowsAndMessaging::*;
    if hwnd == 0 || mode == WindowMode::Normal {
        return;
    }
    let h = hwnd as *mut core::ffi::c_void;
    // SAFETY: plain window calls; a stale handle is checked first and at worst makes them fail.
    unsafe {
        if IsWindow(h) == 0 {
            return;
        }
        match mode {
            WindowMode::Hidden if IsWindowVisible(h) != 0 => {
                ShowWindow(h, SW_HIDE);
            }
            WindowMode::Minimized if IsIconic(h) == 0 => {
                ShowWindow(h, SW_SHOWMINNOACTIVE);
            }
            _ => {}
        }
    }
}

#[cfg(not(windows))]
fn set_window(_: isize, _: WindowMode) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_list2() {
        let l = parse_list("0,not used,0,0,0,-1,-1,540,960,240\n2,Ern,10,20,1,4321,99,540,960,240\n3,A, B,0,0,0,-1,-1,540,960,240\n");
        assert_eq!(l.len(), 3);
        assert!(!l[0].running && !l[0].booted);
        assert_eq!((l[1].index, l[1].name.as_str(), l[1].window), (2, "Ern", 10));
        assert!(l[1].running && l[1].booted);
        assert_eq!(l[2].name, "A, B");
    }
}

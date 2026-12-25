//! User settings, kept in `%LOCALAPPDATA%\LastZFarmManager\settings.json`.

use crate::alerts::{valid_webhook, Alerts};
use crate::emulator::WindowMode;
use crate::harvest;
use crate::profile::{self, FarmOptions, Mode, Profile, TaskOptions, WATCH_ONLY};
use crate::schedule::{valid_time, Schedule};
use crate::tasks::Task;
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub ldconsole: PathBuf,
    /// LDPlayer instance numbers the app may open.
    pub farms: Vec<u32>,
    pub max_parallel: usize,
    pub window: WindowMode,
    pub login_timeout_secs: u64,
    /// Turn root on for a farm that needs it, if its VM is closed.
    pub auto_root: bool,
    /// Install a Last Z update from the Play Store when the game asks for one.
    pub auto_update: bool,
    /// Nothing happens by itself while this is on: no scheduled checks, no alerts.
    pub paused: bool,
    pub schedule: Schedule,
    pub alerts: Alerts,
    pub profiles: Vec<Profile>,
    /// Per VM. A farm that is not listed is only watched.
    pub farm_options: BTreeMap<u32, FarmOptions>,
    /// Unprotected resources above this, without a shield, are pointed out.
    pub exposed_above: i64,
    pub harvest: harvest::Options,
    /// Constant the game client uses for its compressed replies. Changes with some game updates.
    pub decoder_key: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            ldconsole: r"C:\LDPlayer\LDPlayer14\ldconsole.exe".into(),
            farms: Vec::new(),
            max_parallel: 2,
            window: WindowMode::Hidden,
            login_timeout_secs: 180,
            auto_root: true,
            auto_update: true,
            paused: false,
            schedule: Schedule::default(),
            alerts: Alerts::default(),
            profiles: profile::defaults(),
            farm_options: BTreeMap::new(),
            exposed_above: 50_000_000,
            harvest: harvest::Options::default(),
            decoder_key: String::new(),
        }
    }
}

pub fn data_dir() -> Result<PathBuf> {
    let dir = match std::env::var_os("LZFM_DATA") {
        Some(d) => d.into(),
        None => dirs::data_local_dir().context("no local app data folder")?.join("LastZFarmManager"),
    };
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}

impl Settings {
    pub fn load() -> Result<Self> {
        let path = data_dir()?.join("settings.json");
        match std::fs::read_to_string(&path) {
            Ok(s) => {
                let mut s: Self = serde_json::from_str(&s).with_context(|| format!("{} is not valid", path.display()))?;
                s.add_new_tasks();
                Ok(s)
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e.into()),
        }
    }

    /// Starting rallies came later than the profiles, and is wanted on all farms that do anything at all.
    fn add_new_tasks(&mut self) {
        for p in self.profiles.iter_mut().filter(|p| p.mode != Mode::Watch) {
            p.tasks.entry(Task::Lead).or_insert(TaskOptions { on: true, ..Task::Lead.usual() });
        }
    }

    /// What may be done on this farm.
    pub fn profile(&self, vm: u32) -> Profile {
        let farm = self.farm_options.get(&vm).cloned().unwrap_or_default();
        let name = if farm.profile.is_empty() { WATCH_ONLY } else { &farm.profile };
        match self.profiles.iter().find(|p| p.name == name) {
            Some(p) => p.with(&farm),
            None => Profile { name: WATCH_ONLY.into(), ..Default::default() }, // its profile was removed: do nothing
        }
    }

    /// Brings numbers into range and refuses what can't be put right.
    pub fn check(&mut self) -> Result<()> {
        self.max_parallel = self.max_parallel.clamp(1, 8);
        self.login_timeout_secs = self.login_timeout_secs.clamp(60, 900);
        self.schedule.every_hours = self.schedule.every_hours.min(168);
        self.schedule.game_times.retain(|t| !t.trim().is_empty());
        let s = &self.schedule;
        if let Some(t) = s.game_times.iter().chain([&s.quiet_from, &s.quiet_to]).find(|t| !valid_time(t)) {
            bail!("\"{t}\" is not a time. Use hours and minutes, like 21:30.");
        }
        for p in &self.profiles {
            p.check()?;
        }
        for f in self.farm_options.values() {
            f.check()?;
        }
        self.alerts.discord_webhook = self.alerts.discord_webhook.trim().to_string();
        if !valid_webhook(&self.alerts.discord_webhook) {
            bail!("That is not a Discord webhook address. It starts with https://discord.com/api/webhooks/");
        }
        Ok(())
    }

    pub fn save(&self) -> Result<()> {
        let path = data_dir()?.join("settings.json");
        let tmp = path.with_extension("tmp");
        std::fs::write(&tmp, serde_json::to_string_pretty(self)?)?;
        std::fs::rename(tmp, path)?;
        Ok(())
    }
}

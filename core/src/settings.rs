//! User settings, kept in `%LOCALAPPDATA%\LastZFarmManager\settings.json`.

use crate::emulator::WindowMode;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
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
    /// Unprotected resources above this, without a shield, are pointed out.
    pub exposed_above: i64,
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
            exposed_above: 50_000_000,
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
            Ok(s) => serde_json::from_str(&s).with_context(|| format!("{} is not valid", path.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e.into()),
        }
    }

    pub fn save(&self) -> Result<()> {
        let path = data_dir()?.join("settings.json");
        let tmp = path.with_extension("tmp");
        std::fs::write(&tmp, serde_json::to_string_pretty(self)?)?;
        std::fs::rename(tmp, path)?;
        Ok(())
    }
}

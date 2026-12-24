//! History of farm states in SQLite. Holds no login data, chat or mail.

use crate::state::FarmState;
use anyhow::Result;
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use std::path::Path;
use std::sync::Mutex;

pub struct Store {
    db: Mutex<Connection>,
}

#[derive(Debug, Serialize)]
pub struct Point {
    pub at: i64,
    pub power: Option<i64>,
    pub zent: Option<i64>,
    pub wood: Option<i64>,
    pub electricity: Option<i64>,
}

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        Self::init(Connection::open(path)?)
    }

    fn init(db: Connection) -> Result<Self> {
        db.execute_batch(
            "PRAGMA journal_mode = WAL;
             CREATE TABLE IF NOT EXISTS readings (
                 vm INTEGER NOT NULL, captured_at INTEGER NOT NULL, uid TEXT NOT NULL, state TEXT NOT NULL,
                 PRIMARY KEY (vm, captured_at)
             ) WITHOUT ROWID;",
        )?;
        Ok(Self { db: Mutex::new(db) })
    }

    pub fn save(&self, vm: u32, s: &FarmState) -> Result<()> {
        self.db.lock().unwrap().execute(
            "INSERT OR REPLACE INTO readings VALUES (?1, ?2, ?3, ?4)",
            params![vm, s.captured_at, s.uid, serde_json::to_string(s)?],
        )?;
        Ok(())
    }

    pub fn latest(&self, vm: u32) -> Result<Option<FarmState>> {
        let json: Option<String> = self
            .db
            .lock()
            .unwrap()
            .query_row("SELECT state FROM readings WHERE vm = ?1 ORDER BY captured_at DESC LIMIT 1", [vm], |r| r.get(0))
            .optional()?;
        Ok(json.map(|j| serde_json::from_str(&j)).transpose()?)
    }

    /// Readings since `from`, oldest first, for the account now logged in on that VM.
    pub fn history(&self, vm: u32, from: i64) -> Result<Vec<Point>> {
        let Some(now) = self.latest(vm)? else { return Ok(vec![]) };
        let db = self.db.lock().unwrap();
        let mut q = db.prepare(
            "SELECT state FROM readings WHERE vm = ?1 AND uid = ?2 AND captured_at >= ?3 ORDER BY captured_at",
        )?;
        let rows = q.query_map(params![vm, now.uid, from], |r| r.get::<_, String>(0))?;
        let mut out = Vec::new();
        for json in rows {
            let s: FarmState = serde_json::from_str(&json?)?;
            out.push(Point {
                at: s.captured_at,
                power: s.power,
                zent: s.resources.zent,
                wood: s.resources.wood,
                electricity: s.resources.electricity,
            });
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_history_per_account() {
        let st = Store::init(Connection::open_in_memory().unwrap()).unwrap();
        assert!(st.latest(2).unwrap().is_none());
        for (at, uid, power) in [(1, "old", 5), (2, "a", 10), (3, "a", 20)] {
            let s = FarmState { captured_at: at, uid: uid.into(), power: Some(power), ..Default::default() };
            st.save(2, &s).unwrap();
        }
        assert_eq!(st.latest(2).unwrap().unwrap().power, Some(20));
        let h: Vec<_> = st.history(2, 0).unwrap().iter().map(|p| p.power.unwrap()).collect();
        assert_eq!(h, [10, 20], "another account's readings are left out");
        assert!(st.latest(3).unwrap().is_none());
    }
}

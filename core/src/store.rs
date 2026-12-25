//! History of farm states in SQLite. Holds no login data, chat or mail.

use crate::actions;
use crate::tasks::Task;
use crate::profile::Resource;
use crate::schedule::{Last, Outcome};
use crate::state::FarmState;
use anyhow::Result;
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use std::collections::BTreeMap;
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
    pub food: Option<i64>,
    pub wood: Option<i64>,
    pub electricity: Option<i64>,
    pub steel: Option<i64>,
    pub hq_level: Option<i64>,
    pub speed_up_hours: Option<i64>,
}

/// One line of the action log.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Entry {
    pub vm: u32,
    pub at: i64,
    pub task: Task,
    pub outcome: actions::Outcome,
    pub text: String,
    pub spent: BTreeMap<Resource, i64>,
    /// Screenshot of a failure.
    pub picture: Option<String>,
}

fn word<T: Serialize>(v: &T) -> Result<String> {
    Ok(serde_json::to_string(v)?)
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
             ) WITHOUT ROWID;
             CREATE TABLE IF NOT EXISTS attempts (vm INTEGER PRIMARY KEY, at INTEGER NOT NULL, outcome TEXT NOT NULL, message TEXT);
             CREATE TABLE IF NOT EXISTS actions (
                 vm INTEGER NOT NULL, at INTEGER NOT NULL, task TEXT NOT NULL, outcome TEXT NOT NULL, text TEXT NOT NULL,
                 spent TEXT NOT NULL, picture TEXT);
             CREATE INDEX IF NOT EXISTS actions_by_vm ON actions (vm, at);
             CREATE TABLE IF NOT EXISTS notes (name TEXT PRIMARY KEY, value TEXT NOT NULL) WITHOUT ROWID;",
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

    /// Remembers how the last check of a farm ended, so a restart of the app doesn't repeat it at once.
    pub fn save_attempt(&self, vm: u32, last: Last, message: Option<&str>) -> Result<()> {
        self.db.lock().unwrap().execute(
            "INSERT OR REPLACE INTO attempts VALUES (?1, ?2, ?3, ?4)",
            params![vm, last.at, serde_json::to_string(&last.outcome)?, message],
        )?;
        Ok(())
    }

    /// How the last check ended, and what it said if it did not work.
    pub fn attempt(&self, vm: u32) -> Result<Option<(Last, Option<String>)>> {
        let db = self.db.lock().unwrap();
        let row: Option<(i64, String, Option<String>)> = db
            .query_row("SELECT at, outcome, message FROM attempts WHERE vm = ?1", [vm], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .optional()?;
        row.map(|(at, o, message)| Ok((Last { at, outcome: serde_json::from_str::<Outcome>(&o)? }, message))).transpose()
    }

    pub fn log(&self, e: &Entry) -> Result<()> {
        self.db.lock().unwrap().execute(
            "INSERT INTO actions VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![e.vm, e.at, word(&e.task)?, word(&e.outcome)?, e.text, word(&e.spent)?, e.picture],
        )?;
        Ok(())
    }

    /// The newest `n` entries of the action log, newest first.
    pub fn actions(&self, vm: u32, n: u32) -> Result<Vec<Entry>> {
        let db = self.db.lock().unwrap();
        let mut q = db.prepare(
            "SELECT at, task, outcome, text, spent, picture FROM actions WHERE vm = ?1 ORDER BY at DESC, rowid DESC LIMIT ?2",
        )?;
        let rows = q.query_map(params![vm, n], |r| {
            Ok((r.get(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get(3)?, r.get::<_, String>(4)?, r.get(5)?))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (at, task, outcome, text, spent, picture) = row?;
            // A task from another version of the app may be unknown here.
            let Ok(task) = serde_json::from_str(&task) else { continue };
            let (outcome, spent) = (serde_json::from_str(&outcome)?, serde_json::from_str(&spent)?);
            out.push(Entry { vm, at, task, outcome, text, spent, picture });
        }
        Ok(out)
    }

    /// When a task last worked (or found nothing to do), and how often it worked since `day`.
    pub fn last_done(&self, vm: u32, task: Task, day: i64) -> Result<(Option<i64>, i64)> {
        Ok(self.db.lock().unwrap().query_row(
            "SELECT MAX(at), COALESCE(SUM(at >= ?3 AND outcome = '\"done\"'), 0) FROM actions
             WHERE vm = ?1 AND task = ?2 AND outcome IN ('\"done\"', '\"nothing\"')",
            params![vm, word(&task)?, day],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?)
    }

    pub fn spent_since(&self, vm: u32, from: i64) -> Result<BTreeMap<Resource, i64>> {
        let db = self.db.lock().unwrap();
        let mut q = db.prepare("SELECT spent FROM actions WHERE vm = ?1 AND at >= ?2")?;
        let mut sum = BTreeMap::new();
        for json in q.query_map(params![vm, from], |r| r.get::<_, String>(0))? {
            for (r, n) in serde_json::from_str::<BTreeMap<Resource, i64>>(&json?)? {
                *sum.entry(r).or_default() += n;
            }
        }
        Ok(sum)
    }

    /// Why nothing may be done on this farm until the user says so.
    pub fn stopped(&self, vm: u32) -> Result<Option<String>> {
        Ok(self.note::<Option<String>>(&format!("stopped {vm}"))?.flatten())
    }

    pub fn stop(&self, vm: u32, why: Option<&str>) -> Result<()> {
        self.save_note(&format!("stopped {vm}"), &why)
    }

    pub fn save_note<T: Serialize>(&self, name: &str, value: &T) -> Result<()> {
        let json = serde_json::to_string(value)?;
        self.db.lock().unwrap().execute("INSERT OR REPLACE INTO notes VALUES (?1, ?2)", params![name, json])?;
        Ok(())
    }

    pub fn note<T: serde::de::DeserializeOwned>(&self, name: &str) -> Result<Option<T>> {
        let db = self.db.lock().unwrap();
        let json: Option<String> = db.query_row("SELECT value FROM notes WHERE name = ?1", [name], |r| r.get(0)).optional()?;
        Ok(json.map(|j| serde_json::from_str(&j)).transpose()?)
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

    /// What the other farms have together, by their latest readings.
    pub fn held_elsewhere(&self, vm: u32) -> Result<BTreeMap<Resource, i64>> {
        let vms: Vec<u32> = {
            let db = self.db.lock().unwrap();
            let mut q = db.prepare("SELECT DISTINCT vm FROM readings WHERE vm != ?1")?;
            let rows = q.query_map([vm], |r| r.get(0))?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        let mut sum = BTreeMap::new();
        for other in vms {
            let Some(state) = self.latest(other)? else { continue };
            for r in Resource::ALL {
                *sum.entry(r).or_default() += crate::actions::held(&state, r).unwrap_or(0);
            }
        }
        Ok(sum)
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
                food: s.resources.food,
                wood: s.resources.wood,
                electricity: s.resources.electricity,
                steel: s.resources.steel,
                hq_level: s.hq_level,
                speed_up_hours: s.items.as_ref().map(crate::items::speed_up_hours),
            });
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_actions_and_spending() {
        use actions::Outcome::*;
        let st = Store::init(Connection::open_in_memory().unwrap()).unwrap();
        let entry = |at, outcome, wood| Entry {
            vm: 2, at, task: Task::Help, outcome, text: "x".into(), spent: [(Resource::Wood, wood)].into(), picture: None,
        };
        assert_eq!(st.last_done(2, Task::Help, 0).unwrap(), (None, 0));
        for e in [entry(1, Done, 5), entry(10, Done, 7), entry(11, Nothing, 0), entry(12, Failed, 1), entry(13, Ready, 0)] {
            st.log(&e).unwrap();
        }
        assert_eq!(st.last_done(2, Task::Help, 10).unwrap(), (Some(11), 1), "failing or rehearsing is not doing");
        assert_eq!(st.spent_since(2, 10).unwrap()[&Resource::Wood], 8);
        assert_eq!(st.actions(2, 2).unwrap(), [entry(13, Ready, 0), entry(12, Failed, 1)]);
        assert_eq!(st.stopped(2).unwrap(), None);
        st.stop(2, Some("why")).unwrap();
        assert_eq!(st.stopped(2).unwrap().as_deref(), Some("why"));
        st.stop(2, None).unwrap();
        assert_eq!(st.stopped(2).unwrap(), None);
    }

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
        let last = Last { at: 5, outcome: Outcome::Maintenance };
        st.save_attempt(2, last, Some("closed")).unwrap();
        assert_eq!(st.attempt(2).unwrap(), Some((last, Some("closed".into()))));
    }
}

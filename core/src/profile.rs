//! What the app may do on a farm by itself. Options are set once in a profile; a farm can differ in single points.

use crate::tasks::Task;
use crate::schedule::{game_minutes, minutes};
use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    /// Only read the farm.
    #[default]
    Watch,
    /// Open the screens and find the buttons, but don't press them.
    Rehearse,
    Act,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Resource {
    Zent,
    Food,
    Wood,
    Electricity,
    Steel,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TaskOptions {
    pub on: bool,
    /// Not again within this many minutes; 0 = at every check.
    pub every_mins: u32,
    /// Only between these game times ("HH:MM"); the same time twice = always.
    pub from: String,
    pub to: String,
    /// Higher goes first.
    pub priority: u8,
    /// At most this many times per game day; 0 = no limit.
    pub per_day: u32,
    /// The task's own options, by the keys in [`Task::choices`]. Missing ones have their usual value.
    pub own: BTreeMap<String, String>,
}

impl Default for TaskOptions {
    fn default() -> Self {
        Self { on: false, every_mins: 0, from: "00:00".into(), to: "00:00".into(), priority: 5, per_day: 0, own: BTreeMap::new() }
    }
}

impl TaskOptions {
    pub fn in_window(&self, now: i64) -> bool {
        let (Some(from), Some(to)) = (minutes(&self.from), minutes(&self.to)) else { return false };
        let t = game_minutes(now);
        match from.cmp(&to) {
            std::cmp::Ordering::Equal => true,
            std::cmp::Ordering::Less => (from..to).contains(&t),
            std::cmp::Ordering::Greater => t >= from || t < to,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Limit {
    /// Never go below this.
    pub keep: i64,
    /// Spend at most this per game day; `None` = no limit.
    pub per_day: Option<i64>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Profile {
    pub name: String,
    pub mode: Mode,
    pub tasks: BTreeMap<Task, TaskOptions>,
    pub limits: BTreeMap<Resource, Limit>,
}

/// Where a farm differs from its profile.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FarmOptions {
    pub profile: String,
    pub mode: Option<Mode>,
    pub tasks: BTreeMap<Task, TaskOptions>,
    pub limits: BTreeMap<Resource, Limit>,
}

pub const WATCH_ONLY: &str = "Watch only";

impl Profile {
    pub fn with(&self, farm: &FarmOptions) -> Profile {
        let mut p = self.clone();
        p.mode = farm.mode.unwrap_or(p.mode);
        p.tasks.extend(farm.tasks.clone());
        p.limits.extend(farm.limits.clone());
        p
    }

    /// Tasks switched on, most important first.
    pub fn plan(&self) -> Vec<(Task, &TaskOptions)> {
        let mut v: Vec<_> = self.tasks.iter().filter(|(_, o)| o.on).map(|(t, o)| (*t, o)).collect();
        v.sort_by_key(|(_, o)| std::cmp::Reverse(o.priority));
        v
    }

    pub fn check(&self) -> Result<()> {
        if self.name.trim().is_empty() {
            bail!("A profile needs a name.");
        }
        check_parts(&self.tasks, &self.limits)
    }
}

impl FarmOptions {
    pub fn check(&self) -> Result<()> {
        check_parts(&self.tasks, &self.limits)
    }
}

fn check_parts(tasks: &BTreeMap<Task, TaskOptions>, limits: &BTreeMap<Resource, Limit>) -> Result<()> {
    if let Some(t) = tasks.values().flat_map(|o| [&o.from, &o.to]).find(|t| minutes(t).is_none()) {
        bail!("\"{t}\" is not a time. Use hours and minutes, like 21:30.");
    }
    if limits.values().any(|l| l.keep < 0 || l.per_day.is_some_and(|n| n < 0)) {
        bail!("Amounts can't be negative.");
    }
    Ok(())
}

/// The profiles a new installation starts with. None of them acts until its mode is changed.
pub fn defaults() -> Vec<Profile> {
    let make = |name: &str, mode, on: &[Task]| Profile {
        name: name.into(),
        mode,
        tasks: Task::ALL.iter().map(|t| (*t, TaskOptions { on: on.contains(t), ..t.usual() })).collect(),
        limits: BTreeMap::new(),
    };
    let pure: Vec<Task> = Task::ALL.iter().copied().filter(|t| t.fits_pure_farm()).collect();
    vec![
        make(WATCH_ONLY, Mode::Watch, &[]),
        make("Pure farm", Mode::Rehearse, &pure),
        make("Growing farm", Mode::Rehearse, &Task::ALL),
        make("Duel feeder", Mode::Rehearse, &Task::ALL),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_farm_differs_only_where_it_says_so() {
        let mut p = defaults().remove(1);
        p.limits.insert(Resource::Wood, Limit { keep: 5, per_day: None });
        p.limits.insert(Resource::Food, Limit { keep: 7, per_day: None });
        let off = TaskOptions::default();
        let farm = FarmOptions {
            mode: Some(Mode::Act),
            tasks: [(Task::Help, off)].into(),
            limits: [(Resource::Wood, Limit { keep: 1, per_day: Some(2) })].into(),
            ..Default::default()
        };
        let e = p.with(&farm);
        assert_eq!((e.mode, e.limits[&Resource::Wood].keep, e.limits[&Resource::Food].keep), (Mode::Act, 1, 7));
        assert!(!e.plan().iter().any(|(t, _)| *t == Task::Help));
        assert_eq!(e.plan().len() + 1, p.plan().len());
    }

    #[test]
    fn nothing_acts_until_told_to() {
        assert!(defaults().iter().all(|p| p.mode != Mode::Act && p.check().is_ok()));
        assert!(defaults()[0].plan().is_empty() && defaults()[0].name == WATCH_ONLY);
    }

    #[test]
    fn windows_are_game_time() {
        let two_utc = 1_798_077_600_000; // midnight in the game
        let o = TaskOptions { from: "23:00".into(), to: "01:00".into(), ..Default::default() };
        assert!(o.in_window(two_utc) && !o.in_window(two_utc + 2 * 3_600_000));
        assert!(TaskOptions::default().in_window(two_utc));
    }
}

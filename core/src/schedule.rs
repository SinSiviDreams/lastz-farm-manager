//! When to check farms without being asked.
//!
//! Times of day are game time ("Apocalypse Time", UTC-2), so they follow the daily reset through summer and winter time.
//! Quiet hours are local time, because they are about the user.

use chrono::{Local, NaiveTime, TimeZone, Timelike, Utc};
use serde::{Deserialize, Serialize};

const MIN: i64 = 60_000;
const DAY: i64 = 24 * 60 * MIN;
/// Midnight in the game is 02:00 UTC.
const GAME_OFFSET: i64 = 2 * 60 * MIN;
/// How soon to try again after a check that did not work or found the farm being played.
const RETRY: i64 = 60 * MIN;
const RETRY_MAINTENANCE: i64 = 30 * MIN;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Schedule {
    pub on: bool,
    /// Check again this many hours after the last check; 0 = only at `game_times`.
    pub every_hours: u32,
    /// "HH:MM", game time.
    pub game_times: Vec<String>,
    /// No scheduled checks and no alerts between these local times. Off when both are the same.
    pub quiet_from: String,
    pub quiet_to: String,
}

impl Default for Schedule {
    fn default() -> Self {
        Self { on: false, every_hours: 6, game_times: vec!["00:10".into()], quiet_from: "00:00".into(), quiet_to: "00:00".into() }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Outcome {
    Ok,
    Failed,
    /// Somebody was playing.
    Inuse,
    Maintenance,
}

/// How the last check of a farm ended.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Last {
    pub at: i64,
    pub outcome: Outcome,
}

/// Minutes after midnight.
pub fn minutes(s: &str) -> Option<i64> {
    let t = NaiveTime::parse_from_str(s.trim(), "%H:%M").ok()?;
    Some((t.hour() * 60 + t.minute()) as i64)
}

pub fn valid_time(s: &str) -> bool {
    minutes(s).is_some()
}

impl Schedule {
    /// When a farm is due, or `None` if nothing is scheduled. May be in the past.
    pub fn next(&self, last: Option<Last>) -> Option<i64> {
        // Maintenance ends by itself, so a check that ran into it is repeated even without a schedule.
        if let Some(last) = last.filter(|l| l.outcome == Outcome::Maintenance) {
            return Some(self.after_quiet(last.at + RETRY_MAINTENANCE));
        }
        if !self.on {
            return None;
        }
        let Some(last) = last else { return Some(0) };
        let mut times: Vec<i64> = self.game_times.iter().filter_map(|t| next_game_time(minutes(t)?, last.at)).collect();
        if self.every_hours > 0 {
            times.push(last.at + self.every_hours as i64 * 60 * MIN);
        }
        let next = times.into_iter().min()?;
        let next = if last.outcome == Outcome::Ok { next } else { next.min(last.at + RETRY) };
        Some(self.after_quiet(next))
    }

    pub fn quiet(&self, now: i64) -> bool {
        self.after_quiet(now) != now
    }

    /// `t`, or the end of the quiet hours if `t` falls inside them.
    fn after_quiet(&self, t: i64) -> i64 {
        let (Some(from), Some(to)) = (minutes(&self.quiet_from), minutes(&self.quiet_to)) else { return t };
        let Some(local) = Local.timestamp_millis_opt(t).single() else { return t };
        let now = (local.hour() * 60 + local.minute()) as i64;
        let inside = if from <= to { (from..to).contains(&now) } else { now >= from || now < to };
        if !inside {
            return t;
        }
        t - t.rem_euclid(MIN) + (to - now).rem_euclid(24 * 60) * MIN
    }
}

/// Minutes after midnight on the game's clock.
pub fn game_minutes(t: i64) -> i64 {
    (t - GAME_OFFSET).rem_euclid(DAY) / MIN
}

/// "21:30"
pub fn game_clock(t: i64) -> String {
    let m = game_minutes(t);
    format!("{:02}:{:02}", m / 60, m % 60)
}

/// Day of the week in the game, Monday = 0.
pub fn weekday(t: i64) -> i64 {
    ((t - GAME_OFFSET).div_euclid(DAY) + 3).rem_euclid(7) // day 0 was a Thursday
}

pub fn next_reset(now: i64) -> i64 {
    now - (now - GAME_OFFSET).rem_euclid(DAY) + DAY
}

/// The first moment after `after` at which the game's clock shows `min`.
fn next_game_time(min: i64, after: i64) -> Option<i64> {
    let midnight = after - (after - GAME_OFFSET).rem_euclid(DAY);
    let t = midnight + min * MIN;
    Utc.timestamp_millis_opt(t).single()?;
    Some(if t > after { t } else { t + DAY })
}

#[cfg(test)]
mod tests {
    use super::*;

    const H: i64 = 60 * MIN;
    /// 24 December 2026, 02:00 UTC: a daily reset.
    const RESET: i64 = 1_798_077_600_000;

    fn at(h: i64, ok: bool) -> Option<Last> {
        Some(Last { at: RESET + h * H, outcome: if ok { Outcome::Ok } else { Outcome::Failed } })
    }

    #[test]
    fn interval_and_game_times() {
        let mut s = Schedule { on: true, every_hours: 6, game_times: vec!["00:00".into(), "08:00".into()], ..Default::default() };
        assert_eq!(s.next(None), Some(0), "never checked: now");
        assert_eq!(s.next(at(0, true)), Some(RESET + 6 * H), "the reset itself has passed");
        assert_eq!(s.next(at(5, true)), Some(RESET + 8 * H), "08:00 comes before 6 hours later");
        s.every_hours = 0;
        assert_eq!(s.next(at(9, true)), Some(RESET + 24 * H));
        s.game_times.clear();
        assert_eq!(s.next(at(9, true)), None, "nothing chosen");
        s.on = false;
        assert_eq!(s.next(None), None);
    }

    #[test]
    fn weekdays_change_at_the_reset() {
        assert_eq!((weekday(RESET - 1), weekday(RESET), weekday(RESET + 24 * H)), (2, 3, 4));
    }

    #[test]
    fn failures_are_retried_sooner() {
        let s = Schedule { on: true, game_times: vec![], ..Default::default() };
        assert_eq!(s.next(at(0, false)), Some(RESET + H));
        assert_eq!(s.next(at(0, true)), Some(RESET + 6 * H));
        let last = Some(Last { at: RESET, outcome: Outcome::Maintenance });
        assert_eq!(Schedule { on: false, ..s }.next(last), Some(RESET + H / 2), "even without a schedule");
    }

    #[test]
    fn quiet_hours_move_a_check_to_their_end() {
        let local = |h: u32, m: u32| Local.with_ymd_and_hms(2026, 12, 24, h, m, 0).unwrap().timestamp_millis();
        let s = Schedule { quiet_from: "23:00".into(), quiet_to: "07:30".into(), ..Default::default() };
        assert!(s.quiet(local(23, 0)) && s.quiet(local(3, 0)) && !s.quiet(local(7, 30)) && !s.quiet(local(22, 59)));
        assert_eq!(s.after_quiet(local(3, 0)), local(7, 30));
        assert_eq!(s.after_quiet(local(23, 30)), local(7, 30) + DAY);
        assert!(!Schedule::default().quiet(local(0, 0)), "same start and end: off");
    }
}

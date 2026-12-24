//! Turns a farm's state into "this is being wasted" lines, most valuable first.

use crate::settings::Settings;
use crate::state::{FarmState, TRUCKS_PER_DAY};
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    /// Something is standing still or being lost right now.
    Waste,
    /// Free or available work that expires with the daily reset.
    Today,
    /// Worth knowing.
    Note,
}

#[derive(Debug, Clone, Serialize)]
pub struct Advice {
    pub level: Level,
    pub text: String,
    /// When the waste began, if the game told us.
    pub since: Option<i64>,
}

pub fn advise(s: &FarmState, cfg: &Settings, now: i64) -> Vec<Advice> {
    let mut out = Vec::new();
    let mut add = |level, text: String, since| out.push(Advice { level, text, since });

    let ready: Vec<_> = s.training.iter().filter(|t| t.done_at.is_some_and(|d| d <= now)).collect();
    if !ready.is_empty() {
        let troops: i64 = ready.iter().map(|t| t.troops).sum();
        let since = ready.iter().filter_map(|t| t.done_at).min();
        add(Level::Waste, format!("{troops} trained troops to collect; {}", stopped(ready.len(), "troop queue")), since);
    }
    let empty = s.training.iter().filter(|t| t.done_at.is_none()).count();
    if empty > 0 {
        add(Level::Waste, format!("{} not training", count(empty, "troop queue")), None);
    }
    for (slots, what) in [(&s.builders, "builder"), (&s.labs, "lab"), (&s.marches, "march")] {
        if let Some(n) = slots.as_ref().map(|x| x.idle(now)).filter(|&n| n > 0) {
            add(Level::Waste, format!("{} idle", count(n, what)), None);
        }
    }
    if let Some(d) = s.donations.as_ref().filter(|d| d.max > 0) {
        let full_at = s.captured_at + (d.max - d.available).max(0) * d.refill_ms;
        if full_at <= now {
            let since = (d.available < d.max).then_some(full_at);
            add(Level::Waste, format!("Alliance donations full ({0}/{0}), so no more build up", d.max), since);
        } else if d.available > 0 {
            add(Level::Note, format!("{} alliance donations available", d.available), None);
        }
    }
    if let Some(n) = s.wounded.filter(|&n| n > 0) {
        add(Level::Waste, format!("{n} wounded troops to heal"), None);
    }

    // Daily counters are only true until the reset after the reading.
    if s.reset_at.is_none_or(|r| now < r) {
        for (used, what) in [(s.trucks_sent, "to send"), (s.trucks_plundered, "to plunder")] {
            if let Some(left) = used.map(|u| TRUCKS_PER_DAY - u).filter(|&l| l > 0) {
                add(Level::Today, format!("{} {what} today", count(left as usize, "truck")), None);
            }
        }
        if let Some(n) = s.bounties.as_ref().map(|b| b.waiting).filter(|&n| n > 0) {
            add(Level::Today, format!("{} not started", count(n, "bounty mission")), None);
        }
    }
    if let Some(b) = &s.bounties {
        let done: Vec<_> = b.sent.iter().filter(|&&t| t > 0 && t <= now).copied().collect();
        if !done.is_empty() {
            add(Level::Today, format!("{} to collect", count(done.len(), "bounty reward")), done.iter().min().copied());
        }
    }
    if let Some(r) = &s.radar {
        if r.finished > 0 {
            add(Level::Today, format!("{} to claim", count(r.finished, "radar chest")), None);
        }
        if r.open > 0 {
            add(Level::Today, format!("{} to do", count(r.open, "radar event")), None);
        }
    }

    let held: i64 = [s.resources.zent, s.resources.wood, s.resources.electricity].into_iter().flatten().sum();
    if s.shield_until.is_some_and(|t| t <= now) && held > cfg.exposed_above {
        add(Level::Note, "No shield while holding a lot of resources (part of it is protected by the warehouse)".into(), None);
    }
    out.sort_by_key(|a| a.level);
    out
}

fn count(n: usize, what: &str) -> String {
    match (n, what) {
        (1, _) => format!("1 {what}"),
        (_, "march") => format!("{n} marches"),
        _ => format!("{n} {what}s"),
    }
}

fn stopped(n: usize, what: &str) -> String {
    format!("{} stopped", count(n, what))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::*;

    const NOW: i64 = 1_800_000_000_000;

    fn texts(s: &FarmState, now: i64) -> Vec<String> {
        advise(s, &Settings::default(), now).into_iter().map(|a| a.text).collect()
    }

    #[test]
    fn unknown_values_give_no_advice() {
        assert!(texts(&FarmState::default(), NOW).is_empty());
    }

    #[test]
    fn time_passing_changes_the_advice() {
        let s = FarmState {
            captured_at: NOW,
            reset_at: Some(NOW + 100),
            trucks_sent: Some(1),
            training: vec![Training { done_at: Some(NOW + 50), troops: 145 }],
            builders: Some(Slots { total: 1, busy_until: vec![NOW + 60] }),
            donations: Some(Donations { available: 18, max: 20, refill_ms: 30 }),
            ..Default::default()
        };
        assert_eq!(texts(&s, NOW), ["3 trucks to send today", "18 alliance donations available"]);
        assert_eq!(
            texts(&s, NOW + 60),
            [
                "145 trained troops to collect; 1 troop queue stopped",
                "1 builder idle",
                "Alliance donations full (20/20), so no more build up",
                "3 trucks to send today",
            ]
        );
        assert!(!texts(&s, NOW + 100).iter().any(|t| t.contains("today")), "counters reset at the daily reset");
    }

    #[test]
    fn exposure_needs_a_known_shield_time() {
        let mut s = FarmState { captured_at: NOW, ..Default::default() };
        s.resources.wood = Some(60_000_000);
        assert!(texts(&s, NOW).is_empty());
        s.shield_until = Some(NOW - 1);
        assert_eq!(texts(&s, NOW).len(), 1);
        s.shield_until = Some(NOW + 1);
        assert!(texts(&s, NOW).is_empty());
    }
}

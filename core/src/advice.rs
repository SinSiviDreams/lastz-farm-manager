//! Turns a farm's state into "this is being wasted" lines, most valuable first.

use crate::settings::Settings;
use crate::state::{FarmState, TRUCKS_PER_DAY};
use serde::{Deserialize, Serialize};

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

/// What a line is about, so the user can choose which ones are worth an alert.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Troops,
    Builders,
    Labs,
    Marches,
    Donations,
    Wounded,
    Trucks,
    Bounties,
    Radar,
    /// The shield is about to end.
    Shield,
    /// No shield while holding a lot.
    Exposed,
    /// The farm could not be checked.
    Failed,
}

#[derive(Debug, Clone, Serialize)]
pub struct Advice {
    pub kind: Kind,
    pub level: Level,
    pub text: String,
    /// When the waste began, if the game told us.
    pub since: Option<i64>,
}

const HOUR: i64 = 3_600_000;
const DAYS: i64 = 48 * HOUR;
const SHIELD_WARNING: i64 = 3 * HOUR;

fn duration(ms: i64) -> String {
    match ms {
        ..HOUR => format!("{} min", ms / 60_000),
        DAYS.. => format!("{} days {} h", ms / (24 * HOUR), ms / HOUR % 24),
        _ => format!("{} h {} min", ms / HOUR, ms % HOUR / 60_000),
    }
}

fn millions(n: i64) -> String {
    format!("{:.1}M", n as f64 / 1e6)
}

/// What an attacker could take if the farm has no troops left to defend it, before any limit on what can be carried.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, serde::Deserialize)]
pub struct Lootable {
    pub zent: i64,
    pub food: i64,
    pub wood: i64,
    pub electricity: i64,
}

impl Lootable {
    pub fn total(&self) -> i64 {
        self.zent + self.food + self.wood + self.electricity
    }
}

pub fn lootable(s: &FarmState) -> Lootable {
    let above = |held: Option<i64>| (held.unwrap_or(0) - s.protected.unwrap_or(0)).max(0);
    let r = &s.resources;
    Lootable { zent: r.zent.unwrap_or(0), food: above(r.food), wood: above(r.wood), electricity: above(r.electricity) }
}

pub fn advise(s: &FarmState, cfg: &Settings, now: i64) -> Vec<Advice> {
    let mut out = Vec::new();
    let mut add = |kind, level, text: String, since| out.push(Advice { kind, level, text, since });

    let full = s.units.as_ref().filter(|u| u.full());
    if let Some(u) = full {
        let text = format!("Unit cap reached ({}/{}), so no troops can be trained until the Military Center is upgraded", u.total, u.cap);
        add(Kind::Troops, Level::Note, text, None);
    }
    let ready: Vec<_> = s.training.iter().filter(|t| t.done_at.is_some_and(|d| d <= now)).collect();
    if !ready.is_empty() {
        let troops: i64 = ready.iter().map(|t| t.troops).sum();
        let since = ready.iter().filter_map(|t| t.done_at).min();
        // At the cap the queue couldn't be started again anyway.
        let queues = if full.is_some() { String::new() } else { format!("; {}", stopped(ready.len(), "troop queue")) };
        add(Kind::Troops, Level::Waste, format!("{troops} trained troops to collect{queues}"), since);
    }
    let empty = s.training.iter().filter(|t| t.done_at.is_none()).count();
    if empty > 0 && full.is_none() {
        add(Kind::Troops, Level::Waste, format!("{} not training", count(empty, "troop queue")), None);
    }
    for (kind, slots, what) in
        [(Kind::Builders, &s.builders, "builder"), (Kind::Labs, &s.labs, "lab"), (Kind::Marches, &s.marches, "march")]
    {
        if let Some(n) = slots.as_ref().map(|x| x.idle(now)).filter(|&n| n > 0) {
            add(kind, Level::Waste, format!("{} idle", count(n, what)), None);
        }
    }
    if let Some(back) = s.marches.as_ref().and_then(|m| m.busy_until.iter().filter(|&&t| t > now).min()) {
        add(Kind::Marches, Level::Note, format!("Next march back in {}", duration(back - now)), None);
    }
    if let Some(d) = s.donations.as_ref().filter(|d| d.max > 0) {
        let full_at = s.captured_at + (d.max - d.available).max(0) * d.refill_ms;
        if full_at <= now {
            let since = (d.available < d.max).then_some(full_at);
            add(Kind::Donations, Level::Waste, format!("Alliance donations full ({0}/{0}), so no more build up", d.max), since);
        } else if d.available > 0 {
            add(Kind::Donations, Level::Note, format!("{} alliance donations available", d.available), None);
        }
    }
    // The hospital heals one batch at a time: while it is busy, the rest can only wait.
    match (&s.healing, s.wounded.filter(|&n| n > 0)) {
        (Some(h), waiting) if h.done_at > now => {
            let more = waiting.map(|n| format!(", {n} more waiting")).unwrap_or_default();
            add(Kind::Wounded, Level::Note, format!("{} troops healing for another {}{more}", h.troops, duration(h.done_at - now)), None);
        }
        (Some(h), _) => add(Kind::Wounded, Level::Waste, format!("{} healed troops to collect", h.troops), Some(h.done_at)),
        (None, Some(n)) => add(Kind::Wounded, Level::Waste, format!("{n} wounded troops to heal"), None),
        (None, None) => {}
    }

    // Daily counters are only true until the reset after the reading.
    if s.reset_at.is_none_or(|r| now < r) {
        for (used, what) in [(s.trucks_sent, "to send"), (s.trucks_plundered, "to plunder")] {
            if let Some(left) = used.map(|u| TRUCKS_PER_DAY - u).filter(|&l| l > 0) {
                add(Kind::Trucks, Level::Today, format!("{} {what} today", count(left as usize, "truck")), None);
            }
        }
        if let Some(n) = s.bounties.as_ref().map(|b| b.waiting).filter(|&n| n > 0) {
            add(Kind::Bounties, Level::Today, format!("{} not started", count(n, "bounty mission")), None);
        }
    }
    if let Some(b) = &s.bounties {
        let done: Vec<_> = b.sent.iter().filter(|&&t| t > 0 && t <= now).copied().collect();
        if !done.is_empty() {
            add(Kind::Bounties, Level::Today, format!("{} to collect", count(done.len(), "bounty reward")), done.iter().min().copied());
        }
    }
    if let Some(r) = &s.radar {
        if r.finished > 0 {
            add(Kind::Radar, Level::Today, format!("{} to claim", count(r.finished, "radar chest")), None);
        }
        if r.open > 0 {
            add(Kind::Radar, Level::Today, format!("{} to do", count(r.open, "radar event")), None);
        }
    }

    let exposed = lootable(s).total();
    if s.shield_until.is_some_and(|t| t <= now) && exposed > cfg.exposed_above {
        add(Kind::Exposed, Level::Note, format!("No shield, and {} resources that can be plundered", millions(exposed)), None);
    }
    if let Some(left) = s.shield_until.map(|t| t - now).filter(|l| (1..=SHIELD_WARNING).contains(l)) {
        add(Kind::Shield, Level::Note, format!("Shield ends in {}", duration(left)), None);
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
    fn a_busy_hospital_is_not_waste() {
        let mut s = FarmState { captured_at: NOW, wounded: Some(5), ..Default::default() };
        assert_eq!(texts(&s, NOW), ["5 wounded troops to heal"]);
        s.healing = Some(Healing { troops: 70, done_at: NOW + 73 * HOUR });
        assert_eq!(texts(&s, NOW), ["70 troops healing for another 3 days 1 h, 5 more waiting"]);
        assert_eq!(texts(&s, NOW + 73 * HOUR), ["70 healed troops to collect"]);
    }

    #[test]
    fn exposure_needs_a_known_shield_time() {
        let mut s = FarmState { captured_at: NOW, ..Default::default() };
        s.resources.wood = Some(60_000_000);
        s.protected = Some(9_000_000);
        assert!(texts(&s, NOW).is_empty());
        s.shield_until = Some(NOW - 1);
        assert_eq!(texts(&s, NOW), ["No shield, and 51.0M resources that can be plundered"]);
        s.shield_until = Some(NOW + 5 * HOUR);
        assert!(texts(&s, NOW).is_empty());
        assert_eq!(texts(&s, NOW + 3 * HOUR + 60_000), ["Shield ends in 1 h 59 min"]);
    }
}

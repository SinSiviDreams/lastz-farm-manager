//! The weekly events, and when saved items score in two of them at once.
//!
//! Full Preparedness changes its theme every 4 hours, the alliance duel every day. Friday to Sunday were read in the game
//! (25 December 2026); the other days are from lastz.gg, whose plan is the same as the game's on those three days.

use crate::schedule::{next_reset, weekday};
use serde::Serialize;

const HOUR: i64 = 3_600_000;
const DAY: i64 = 24 * HOUR;
const SLOT: i64 = 4 * HOUR;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Theme {
    Vehicle,
    Shelter,
    Science,
    Hero,
    Army,
    /// Friday's duel: speed-ups of all kinds, building, research, training and radar.
    Growth,
    /// Saturday's duel.
    Kills,
    /// No duel on Sunday.
    Rest,
}
use Theme::*;

/// Full Preparedness by weekday, from Monday, and 4-hour slot.
const SLOTS: [[Theme; 6]; 7] = [
    [Shelter, Science, Vehicle, Hero, Army, Vehicle],
    [Science, Hero, Shelter, Army, Vehicle, Shelter],
    [Hero, Army, Science, Vehicle, Shelter, Science],
    [Army, Vehicle, Hero, Shelter, Science, Hero],
    [Vehicle, Shelter, Army, Science, Hero, Army],
    [Science, Vehicle, Hero, Shelter, Army, Hero],
    [Vehicle, Shelter, Army, Science, Hero, Army],
];
const DUEL: [Theme; 7] = [Vehicle, Shelter, Science, Hero, Growth, Kills, Rest];

impl Theme {
    pub fn title(self) -> &'static str {
        match self {
            Vehicle => "Mod Vehicle Boost",
            Shelter => "Shelter Upgrade",
            Science => "Age of Science",
            Hero => "Hero Progression",
            Army => "Army Expansion",
            Growth => "Holistic Growth",
            Kills => "Enemy Buster",
            Rest => "No duel",
        }
    }
}

/// Things worth saving, with the Full Preparedness theme and the duel days on which they score.
const SAVED: [(&str, Theme, &[Theme]); 5] = [
    ("Building speed-ups", Shelter, &[Shelter, Growth]),
    ("Research speed-ups", Science, &[Science, Growth]),
    ("Training speed-ups", Army, &[Growth]),
    ("Wrenches and blueprints", Vehicle, &[Vehicle]),
    ("Hero fragments and recruits", Hero, &[Hero]),
];
/// The same for things that score in the duel only.
const DUEL_ONLY: [(&str, &[Theme]); 3] = [
    ("Radar chests", &[Vehicle, Growth]),
    ("S-rank bounty missions", &[Shelter, Kills]),
    ("Orange trucks", &[Science, Kills]),
];

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Advice {
    pub what: &'static str,
    /// The next time it scores; the first one may have begun already.
    pub from: i64,
    pub to: i64,
    /// Scores in both events at once.
    pub twice: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Plan {
    pub duel: &'static str,
    pub duel_until: i64,
    pub next_duel: &'static str,
    pub slot: &'static str,
    pub slot_until: i64,
    pub next_slot: &'static str,
    pub save: Vec<Advice>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Match {
    /// Scores in Full Preparedness and the duel.
    Both,
    Duel,
    None,
}

/// Where one of the things worth saving scores now.
pub fn matches(what: &str, now: i64) -> Match {
    match SAVED.iter().find(|s| s.0 == what) {
        Some((_, theme, days)) if days.contains(&duel(now)) => if slot(now) == *theme { Match::Both } else { Match::Duel },
        _ => Match::None,
    }
}

/// The present or next time this scores in both events.
pub fn next_match(what: &str, now: i64) -> Option<(i64, i64)> {
    plan(now).save.into_iter().find(|a| a.what == what && a.twice).map(|a| (a.from, a.to))
}

fn day_start(t: i64) -> i64 {
    next_reset(t) - DAY
}

fn slot(t: i64) -> Theme {
    SLOTS[weekday(t) as usize][((t - day_start(t)) / SLOT) as usize]
}

fn duel(t: i64) -> Theme {
    DUEL[weekday(t) as usize]
}

pub fn plan(now: i64) -> Plan {
    let first = day_start(now) + (now - day_start(now)) / SLOT * SLOT;
    let mut save = Vec::new();
    for (what, theme, days) in SAVED {
        let from = (0..42).map(|i| first + i * SLOT).find(|t| slot(*t) == theme && days.contains(&duel(*t)));
        save.extend(from.map(|from| Advice { what, from, to: from + SLOT, twice: true }));
    }
    for (what, days) in DUEL_ONLY {
        let from = (0..7).map(|i| day_start(now) + i * DAY).find(|t| days.contains(&duel(*t)));
        save.extend(from.map(|from| Advice { what, from, to: from + DAY, twice: false }));
    }
    save.sort_by_key(|a| a.from);
    Plan {
        duel: duel(now).title(),
        duel_until: next_reset(now),
        next_duel: duel(next_reset(now)).title(),
        slot: slot(now).title(),
        slot_until: first + SLOT,
        next_slot: slot(first + SLOT).title(),
        save,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Friday, 25 December 2026, 00:00 in the game.
    const FRI: i64 = 1_798_164_000_000;

    #[test]
    fn plans_from_the_present_slot_on() {
        let p = plan(FRI + 5 * HOUR);
        assert_eq!((p.duel, p.slot, p.next_slot), ("Holistic Growth", "Shelter Upgrade", "Army Expansion"));
        assert_eq!((p.slot_until, p.duel_until), (FRI + 8 * HOUR, FRI + DAY));
        let at = |what: &str| p.save.iter().find(|a| a.what.starts_with(what)).map(|a| (a.from - FRI) / HOUR).unwrap();
        assert_eq!((at("Building"), at("Training"), at("Research")), (4, 8, 12), "building: now");
        assert_eq!((at("Radar"), at("Orange"), at("Wrenches")), (0, 24, 3 * 24 + 8));
        assert_eq!(p.save.len(), 8);
    }

    #[test]
    fn knows_when_something_scores() {
        let what = "Building speed-ups";
        assert_eq!(matches(what, FRI + HOUR), Match::Duel);
        assert_eq!(matches(what, FRI + 5 * HOUR), Match::Both);
        assert_eq!(matches(what, FRI + 25 * HOUR), Match::None);
        assert_eq!(next_match(what, FRI + 5 * HOUR), Some((FRI + 4 * HOUR, FRI + 8 * HOUR)));
    }

    #[test]
    fn two_slots_a_day_match_the_duel() {
        for d in 0..4 {
            let t = FRI + (3 + d) * DAY; // from Monday
            assert!([2, 5].iter().all(|s| slot(t + s * SLOT) == duel(t)));
        }
    }
}

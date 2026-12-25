//! Moving resources from the farms to the main account.
//!
//! The game has no way to send them, so the main attacks its farms. That is done by the user, on the main; the app shows
//! what there is to take, gets a farm ready, and measures afterwards what is gone.

use crate::advice::{lootable, Lootable};
use crate::state::FarmState;
use crate::store::Store;
use anyhow::Result;
use serde::{Deserialize, Serialize};

const MIN: i64 = 60_000;
/// For so long after getting ready the farm is left alone, so that nothing else changes what it has.
const HELD: i64 = 120 * MIN;
/// How many harvests are remembered.
const KEPT: usize = 200;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Options {
    /// Tag of the main account's alliance. Members of the same alliance can't attack each other.
    pub alliance: String,
    /// Less than this is not worth an attack.
    pub minimum: i64,
}

impl Default for Options {
    fn default() -> Self {
        Self { alliance: String::new(), minimum: 20_000_000 }
    }
}

/// Why a farm can't, or need not, be harvested now.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "lowercase", tag = "kind", content = "until")]
pub enum Obstacle {
    Alliance,
    Shield(i64),
    Little,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Row {
    pub index: u32,
    pub vm: String,
    pub name: String,
    pub alliance: Option<String>,
    pub server: Option<i64>,
    pub place: Option<(i64, i64)>,
    pub checked_at: i64,
    pub loot: Lootable,
    pub total: i64,
    pub obstacle: Option<Obstacle>,
    /// Marches that are at home would defend the base.
    pub at_home: Option<usize>,
    /// Whether the app may do anything on this farm, or only look.
    pub acts: bool,
    /// Since when it is ready and waiting for the attack.
    pub ready: Option<i64>,
}

/// A farm that was made ready: what there was to take then.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Round {
    pub at: i64,
    pub loot: Lootable,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Harvest {
    pub at: i64,
    pub index: u32,
    pub loot: Lootable,
}

fn round_name(vm: u32) -> String {
    format!("harvest {vm}")
}

/// The round that is under way on this farm, if any.
pub fn round(store: &Store, vm: u32, now: i64) -> Result<Option<Round>> {
    Ok(store.note::<Option<Round>>(&round_name(vm))?.flatten().filter(|r| now - r.at < HELD))
}

pub fn row(index: u32, vm: String, s: &FarmState, o: &Options, acts: bool, round: Option<Round>, now: i64) -> Row {
    let loot = lootable(s);
    let same = s.alliance.as_ref().is_some_and(|a| a.eq_ignore_ascii_case(o.alliance.trim()));
    let obstacle = match s.shield_until {
        _ if same => Some(Obstacle::Alliance),
        Some(t) if t > now => Some(Obstacle::Shield(t)),
        _ if loot.total() < o.minimum => Some(Obstacle::Little),
        _ => None,
    };
    Row {
        index,
        vm,
        name: s.name.clone(),
        alliance: s.alliance.clone(),
        server: s.server,
        place: s.place,
        checked_at: s.captured_at,
        total: loot.total(),
        loot,
        obstacle,
        at_home: s.marches.as_ref().map(|m| m.idle(now)),
        acts,
        ready: round.map(|r| r.at),
    }
}

/// Those waiting for the attack first, then where the most can be taken.
pub fn sort(rows: &mut [Row]) {
    rows.sort_by_key(|r| (r.ready.is_none(), r.obstacle.is_some(), std::cmp::Reverse(r.total)));
}

/// Remembers what there is to take, now that the farm is ready.
pub fn begin(store: &Store, vm: u32, s: &FarmState) -> Result<()> {
    store.save_note(&round_name(vm), &Some(Round { at: s.captured_at, loot: lootable(s) }))
}

/// Compares with what there was, and ends the round. A farm that lost nothing goes on waiting.
pub fn measure(store: &Store, vm: u32, s: &FarmState) -> Result<()> {
    let Some(before) = round(store, vm, s.captured_at)? else { return Ok(()) };
    let loot = taken(before.loot, lootable(s));
    if loot.total() == 0 {
        return Ok(());
    }
    let mut all = harvests(store)?;
    all.push(Harvest { at: s.captured_at, index: vm, loot });
    let old = all.len().saturating_sub(KEPT);
    store.save_note("harvests", &all.split_off(old))?;
    store.save_note(&round_name(vm), &None::<Round>)
}

/// The user gives up on this attack.
pub fn end(store: &Store, vm: u32) -> Result<()> {
    store.save_note(&round_name(vm), &None::<Round>)
}

/// Oldest first.
pub fn harvests(store: &Store) -> Result<Vec<Harvest>> {
    Ok(store.note("harvests")?.unwrap_or_default())
}

fn taken(before: Lootable, after: Lootable) -> Lootable {
    // What marches brought home meanwhile can hide a little of it, never add to it.
    let less = |b: i64, a: i64| (b - a).max(0);
    Lootable {
        zent: less(before.zent, after.zent),
        food: less(before.food, after.food),
        wood: less(before.wood, after.wood),
        electricity: less(before.electricity, after.electricity),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::Resources;

    const NOW: i64 = 1_800_000_000_000;

    fn farm(alliance: &str, zent: i64, wood: i64, shield: i64) -> FarmState {
        FarmState {
            captured_at: NOW,
            alliance: Some(alliance.into()),
            resources: Resources { zent: Some(zent), wood: Some(wood), ..Default::default() },
            protected: Some(5_000_000),
            shield_until: Some(shield),
            ..Default::default()
        }
    }

    #[test]
    fn says_what_is_in_the_way() {
        let o = Options { alliance: "ndr ".into(), ..Default::default() };
        let of = |s: &FarmState| row(1, String::new(), s, &o, true, None, NOW);
        let good = of(&farm("AVD", 30_000_000, 9_000_000, 0));
        assert_eq!((good.total, &good.obstacle), (34_000_000, &None));
        assert_eq!(of(&farm("NDr", 30_000_000, 0, NOW + 5)).obstacle, Some(Obstacle::Alliance));
        assert_eq!(of(&farm("AVD", 30_000_000, 0, NOW + 5)).obstacle, Some(Obstacle::Shield(NOW + 5)));
        assert_eq!(of(&farm("AVD", 1, 0, 0)).obstacle, Some(Obstacle::Little));
        let mut rows = vec![of(&farm("NDr", 90_000_000, 0, 0)), good.clone(), of(&farm("AVD", 80_000_000, 0, 0))];
        rows.push(Row { ready: Some(NOW), ..good });
        sort(&mut rows);
        assert_eq!(rows.iter().map(|r| r.total).collect::<Vec<_>>(), [34_000_000, 80_000_000, 34_000_000, 90_000_000]);
    }

    #[test]
    fn measures_the_loss() {
        let l = |zent, wood| Lootable { zent, wood, ..Default::default() };
        assert_eq!(taken(l(30, 9), l(4, 11)), l(26, 0));
    }
}

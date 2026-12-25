//! Items in the bag that matter to the app, by the game's own item numbers.

use serde::Serialize;
use std::collections::BTreeMap;
use std::ops::RangeInclusive;

pub type Bag = BTreeMap<u32, i64>;

/// Speed-ups, shields, resource packs and fuel. The rest of the bag (hero shards and so on) is not kept.
const KEPT: [RangeInclusive<u32>; 5] =
    [200_200..=200_249, 200_409..=200_413, 210_100..=210_199, 242_119..=242_119, 250_000..=252_007];

pub fn kept(item: u32) -> bool {
    KEPT.iter().any(|r| r.contains(&item))
}

/// The last digit of a speed-up's number says how long it is.
const MINUTES: [i64; 8] = [1, 5, 15, 60, 180, 480, 1440, 7200];
const KINDS: [(u32, &str); 5] =
    [(200_200, "Any"), (200_210, "Building"), (200_220, "Research"), (200_230, "Training"), (200_240, "Healing")];
/// Healing, 1 minute, from a season; its number doesn't follow the pattern.
const SEASON_HEALING: u32 = 200_246;
/// Chests whose contents only show when opened: one random kind of 5 minutes, or one chosen kind of an hour.
const CHESTS: [(u32, i64); 2] = [(252_007, 5), (242_119, 60)];

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SpeedUps {
    pub kind: &'static str,
    /// Of all of them together.
    pub minutes: i64,
    /// (minutes of one, how many), shortest first.
    pub sizes: Vec<(i64, i64)>,
}

pub fn speed_ups(bag: &Bag) -> Vec<SpeedUps> {
    let has = |item: u32| bag.get(&item).copied().unwrap_or(0);
    let row = |kind, sizes: Vec<(i64, i64)>| {
        let sizes: Vec<_> = sizes.into_iter().filter(|s| s.1 > 0).collect();
        SpeedUps { kind, minutes: sizes.iter().map(|(m, n)| m * n).sum(), sizes }
    };
    let mut out: Vec<_> = KINDS
        .iter()
        .map(|&(first, kind)| {
            let count = |i: usize| match first + i as u32 {
                SEASON_HEALING => 0,
                200_240 => has(200_240) + has(SEASON_HEALING),
                item => has(item),
            };
            row(kind, MINUTES.iter().enumerate().map(|(i, &m)| (m, count(i))).collect())
        })
        .collect();
    out.push(row("In chests", CHESTS.iter().map(|&(item, m)| (m, has(item))).collect()));
    out
}

pub fn speed_up_hours(bag: &Bag) -> i64 {
    speed_ups(bag).iter().map(|s| s.minutes).sum::<i64>() / 60
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adds_up_speed_ups() {
        let bag: Bag = [(200_201, 3), (200_203, 2), (200_240, 4), (200_246, 6), (252_007, 12), (200_410, 9)].into();
        let s = speed_ups(&bag);
        assert_eq!((s[0].minutes, s[0].sizes.clone()), (135, vec![(5, 3), (60, 2)]));
        assert_eq!((s[4].kind, s[4].sizes.clone()), ("Healing", vec![(1, 10)]));
        assert_eq!((s[5].minutes, speed_up_hours(&bag)), (60, 3), "a shield is not a speed-up");
        assert!(kept(200_410) && !kept(210_508));
    }
}

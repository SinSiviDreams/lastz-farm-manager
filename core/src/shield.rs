//! When a farm needs a peace shield: Saturdays, the day of the alliance duel on which everybody attacks.
//!
//! An 8-hour shield goes up shortly before the reset that starts Saturday, if none is up already. A 24-hour one
//! follows when 3 hours or less are left, and that one lasts into Sunday.

use crate::items::Bag;
use crate::schedule::{next_reset, weekday};

const HOUR: i64 = 3_600_000;
const DAY: i64 = 24 * HOUR;
/// Less than 4 hours, so that the 24-hour shield that follows lasts past the end of Saturday.
const BEFORE_RESET: i64 = 3 * HOUR + HOUR / 2;
const RENEW: i64 = 3 * HOUR;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Step {
    /// When to raise it. Not in the past.
    pub at: i64,
    pub hours: i64,
    pub owned: bool,
}

pub(crate) fn item(hours: i64) -> u32 {
    if hours == 8 { 200_410 } else { 200_411 }
}

/// The next shield to raise. `until` is when the present one ends.
pub fn next(now: i64, until: Option<i64>, bag: Option<&Bag>) -> Step {
    let mut saturday = next_reset(now) - DAY + (5 - weekday(now)).rem_euclid(7) * DAY;
    let until = until.filter(|u| *u > now);
    if until.is_some_and(|u| u >= saturday + DAY) {
        saturday += 7 * DAY;
    }
    let (at, hours) = match until {
        Some(u) if u > saturday => (saturday.max(u - RENEW), 24),
        _ if now >= saturday => (now, 24),
        u => (u.unwrap_or(now).max(saturday - BEFORE_RESET), 8),
    };
    // Without a list of what is in the bag, assume the best: the shield screen shows it.
    let owned = |hours| bag.is_none_or(|b| b.get(&item(hours)).is_some_and(|n| *n > 0));
    match hours {
        // A 24-hour shield from the reset on covers Saturday as well.
        8 if !owned(8) && owned(24) => Step { at: at.max(saturday).max(now), hours: 24, owned: true },
        24 if !owned(24) && owned(8) => Step { at: at.max(now), hours: 8, owned: true },
        _ => Step { at: at.max(now), hours, owned: owned(hours) },
    }
}

/// How long before one is needed it is bought, and a missing one is pointed out.
pub const NOTICE: i64 = 48 * HOUR;

/// The shields to buy now, in hours: those the coming Saturday needs that are not in the bag.
pub fn missing(now: i64, until: Option<i64>, bag: &Bag) -> Vec<i64> {
    let next = next(now, until, None);
    if next.at - now > NOTICE {
        return vec![];
    }
    let needed: &[i64] = if next.hours == 8 { &[8, 24] } else { &[24] };
    needed.iter().copied().filter(|h| bag.get(&item(*h)).is_none_or(|n| *n < 1)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 26 December 2026, 02:00 UTC: Saturday starts.
    const SAT: i64 = 1_798_250_400_000;

    fn step(now: i64, until: Option<i64>) -> (i64, i64) {
        let s = next(SAT + now, until.map(|u| SAT + u), None);
        ((s.at - SAT), s.hours)
    }

    #[test]
    fn covers_all_of_saturday() {
        assert_eq!(step(-40 * HOUR, None), (-BEFORE_RESET, 8));
        assert_eq!(step(-HOUR, None), (-HOUR, 8), "late, but better than nothing");
        assert_eq!(step(-HOUR, Some(5 * HOUR)), (2 * HOUR, 24), "one is up already: 3 hours before it ends");
        assert_eq!(step(-HOUR, Some(HOUR)), (0, 24), "not on Friday, or it would end too early");
        assert_eq!(step(-10 * HOUR, Some(-HOUR)), (-HOUR, 8), "ends before the reset");
        assert_eq!(step(3 * HOUR, None), (3 * HOUR, 24), "Saturday, unprotected");
        assert_eq!(step(4 * HOUR, Some(6 * HOUR)), (4 * HOUR, 24));
        assert_eq!(step(4 * HOUR, Some(25 * HOUR)), (7 * DAY - BEFORE_RESET, 8), "done for this week");
        assert_eq!(step(DAY, None), (7 * DAY - BEFORE_RESET, 8), "Sunday");
        // The steps join up, whenever the first one was done.
        for first in [-BEFORE_RESET, -HOUR] {
            let (second, hours) = step(first, Some(first + 8 * HOUR));
            assert!(hours == 24 && second < first + 8 * HOUR && second + DAY >= DAY);
        }
    }

    #[test]
    fn makes_do_with_what_is_there() {
        let bag = |items: &[(u32, i64)]| items.iter().copied().collect::<Bag>();
        let at = |now: i64, b: &Bag| next(SAT + now, None, Some(b));
        assert_eq!(at(-HOUR, &bag(&[(200_411, 1)])), Step { at: SAT, hours: 24, owned: true });
        assert_eq!(at(HOUR, &bag(&[(200_410, 1)])), Step { at: SAT + HOUR, hours: 8, owned: true });
        let none = bag(&[]);
        assert_eq!(missing(SAT - 60 * HOUR, None, &none), [0; 0], "too early");
        assert_eq!(missing(SAT - 30 * HOUR, None, &none), [8, 24]);
        assert_eq!(missing(SAT - 30 * HOUR, None, &bag(&[(200_410, 2)])), [24]);
        assert_eq!(missing(SAT + HOUR, Some(SAT + 4 * HOUR), &none), [24]);
        assert_eq!(missing(SAT + HOUR, Some(SAT + 25 * HOUR), &none), [0; 0], "done for this week");
        assert!(!at(HOUR, &bag(&[])).owned && !at(-HOUR, &bag(&[(200_410, 0)])).owned);
    }
}

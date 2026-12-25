//! Using speed-ups, best when they score in two events at once.

use crate::actions::Game;
use crate::base;
use crate::events::{self, Match};
use crate::growth;
use crate::now_ms;
use crate::ocr::{read_part, Ink};
use crate::screen::{Area, Shot};
use crate::tasks::running;
use anyhow::{Context, Result};
use std::time::Duration;

/// Option of the task, name of the speed-ups, and what it is called in the events' plan.
pub const KINDS: [(&str, &str, &str); 3] = [
    ("building", "Building", "Building speed-ups"),
    ("research", "Research", "Research speed-ups"),
    ("training", "Training", "Training speed-ups"),
];
const USE: Area = (280, 575, 170, 55);
const MINUS: (i32, i32) = (121, 480);
const TITLE: &str = "Select Speedup Items";

/// "Speedup Duration 01:00:00" in minutes.
fn minutes(text: &str) -> Option<i64> {
    let t = text.rsplit_once("tion")?.1.replace(['O', 'o'], "0").replace('.', ":");
    let t: String = t.chars().filter(|c| c.is_ascii_digit() || [':', 'd'].contains(c)).collect();
    // Days are written as "1d 02:00:00".
    let (days, t) = t.split_once('d').map_or((0, t.as_str()), |(d, t)| (d.parse().unwrap_or(-1), t));
    let v: Vec<i64> = t.split(':').map(|x| x.parse().ok()).collect::<Option<_>>()?;
    let [h, m, s] = v[..] else { return None };
    (days >= 0 && m < 60 && s < 60).then_some(days * 1440 + h * 60 + m)
}

/// How much lower than usual the dialog's contents are: without a hero who gives free time, it is shorter.
fn offset(shot: &Shot) -> Option<i32> {
    Some(shot.find(TITLE, (150, 270, 240, 60))?.centre().1 - 310)
}

fn chosen(shot: &Shot) -> Result<i64> {
    let lines = read_part(&shot.png, Ink::Any, Some((140, 522 + offset(shot).context("lost")?, 270, 28)))?;
    lines.iter().find_map(|l| minutes(&l.text)).context("The chosen amount of speed-ups could not be read.")
}

/// Whether the selected item is for one kind of work only. Those have a tool drawn over the grey arrows of the
/// universal ones.
fn is_own(shot: &Shot) -> bool {
    let top = 348 + offset(shot).unwrap_or(0);
    let blue = |x: i32| {
        let (r, g, b) = shot.colour(x, top + 45);
        (55..95).contains(&r) && (95..135).contains(&g) && (140..185).contains(&b)
    };
    let Some(left) = (85..400).find(|&x| blue(x) && blue(x + 1)) else { return false };
    let grey = |(x, y): (i32, i32)| {
        let (r, g, b) = shot.colour(left + x, top + y);
        r.min(g).min(b) > 95 && r.max(g).max(b) - r.min(g).min(b) < 30
    };
    ![(16, 24), (18, 28), (20, 33), (18, 38), (16, 43)].into_iter().all(grey)
}

/// With a limit on the points, no more than this at once: only afterwards does the server say what it was worth.
const STEP: i64 = 120;

fn reached(g: &Game) -> bool {
    let limit: i64 = g.option("points").parse().unwrap_or(0);
    limit > 0 && g.duel_points().is_some_and(|p| p >= limit)
}

/// Uses speed-ups in the open dialog, up to `budget` minutes. Returns how many were used.
fn apply(g: &mut Game, kind: &str, budget: i64) -> Result<i64> {
    let mut used = 0;
    let there = |s: &Shot| s.says(TITLE) && s.find("Use", USE).is_some();
    let most = if matches!(g.option("points"), "" | "0") { i64::MAX } else { STEP };
    while budget > used && !reached(g) {
        let left = most.min(budget - used);
        // The game chooses the amount that fits best. When there is nothing left to speed up, the dialog is gone.
        let Ok(mut shot) = g.wait_at_most(3, "", there) else { break };
        if !is_own(&shot) {
            g.remark(format!("The {} speed-ups that fit are used up", kind.to_lowercase()));
            break;
        }
        let mut amount = chosen(&shot)?;
        for _ in 0..200 {
            if amount <= left {
                break;
            }
            g.s.dev.tap(MINUS.0, MINUS.1 + offset(&shot).unwrap_or(0))?;
            g.s.pause(Duration::from_millis(250))?;
            shot = g.look()?;
            let now = chosen(&shot)?;
            if now >= amount {
                break; // only one of the smallest that fits
            }
            amount = now;
        }
        if amount == 0 || amount > left {
            break;
        }
        g.press(&shot, "Use", USE, &["*.ccd.*"], &format!("Use {amount} minutes of {} speed-ups", kind.to_lowercase()))?;
        used += amount;
        g.count(kind, amount);
        g.s.pause(Duration::from_secs(2))?;
    }
    Ok(used)
}

pub(crate) fn speed_ups(g: &mut Game) -> Result<()> {
    for (key, kind, plan) in KINDS {
        let per_day = g.option(key).parse::<i64>().unwrap_or(0) * 60;
        let mut left = per_day - g.today(kind);
        if left <= 0 {
            continue;
        }
        let fits = match events::matches(plan, now_ms()) {
            Match::Both => true,
            Match::Duel => g.option("when") != "both",
            Match::None => g.option("when") == "always",
        };
        if !fits {
            continue;
        }
        let mut used = 0;
        match key {
            "building" | "research" => {
                let (at, title) = if key == "building" { ((30, 175), "Builder") } else { ((30, 237), "Research Queue") };
                let mut row = 0;
                while left > 0 && !reached(g) {
                    let city = g.to_city()?;
                    // Without work under way, the lab button leads elsewhere.
                    let Ok(list) = g.open_when(&city, at, "the queue", |s| s.find(title, (120, 208, 300, 32)).is_some()) else { break };
                    let rows = list.all("Speed Up", (340, 290, 105, 400));
                    let Some(button) = rows.get(row).map(|l| l.centre()) else { break };
                    g.open_when(&list, button, "the speed-ups", |s| s.says(TITLE))?;
                    let n = apply(g, kind, left)?;
                    (used, left, row) = (used + n, left - n, row + 1);
                }
                if used > 0 && key == "building" {
                    g.s.pause(Duration::from_secs(6))?;
                    growth::finish_free(g)?;
                }
            }
            _ => {
                let login = g.s.last("push.init.small").clone();
                for camp in base::buildings(&login, &base::CAMPS) {
                    let busy = login["queue_new"].as_array().is_some_and(|v| v.iter().any(|q| q["funcUuid"] == camp.uuid && running(q)));
                    if !busy || left <= 0 || reached(g) {
                        continue;
                    }
                    let city = g.to_city()?;
                    let at = g.bring(camp.bubble())?;
                    const BUTTON: Area = (310, 895, 180, 45);
                    let shot = g.open_building(&city, at, "Train", "the training screen", |s| s.find("Speed Up", BUTTON).is_some())?;
                    let button = shot.find("Speed Up", BUTTON).context("lost")?.centre();
                    g.open_when(&shot, button, "the speed-ups", |s| s.says(TITLE))?;
                    let n = apply(g, kind, left)?;
                    (used, left) = (used + n, left - n);
                }
            }
        }
        if used > 0 {
            let points = g.duel_points().map(|p| format!(", {p} duel points today")).unwrap_or_default();
            let time = if used < 60 { format!("{used} min") } else { format!("{:.1} hours", used as f64 / 60.0) };
            g.achieved(format!("Used {time} of {} speed-ups{points}", kind.to_lowercase()));
        }
    }
    if g.done.is_empty() && KINDS.iter().all(|(k, ..)| g.option(k) == "0") {
        g.remark("No kind of speed-ups is allowed in the options");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::minutes;

    #[test]
    fn reads_durations() {
        assert_eq!(minutes("Speedup Duration 01:00:00"), Some(60));
        assert_eq!(minutes("Speedup Duration O 18:05:OO"), Some(18 * 60 + 5));
        assert_eq!(minutes("Speedup Duration 1d 02:00:00"), Some(1560));
        assert_eq!(minutes("Speedup Duration"), None);
    }
}

//! The 3v3 arena: heroes only. Rivals are taken from the list the game offers, never stronger than allowed.

use crate::actions::Game;
use crate::base;
use crate::screen::{Area, Shot};
use anyhow::{Context, Result};
use serde_json::Value;
use std::time::Duration;

const PER_DAY: i64 = 5;
/// The first sword button, and how far apart they are.
const SWORD: (i32, i32, i32) = (404, 293, 80);

fn int(v: &Value) -> i64 {
    v.as_i64().unwrap_or(0)
}

/// Which rival to take on: of those weak enough, the one with most points.
fn rival(list: &Value, ours: i64, percent: i64) -> Option<usize> {
    let fits = |t: &Value| int(&t["power"]) * percent <= ours * 100;
    let v: Vec<&Value> = list["targetArr"].as_array()?.iter().take(5).collect();
    // On a tie the first one, so go backwards.
    (0..v.len()).rev().filter(|&i| fits(v[i])).max_by_key(|&i| int(&v[i]["score"]))
}

fn attempts(s: &Shot, area: Area) -> Option<i64> {
    s.lines_in(area).find_map(|l| crate::screen::amount(l.text.rsplit(':').next()?))
}

pub(crate) fn arena(g: &mut Game) -> Result<()> {
    if g.today("fights") >= PER_DAY {
        return Ok(());
    }
    const CHALLENGE: Area = (185, 815, 170, 50);
    let ready = |s: &Shot| s.find("Challenge", CHALLENGE).is_some();
    // The button for it at the edge of the screen comes and goes; the building stays.
    let arena = base::buildings(g.s.last("push.init.small"), &[base::ARENA]).into_iter().next();
    let Some(arena) = arena.filter(|b| b.level > 0) else {
        g.remark("This base has no arena yet");
        return Ok(());
    };
    g.to_city()?;
    let at = g.bring((arena.ground.0, arena.ground.1 - 12))?;
    let city = g.look()?;
    let brawl = g.open_building(&city, at, "Enter", "the arena", |s| s.says("Arena Brawl") || ready(s))?;
    let mut hall = if ready(&brawl) {
        brawl
    } else {
        // The 3v3 arena and the simple one take turns, each with its own card.
        match attempts(&brawl, (70, 235, 260, 26)) {
            None => {
                g.remark("The 3v3 arena is closed this week, and the app does not play the other one yet");
                return Ok(());
            }
            Some(0) => {
                let used = g.today("fights");
                g.count("fights", PER_DAY - used);
                return Ok(());
            }
            Some(_) => {}
        }
        g.open_when(&brawl, (417, 303), "the 3v3 arena", |s| s.says("3v3 Arena") && !s.says("Arena Brawl"))?
    };
    if !ready(&hall) {
        // The rules, shown the first time.
        g.tap((265, 858))?;
        hall = g.wait_for("the arena", ready)?;
    }
    let percent: i64 = g.option("margin").parse().unwrap_or(150);
    let (mut won, mut lost, mut looks) = (0, 0, 0);
    let mut list = g.open_when(&hall, (269, 840), "the rivals", |s| s.says("Select Rival"))?;
    loop {
        let left = attempts(&list, (110, 210, 270, 30));
        let left = left.context("The number of attempts could not be read.")?;
        if left == 0 {
            let used = g.today("fights");
            g.count("fights", PER_DAY - used);
            break;
        }
        let ours = int(&g.s.last("arena power")["power"]);
        let Some(i) = rival(g.s.last("arena rivals"), ours, percent) else {
            const REFRESH: Area = (185, 770, 170, 50);
            if looks == 10 || list.find("Free Refresh", REFRESH).is_none() {
                g.remark("No arena rival is weak enough now");
                break;
            }
            looks += 1;
            g.press(&list, "Free Refresh", REFRESH, &["user.arena.refresh"], "Look for other rivals")?;
            g.s.pause(Duration::from_secs(1))?;
            list = g.wait_for("the rivals", |s| s.says("Select Rival"))?;
            continue;
        };
        let details = |s: &Shot| s.says("Troop Details");
        g.open_when(&list, (SWORD.0, SWORD.1 + SWORD.2 * i as i32), "the line-up", details)?;
        // Three squads. They stay once chosen; empty ones are filled with the best heroes left.
        g.s.pause(Duration::from_secs(1))?;
        let mut plan = g.look()?;
        for y in [332, 538, 746] {
            if !plan.is_plus((98, y)) {
                continue;
            }
            const LEFT: Area = (120, 895, 175, 45);
            let squad = g.open_when(&plan, (98, y), "the squad", |s| s.find("Save", (305, 895, 175, 45)).is_some())?;
            if let Some(b) = squad.find("Quick Deploy", LEFT) {
                g.tap(b.centre())?;
            }
            let squad = g.wait_for("the heroes", |s| s.find("Clear", LEFT).is_some())?;
            g.press(&squad, "Save", (305, 895, 175, 45), &["user.arena.save.defend.batch"], "Line up a squad for the arena")?;
            plan = g.wait_for("the line-up", details)?;
        }
        let r = g.press(&plan, "Combat", (185, 890, 170, 52), &["user.arena.fight.batch"], "Fight in the arena")?.params;
        g.count("fights", 1);
        if r["win"] == true { won += 1 } else { lost += 1 }
        g.done = vec![format!("Arena: {won} won, {lost} lost, rank {}", int(&r["rank"]))];
        let mut shot = g.wait_for("the result", |s| s.says("Tap to close") || ready(s))?;
        for _ in 0..4 {
            if ready(&shot) {
                break;
            }
            g.tap((270, 922))?;
            shot = g.look()?;
        }
        if lost == 2 {
            g.remark("Stopped after two defeats");
            break;
        }
        list = g.open_when(&shot, (269, 840), "the rivals", |s| s.says("Select Rival"))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::rival;
    use serde_json::json;

    #[test]
    fn picks_the_best_beatable_rival() {
        let t = |power: i64, score: i64| json!({"power": power, "score": score});
        let list = json!({"targetArr": [t(500, 1100), t(60, 900), t(66, 1000), t(67, 1050)]});
        assert_eq!((rival(&list, 100, 150), rival(&list, 100, 200)), (Some(2), None));
        // Computer rivals have no strength; so has a farm without squads.
        assert_eq!(rival(&json!({"targetArr": [{"type": 0}, {"type": 0}]}), 0, 150), Some(0));
        assert_eq!(rival(&json!({"targetArr": [t(5, 1000)]}), 0, 150), None);
    }
}

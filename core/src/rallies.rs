//! Rallies: joining those of the alliance, and starting them against the big zombies and the Tyrant.

use crate::actions::{Game, NO_HERO, SETTLE};
use crate::marches::{clock, found, of, open_event, open_search, resistance, set_level, MARCH, MENU, MIN, RALLIED};
use crate::now_ms;
use crate::schedule::game_clock;
use crate::screen::{Area, Place, Shot};
use anyhow::{bail, Context, Result};
use std::time::Duration;

const FUEL: i64 = 16;
/// The Tyrant's event lasts three days; on the last one the alliance's leaders let it come, for a quarter of an hour.
const TYRANT_EVENT: &str = "40030";
const DAY: i64 = 24 * 60 * MIN;
/// How long before the Tyrant comes the farm waits for it.
pub(crate) const TYRANT_WAIT: i64 = 5 * MIN;

/// Starts rallies.
pub(crate) fn lead(g: &mut Game) -> Result<()> {
    if g.wants("tyrant") {
        lead_tyrant(g)?;
    }
    let per_day: i64 = g.option("zombies").parse().unwrap_or(0);
    let (mut started, won_before) = (0, won(g));
    // Those the user started count as well.
    g.count("started", (won_before - g.today("started")).max(0));
    while g.today("started") < per_day && g.fuel() >= FUEL && g.free_marches()? > 0 {
        // Two came to nothing: nobody joins at the moment.
        let away = g.sent.iter().filter(|t| **t > now_ms()).count();
        if started >= away + 2 && won(g) == won_before {
            g.remark("No ally joined, so no more rallies for now");
            break;
        }
        let Some(level) = lead_one(g)? else { break };
        started += 1;
        g.count("started", 1);
        g.achieved_last("Started", format!("Started {started} rall{} on level {level} zombies", if started == 1 { "y" } else { "ies" }));
    }
    Ok(())
}

/// Rallies started and won today, by the server's count.
fn won(g: &Game) -> i64 {
    let at_login = g.s.last("push.init.small")["daily_kill_boss_leader"].as_i64();
    let now = g.s.last("push.daily.kill.boss.number")["daily_kill_boss_leader"].as_i64();
    now.max(at_login).unwrap_or(0)
}

/// The level to try: one more than what worked, below what did not. 0 stands for "unknown".
fn next_level(best: i64, too_strong: i64) -> i64 {
    if best > 0 && best + 1 >= too_strong { best } else if best > 0 { best + 1 } else { too_strong - 1 }
}

/// The level to try after one that asks for more virus resistance than there is. Resistance grows evenly with the level.
fn after_resistance(level: i64, (have, need): (i64, i64), best: i64) -> i64 {
    (level * have / need.max(1)).clamp(1, (level - 1).max(1)).max(best)
}

/// Starts one rally on the big zombies. Returns the level, or nothing if there was none it could win.
fn lead_one(g: &mut Game) -> Result<Option<i64>> {
    let fixed: i64 = g.option("level").parse().unwrap_or(0);
    let mut want = if fixed > 0 { fixed } else {
        let too_strong = match g.today("too strong") { 0 => 100, n => n };
        next_level(g.today("best"), too_strong)
    };
    let mut missed = false;
    for _ in 0..12 {
        open_search(g, RALLIED)?;
        let mut level = set_level(g, want)?;
        let mut there = found(g)?;
        for _ in 0..5 {
            if there || level <= 1 {
                break;
            }
            level = set_level(g, level - 1)?;
            there = found(g)?;
        }
        if !there {
            g.remark("No zombies for a rally found nearby");
            return Ok(None);
        }
        let menu = g.wait_for("the zombies' menu", |s| s.says("Recommended Power") && team_up_button(s).is_some())?;
        // "Today's Claims: 30/30"
        let claims: Vec<_> = menu.lines_in((110, 230, 320, 175)).filter(|l| l.text.contains("Claims")).filter_map(|l| of(&l.text)).collect();
        if !claims.is_empty() && claims.iter().all(|(n, max)| n >= max) {
            g.remark("Today's rewards for rallies are used up");
            return Ok(None);
        }
        let short = resistance(&menu).filter(|(have, need)| have < need);
        let started = match short {
            Some(_) => Ok(false),
            None => team_up(g, &menu, &format!("Start a rally on level {level} zombies"), true),
        };
        // The menu can close before the tap gets there. Looking for them again opens it anew.
        if let Some(why) = started.as_ref().err().map(|e| e.to_string()).filter(|e| e.starts_with("Waited for the line-up")) {
            if missed {
                g.remark(format!("The game did not let another rally start. {why}"));
                return Ok(None);
            }
            missed = true;
            want = level;
            // Squads that are nearly back may be the reason.
            g.s.pause(Duration::from_secs(20))?;
            continue;
        }
        if started.as_ref().is_err_and(|e| e.to_string() == NO_TROOPS) {
            // That says nothing about how strong the zombies are.
            g.no_troops();
            return Ok(None);
        }
        if started.as_ref().is_err_and(|e| e.to_string() == NO_HERO) {
            g.remark(NO_HERO);
            return Ok(None);
        }
        if started? {
            if fixed == 0 {
                g.count("best", level - g.today("best"));
            }
            return Ok(Some(level));
        }
        if fixed > 0 || level <= 1 {
            g.remark(format!("Level {level} zombies are too strong for a rally"));
            return Ok(None);
        }
        g.count("too strong", level - g.today("too strong"));
        if g.today("best") >= level {
            g.count("best", level - 1 - g.today("best"));
        }
        let best = g.today("best");
        want = match short {
            Some(r) => after_resistance(level, r, best),
            // In steps, or a farm that is much too weak for the highest does not get there. What was skipped is tried later.
            None => (level - (level / 5).max(1)).max(best).max(1),
        };
    }
    g.remark("No zombies found that a rally of this farm would beat");
    Ok(None)
}

/// Its word can be hidden by things on the map. The line-up that follows shows whether it was a rally.
fn team_up_button(menu: &Shot) -> Option<(i32, i32)> {
    menu.find("Team Up", MENU).map(|l| (l.centre().0, l.centre().1 - 28)).or(menu.map_button())
}

const NO_TROOPS: &str = "No troops left for a rally.";

/// Presses Team Up on the open menu and sends the first troop. With `easy`, only if the game says it would win alone.
fn team_up(g: &mut Game, menu: &Shot, what: &str, easy: bool) -> Result<bool> {
    let at = team_up_button(menu).context("The Team Up button is not there.")?;
    let mut shot = g.open_when(menu, at, "the line-up for the rally", |s| s.find("March", MARCH).is_some() && ["1m", "5m", "10m", "30m"].iter().any(|t| s.find(t, TIMES).is_some()))?;
    shot = g.pick_squad(shot)?;
    if shot.squad_empty() {
        g.s.dev.back()?;
        bail!(NO_TROOPS);
    }
    if easy {
        // The troops fly across the words at first.
        for _ in 0..3 {
            if shot.says("Piece of Cake") {
                break;
            }
            g.s.pause(Duration::from_secs(1))?;
            shot = g.look()?;
        }
        if !shot.says("Piece of Cake") {
            g.s.dev.back()?;
            g.s.pause(SETTLE)?;
            return Ok(false);
        }
    }
    // One minute is ticked already.
    if g.option("wait") == "5" {
        g.tap((307, 551))?;
        shot = g.wait_for("the line-up for the rally", |s| s.find("March", MARCH).is_some())?;
    }
    let way = shot.lines_in((160, 620, 180, 24)).find_map(|l| clock(&l.text)).unwrap_or(MIN);
    let r = g.press_march(&shot, what)?;
    let leaves = r["endTime"].as_i64().unwrap_or(now_ms() + 5 * MIN);
    // Allies may arrive a little later, and the fight takes some seconds.
    g.sent.push(leaves + 2 * way + 40_000);
    Ok(true)
}

/// Where the choice of 1, 5, 10 or 30 minutes is. Only rallies have it.
const TIMES: Area = (165, 535, 215, 75);

/// Whether the Tyrant can come now, by the list of events sent at login.
fn tyrant_day(g: &Game) -> bool {
    let events = &g.s.last("push.init.activity")["activity"];
    let end = events.as_array().into_iter().flatten().find(|a| a["id"] == TYRANT_EVENT).and_then(|a| a["endTime"].as_i64());
    // From some hours before, because the leaders set the time beforehand.
    end.is_some_and(|end| (end - DAY - DAY / 2..end).contains(&now_ms()))
}

/// Looks up when the Tyrant comes, and fights it if it is time.
fn lead_tyrant(g: &mut Game) -> Result<()> {
    if !tyrant_day(g) {
        return Ok(());
    }
    // Once it was there, it doesn't come again.
    if g.tyrant().is_some_and(|(_, end)| end <= now_ms()) {
        return Ok(());
    }
    let city = g.to_city()?;
    if !open_event(g, &city, "The Tyrant")? {
        return Ok(());
    }
    g.wait_for("the Tyrant's screen", |s| s.says("Alliance Rewards") || s.says("Contribute to higher"))?;
    let boss = g.s.last("get.alliance.boss.activity.info")["bossInfo"].clone();
    let Some((from, until)) = boss["battleStartTime"].as_i64().zip(boss["battleEndTime"].as_i64()) else { return Ok(()) };
    if g.tyrant() != Some((from, until)) {
        g.set_tyrant(from, until);
        g.remark(format!("The Tyrant comes at {} game time", game_clock(from)));
    }
    if from - now_ms() > TYRANT_WAIT {
        return Ok(());
    }
    if from > now_ms() {
        g.s.pause(Duration::from_millis((from - now_ms()) as u64 + 3_000))?;
    }
    let mut rallies = 0;
    // A rally needs a minute to gather, and has to arrive.
    while now_ms() < until - 2 * MIN && g.fuel() >= FUEL && g.free_marches()? > 0 {
        let city = g.to_city()?;
        if !open_event(g, &city, "The Tyrant")? {
            break;
        }
        const BUTTON: Area = (100, 780, 340, 90);
        const WORDS: [&str; 4] = ["GO", "Team Up", "Challenge", "Attack"];
        let word = |s: &Shot| WORDS.iter().find_map(|w| s.find(w, BUTTON)).map(|l| l.centre()).or_else(|| s.go_button());
        let shot = g.wait_for("the way to the Tyrant", |s| word(s).is_some())?;
        let at = word(&shot).context("lost")?;
        g.open_when(&shot, at, "the world map", |s| s.place() == Place::World)?;
        g.s.pause(Duration::from_secs(2))?;
        let menu = g.target(&["Team Up"])?;
        team_up(g, &menu, "Start a rally on the Tyrant", false)?;
        rallies += 1;
        g.achieved_last("Started", format!("Started {rallies} rall{} on the Tyrant", if rallies == 1 { "y" } else { "ies" }));
    }
    Ok(())
}

/// Lets the game itself join the alliance's rallies, for 12 hours at a time and also while nobody is logged in.
pub(crate) fn rallies(g: &mut Game) -> Result<()> {
    let alliance = g.alliance()?;
    // It opens with the tab that was used last.
    const TEAM_UP: (i32, i32) = (305, 920);
    let teams = Place::Other("Team Details".into());
    let mut shot = g.open_when(&alliance, wars(&alliance), "the alliance's wars", |s| s.place() == teams || s.says("Conflict Intel"))?;
    if shot.place() != teams {
        shot = g.open_when(&shot, TEAM_UP, "the alliance's rallies", |s| s.place() == teams)?;
    }
    let info = g.s.last("user.get.auto.join.team.info").clone();
    let left = |key: &str| info[key].as_i64().unwrap_or(0) - now_ms();
    let (rallies_left, tyrant_left) = (left("endTime"), left("allianceBossTime"));
    if rallies_left < 6 * 60 * MIN {
        auto_team_up(g, &shot)?;
    }
    if g.wants("tyrant") && tyrant_left <= 0 {
        tyrant(g)?;
    }
    Ok(())
}

/// The Wars button on the alliance's screen.
fn wars(alliance: &Shot) -> (i32, i32) {
    alliance.find("Wars", (70, 500, 190, 70)).map_or((165, 535), |l| l.centre())
}

/// Lets the strongest troop join rallies against the Tyrant while nobody is logged in; that holds for 20 days.
/// Only for when it has ended: a tap on a set tick would turn it off.
fn tyrant(g: &mut Game) -> Result<()> {
    let city = g.to_city()?;
    if !open_event(g, &city, "The Tyrant")? {
        g.remark("The Tyrant is not in the Event Center now");
        return Ok(());
    }
    let shot = g.wait_for("the Tyrant's screen", |s| s.find("Offline Participation", (195, 740, 200, 80)).is_some())?;
    let at = shot.find("Offline Participation", (195, 740, 200, 80)).context("lost")?.centre();
    let reply = g.try_free((193, at.1), &["user.create.auto.join.team"], "Join Tyrant rallies while offline")?;
    match reply.and_then(|r| r.params["allianceBossTime"].as_i64()) {
        Some(t) if t > now_ms() => g.achieved("Joins Tyrant rallies by itself, also while offline"),
        _ => bail!("The game did not confirm the offline participation for the Tyrant."),
    }
    Ok(())
}

fn auto_team_up(g: &mut Game, shot: &Shot) -> Result<()> {
    g.open_when(shot, (270, 829), "Auto Team-Up", |s| s.says("Join Options"))?;
    let shot = g.look()?;
    // Gold, but it has no price.
    g.press_free(&shot, "Activate", (275, 740, 180, 50), &["user.create.auto.join.team"], "Join rallies for the next 12 hours")?;
    g.achieved("Joins rallies by itself for the next 12 hours");
    g.tap((407, 190))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_best_level() {
        assert_eq!(next_level(0, 100), 99, "nothing is known: the highest there is");
        assert_eq!(after_resistance(58, (490, 3_930), 0), 7);
        assert_eq!((next_level(7, 58), next_level(8, 9)), (8, 8));
        assert_eq!((after_resistance(9, (490, 560), 8), after_resistance(1, (10, 90), 0)), (8, 1));
    }
}

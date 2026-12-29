//! Bounty missions: heroes only, so they don't take a march away from gathering.

use crate::actions::Game;
use crate::now_ms;
use crate::screen::{Area, Shot, WANTED};
use anyhow::{Context, Result};
use serde_json::Value;

/// The board is sorted, so the best mission comes first.
const FIRST_GO: Area = (68, 535, 120, 40);
const ALLY_LIMIT: i64 = 5;

/// 1 = B, 2 = A, 3 = S. The game's numbers say the rank in front and the mission's level behind.
fn rank(mission: i64) -> i64 {
    match mission / 1000 {
        1100 => 1,
        1101 => 2,
        n if n >= 1000 => 3,
        _ => (mission / 100_000 - 2).clamp(0, 3),
    }
}

fn number(v: &Value) -> i64 {
    v.as_i64().unwrap_or(0)
}

/// Opens the bounty board, from the base or the world map.
fn open_board(g: &mut Game, from: &Shot) -> Result<Shot> {
    let at = from.side_button(&WANTED).unwrap_or((30, 657));
    g.open_when(from, at, "the bounty board", board)
}

fn board(s: &Shot) -> bool {
    s.says("Personal Missions") && s.says("Assist Ally")
}

pub(crate) fn bounties(g: &mut Game) -> Result<()> {
    let info = g.s.last("get.dispatch.mission.info").clone();
    let missions = info["missions"].as_array().cloned().unwrap_or_default();
    let now = now_ms();
    let finished = missions.iter().filter(|m| number(&m["finishTime"]) > 0 && number(&m["finishTime"]) < now && m["rewarded"] == 0).count();
    let lowest = match g.option("rank") {
        "s" => 3,
        "a" => 2,
        _ => 1,
    };
    let mut waiting: Vec<i64> = missions.iter().filter(|m| m["startTime"] == 0).map(|m| rank(number(&m["missionId"]))).collect();
    waiting.sort_by_key(|r| std::cmp::Reverse(*r));
    let assist = g.wants("assist") && number(&info["dispatchData"]["assistNum"]) < ALLY_LIMIT;
    if finished == 0 && waiting.is_empty() && !assist {
        return Ok(());
    }
    let Some((city, _)) = g.side(&WANTED)? else {
        g.remark("This base shows no button for bounties");
        return Ok(());
    };
    let mut shot = open_board(g, &city)?;

    let mut claimed = 0;
    for _ in 0..finished {
        // Finished missions come before all others.
        let Some(label) = ["Claim", "Claim All", "Collect", "Receive"].into_iter().find(|l| shot.find(l, FIRST_GO).is_some()) else { break };
        g.press(&shot, label, FIRST_GO, &["*dispatch.mission*"], "Claim a bounty")?;
        g.dismiss_reward()?;
        shot = g.wait_for("the bounty board", board)?;
        // One press claims all of them.
        claimed = if shot.find(label, FIRST_GO).is_none() { finished } else { claimed + 1 };
    }
    if claimed > 0 {
        g.achieved(format!("Claimed {claimed} bount{}", if claimed == 1 { "y" } else { "ies" }));
    } else if finished > 0 {
        g.remark(format!("{finished} finished bounties could not be claimed"));
    }

    let free = |s: &Shot| s.fraction((50, 215, 180, 24)).map(|(used, all)| all - used);
    let tickets: i64 = g.option("tickets").parse().unwrap_or(0);
    while !waiting.is_empty() && waiting.iter().any(|r| *r < 3) && g.today("tickets") < tickets && free(&shot).unwrap_or(0) > 0 {
        shot = refresh(g, shot)?;
        waiting = g.s.last("get.dispatch.mission.info")["missions"]
            .as_array()
            .map(|v| v.iter().filter(|m| m["startTime"] == 0).map(|m| rank(number(&m["missionId"]))).collect())
            .unwrap_or_default();
        waiting.sort_by_key(|r| std::cmp::Reverse(*r));
    }

    let mut sent = [0; 4];
    for r in waiting {
        if r < lowest || free(&shot).context("The number of bounty slots could not be read.")? < 1 {
            break;
        }
        let go = shot.find("GO", FIRST_GO).context("The GO button is not there.")?.centre();
        const DEPLOY: Area = (80, 900, 180, 35);
        const DISPATCH: Area = (280, 900, 180, 35);
        let card = g.open_when(&shot, go, "the mission", |s| s.find("Quick Deploy", DEPLOY).is_some())?;
        // It only picks heroes. Gold, but free.
        let at = card.find("Quick Deploy", DEPLOY).context("lost")?.centre();
        g.tap(at)?;
        shot = g.look()?;
        // Grey until heroes that meet the conditions are chosen.
        let (red, _, blue) = shot.colour(295, 917);
        if blue < 170 || red > 120 {
            g.remark("The heroes that are free don't meet a mission's conditions");
            break;
        }
        g.press(&shot, "Dispatch", DISPATCH, &["start.dispatch.mission"], "Start a bounty mission")?;
        sent[r as usize] += 1;
        let text = [(3, "S"), (2, "A"), (1, "B")].iter().filter(|(r, _)| sent[*r] > 0).map(|(r, n)| format!("{} × {n}", sent[*r])).collect::<Vec<_>>();
        g.done.retain(|d| !d.starts_with("Started"));
        g.achieved(format!("Started bounties: {}", text.join(", ")));
        // The game shows the place on the map; the same button is there too.
        let map = g.to_world()?;
        shot = open_board(g, &map)?;
    }

    if assist {
        if !board(&g.look()?) {
            let city = g.to_city()?;
            shot = open_board(g, &city)?;
        }
        let tab = shot.find("Ally Missions", (275, 290, 250, 30)).context("The Ally Missions tab is not there.")?.centre();
        g.tap(tab)?;
        // Missions that are already helped can stand before others.
        const ROW: Area = (68, 535, 420, 40);
        let mut helped = 0;
        for _ in 0..ALLY_LIMIT {
            shot = g.wait_for("the ally missions", board)?;
            if shot.find("Help", ROW).is_none() {
                break;
            }
            let r = g.press(&shot, "Help", ROW, &["assist.dispatch.mission"], "Assist an ally's bounty")?;
            helped += 1;
            g.dismiss_reward()?;
            if number(&r.params["dispatchData"]["assistNum"]) >= ALLY_LIMIT {
                break;
            }
        }
        if helped > 0 {
            g.achieved(format!("Assisted {helped} ally bount{}", if helped == 1 { "y" } else { "ies" }));
        }
    }
    Ok(())
}

/// Draws new missions for a ticket, keeping the best ones.
fn refresh(g: &mut Game, mut shot: Shot) -> Result<Shot> {
    const LOCK: (i32, i32) = (156, 850);
    let (r, green, _) = shot.colour(LOCK.0, LOCK.1 + 2);
    if green < 150 || green < r {
        g.tap(LOCK)?;
        shot = g.look()?;
    }
    // Without tickets it would cost diamonds.
    let tickets = shot.fraction((230, 914, 110, 24)).filter(|(have, price)| *price == 1 && *have > 0);
    tickets.context("The Refresh button does not show a ticket as its price.")?;
    g.press(&shot, "Refresh", (185, 890, 170, 26), &["*dispatch.mission*"], "Refresh the bounties for a ticket")?;
    g.count("tickets", 1);
    g.remark("Used a refresh ticket");
    g.wait_for("the bounty board", board)
}

#[cfg(test)]
mod tests {
    use super::rank;

    #[test]
    fn ranks() {
        assert_eq!([300_504, 400_501, 500_503, 600_501, 1_100_001, 1_101_002, 1_102_004, 1_103_001].map(rank), [1, 2, 3, 3, 1, 2, 3, 3]);
    }
}

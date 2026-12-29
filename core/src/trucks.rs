//! Trade trucks: sending one's own, and plundering those of other players. Both take heroes only, no marches and no troops.

use crate::actions::{Game, ARROW};
use crate::now_ms;
use crate::screen::{Area, Place, Shot, TRUCKS};
use anyhow::{bail, Context, Result};
use serde_json::Value;
use std::collections::BTreeSet;
use std::time::Duration;

const PER_DAY: i64 = 4;
/// The lanes of one's own trucks.
const LANES: [(i32, i32); 4] = [(303, 235), (211, 337), (303, 442), (211, 550)];
const MINE: &str = "Today's Trade Count";
const GRADES: [&str; 6] = ["?", "D", "C", "B", "A", "S"];

fn int(v: &Value) -> i64 {
    v.as_i64().unwrap_or(0)
}

fn grade(key: &str) -> i64 {
    GRADES.iter().position(|g| g.eq_ignore_ascii_case(key)).unwrap_or(1) as i64
}

fn list(grades: &[i64]) -> String {
    (1..6).rev().filter_map(|q| Some((q, grades.iter().filter(|g| **g == q).count())).filter(|(_, n)| *n > 0))
        .map(|(q, n)| format!("{n} × {}", GRADES[q as usize])).collect::<Vec<_>>().join(", ")
}

fn screen(s: &Shot) -> bool {
    s.says("Others' Trucks") || s.says("My Truck")
}

/// Opens the screen with the trucks, from the base or the world map.
fn open_trucks(g: &mut Game) -> Result<Shot> {
    let from = g.wait_for("the button for the trucks", |s| s.side_button(&TRUCKS).is_some())?;
    let at = from.side_button(&TRUCKS).context("lost")?;
    g.open_when(&from, at, "the trucks", screen)
}

/// Whether the golden chest is over this lane; the road is grey.
fn chest(s: &Shot, lane: (i32, i32)) -> bool {
    let brown = |dx, dy| {
        let (r, _, b) = s.colour(lane.0 + dx, lane.1 - 66 + dy);
        r as i32 - b as i32 > 40
    };
    [(-20, 0), (0, 0), (20, 0)].iter().all(|&(x, y)| brown(x, y))
}

/// The card of a truck has the colour of its grade.
fn grade_by_colour((r, g, b): (u8, u8, u8)) -> i64 {
    match (r, g, b) {
        _ if r > 190 && b < 110 => 5,
        _ if r > 120 && g < 110 && b > 140 => 4,
        _ if g > 140 && b < 130 && r < 130 => 2,
        _ if b > 180 && r < 120 => 3,
        _ => 1,
    }
}

pub(crate) fn send(g: &mut Game) -> Result<()> {
    let data = g.s.last("train.data").clone();
    let trucks = data["myTrainList"].as_array().cloned().unwrap_or_default();
    let mut left = PER_DAY - int(&data["dailySendCount"]);
    let now = now_ms();
    let arrived = |t: &Value| int(&t["arriveTime"]) > 0 && int(&t["arriveTime"]) < now;
    let waiting = |t: &Value| int(&t["sendTime"]) == 0;
    if !trucks.iter().any(|t| arrived(t) || (left > 0 && waiting(t))) {
        return Ok(());
    }
    let (wanted, tickets): (i64, i64) = (grade(g.option("quality")), g.option("tickets").parse().unwrap_or(0));
    g.to_city()?;
    let shot = open_trucks(g)?;
    g.open_when(&shot, (422, 915), "my trucks", |s| s.says(MINE))?;
    g.s.pause(Duration::from_secs(1))?;

    let (finished, mut claimed) = (trucks.iter().filter(|t| arrived(t)).count(), 0);
    // More than once: other things on the road can cover a chest for a moment.
    for lane in LANES.into_iter().cycle().take(3 * LANES.len()) {
        if claimed == finished {
            break;
        }
        // A chest floats over trucks that have arrived. The others would only open their details.
        if chest(&g.look()?, lane) && g.try_free(lane, &["train.reward"], "Unload a truck")?.is_some() {
            claimed += 1;
            // Behind the reward is a report about the trip.
            if !g.dismiss_reward()?.says(MINE) {
                g.tap(ARROW)?;
            }
            g.wait_for("my trucks", |s| s.says(MINE))?;
        }
    }
    if claimed < finished {
        g.remark("Not all trucks that have arrived could be unloaded");
    }
    if claimed > 0 {
        g.achieved(format!("Unloaded {claimed} truck{}", if claimed == 1 { "" } else { "s" }));
    }

    let mut sent = Vec::new();
    for lane in LANES {
        let shot = g.look()?;
        if left <= 0 || !shot.is_plus(lane) {
            continue;
        }
        let ready = |s: &Shot| s.says("Trade Escorts");
        let mut card = g.open_when(&shot, lane, "the truck", ready)?;
        let mut quality = grade_by_colour(card.colour(82, 620));
        // The price is a ticket, or nothing for the first time. Without tickets it would be diamonds.
        const PRICE: Area = (405, 418, 80, 26);
        while quality < wanted {
            let free = card.lines_in(PRICE).any(|l| l.text.contains("Free"));
            // A good truck is only given up with enough tickets left to get another.
            let few = if quality == 4 { 4 } else { 0 };
            let paid = card.fraction(PRICE).is_some_and(|(have, price)| price == 1 && have > few) && g.today("tickets") + few < tickets;
            if !free && !paid {
                break;
            }
            const WHAT: &str = "Look for a better truck";
            let mut reply = g.try_free((446, 495), &["train.change"], WHAT)?;
            // For a good truck the game asks whether to give it up, and once more if it carries something special.
            for _ in 0..2 {
                if reply.is_none() && g.look()?.says("Refresh anyway") {
                    reply = g.try_free((175, 546), &["train.change"], WHAT)?;
                }
            }
            let r = reply.context("The server did not confirm the new truck.")?;
            quality = int(&r.params["myTrain"]["quality"]);
            if !free {
                g.count("tickets", 1);
            }
            g.s.pause(Duration::from_secs(1))?;
            card = g.wait_for("the truck", ready)?;
        }
        // The word on the button is often not readable. It costs nothing: only paid extra runs would, and this is not one.
        let r = g.try_free((270, 810), &["train.send"], "Send a truck")?.context("The server did not confirm the truck.")?;
        left = PER_DAY - int(&r.params["dailySendCount"]);
        sent.push(quality);
        g.done.retain(|d| !d.starts_with("Sent"));
        g.achieved(format!("Sent trucks: {}", list(&sent)));
        g.wait_for("my trucks", |s| !ready(s) && s.says(MINE))?;
    }
    Ok(())
}

/// A truck of someone else, as the server lists it.
#[derive(Debug, Clone, PartialEq)]
struct Prey {
    id: i64,
    quality: i64,
    power: i64,
}

struct Rules {
    /// State, alliance and names to leave alone.
    home: Option<i64>,
    ours: String,
    skip: Vec<String>,
    lowest: i64,
    /// The strongest escort to take on.
    strongest: i64,
    now: i64,
}

fn prey(trains: &Value, r: &Rules) -> Vec<Prey> {
    let plain = |s: &str| s.trim().trim_matches(['[', ']']).to_lowercase();
    let mut v: Vec<Prey> = trains["ls"].as_array().into_iter().flatten()
        .filter(|t| {
            let (abbr, name) = (t["abbr"].as_str().unwrap_or(""), t["name"].as_str().unwrap_or(""));
            let skipped = r.skip.iter().map(|s| plain(s)).any(|s| !s.is_empty() && (s == plain(abbr) || s == plain(name)));
            let whole = t["marchInfo"]["robTimes"] == 0 && int(&t["arriveTime"]) - r.now > 5 * 60_000;
            Some(int(&t["serverId"])) != r.home && (abbr.is_empty() || plain(abbr) != plain(&r.ours)) && !skipped && whole
        })
        .map(|t| Prey { id: int(&t["uuid"]), quality: int(&t["quality"]), power: int(&t["marchInfo"]["power"]) })
        .filter(|p| p.quality >= r.lowest && p.power > 0 && p.power <= r.strongest)
        .collect();
    v.sort_by_key(|p| (std::cmp::Reverse(p.quality), p.power));
    v
}

pub(crate) fn plunder(g: &mut Game) -> Result<()> {
    let mut done = int(&g.s.last("train.data")["dailyRobCount"]);
    let most = g.option("plunders").parse().unwrap_or(PER_DAY).min(PER_DAY);
    if done >= most {
        return Ok(());
    }
    if g.shielded() {
        // The game: "Initiating any attack will immediately deactivate Peace Shield!"
        g.remark("Not plundering while the shield is up");
        return Ok(());
    }
    let (Some(home), Some(ours)) = (g.state.server, g.state.alliance.clone()) else {
        bail!("The farm's own state or alliance is not known, so its trucks could not be told apart.");
    };
    let margin: i64 = g.option("margin").parse::<i64>().unwrap_or(2).max(1);
    let mut rules = Rules {
        home: (!g.wants("own_state")).then_some(home),
        ours,
        skip: g.option("skip").split(',').map(String::from).collect(),
        lowest: grade(g.option("quality")),
        strongest: 0,
        now: now_ms(),
    };
    g.to_city()?;
    let mut tried = BTreeSet::new();
    let (mut won, mut looks) = (Vec::new(), 0);
    'fights: while done < most {
        g.s.forget()?;
        open_trucks(g)?;
        // The strength of the best heroes shows in the first fight; until then that of the farm's own escorts will do.
        let escort = g.s.last("train.data")["myTrainList"].as_array().into_iter().flatten().map(|t| int(&t["marchInfo"]["power"])).max();
        let known = g.today("strength").max(escort.unwrap_or(0));
        rules.strongest = if known > 0 { known / margin } else { g.state.power.unwrap_or(0) / 20 };
        rules.now = now_ms();
        let next = loop {
            g.s.pause(Duration::from_secs(1))?;
            if let Some(p) = prey(g.s.last("train.list"), &rules).into_iter().find(|p| !tried.contains(&p.id)) {
                break p;
            }
            if looks == 10 {
                g.remark("No other truck fits the rules now");
                break 'fights;
            }
            looks += 1;
            // Other trucks, for nothing.
            g.try_free((505, 50), &["train.list"], "Look at other trucks")?;
        };
        tried.insert(next.id);
        if !show(g, &next)? {
            g.to_city()?;
            continue 'fights;
        }
        let shot = g.look()?;
        const PLUNDER: Area = (120, 805, 145, 40);
        // Shows it on the map. It says which truck it is, so a misread number can't lead to the wrong one.
        let r = g.press_free(&shot, "Plunder!", PLUNDER, &["train.info.now"], "Go to a truck")?;
        if int(&r.params["train"]["uuid"]) != next.id {
            g.to_city()?;
            continue;
        }
        // The button's word can be hidden by names on the map.
        let map = g.wait_at_most(20, "the truck on the map", on_map)?;
        let ready = |s: &Shot| s.find("Fight", crate::marches::FIGHT).is_some();
        // The first time, the game explains something there.
        let mut line_up = g.open_when(&map, (270, 550), "the line-up for the fight", |s| ready(s) || s.says("Tap to close"))?;
        while line_up.says("Tap to close") {
            g.tap((270, 725))?;
            line_up = g.wait_for("the line-up for the fight", |s| ready(s) || s.says("Tap to close"))?;
        }
        let (fought, power) = g.fight("Plunder a truck", "train.attack", margin)?;
        let known = g.today("strength");
        g.count("strength", (power - known).max(0));
        if fought {
            let r = g.s.last("train.attack");
            done = int(&r["dailyRobCount"]);
            if r["isWin"] == true {
                won.push(next.quality);
                g.done.clear();
                g.achieved(format!("Plundered trucks: {}", list(&won)));
            } else {
                g.remark("Lost a fight for a truck");
                break;
            }
        }
        g.wait_for("the map", |s| s.place() == Place::World).or_else(|_| g.to_city())?;
    }
    Ok(())
}

/// Whether the map shows a truck that can be plundered.
fn on_map(s: &Shot) -> bool {
    s.find("Plunder", (220, 560, 100, 35)).is_some() || s.says("Cargo Left") && s.map_button().is_some_and(|(_, y)| (y - 550).abs() < 15)
}

/// The same digits, or one more or less: the picture beside the number is sometimes read as one.
fn nearly(a: &str, b: &str) -> bool {
    let (short, long) = if a.len() < b.len() { (a, b) } else { (b, a) };
    let mut rest = long.chars();
    short.len() >= 3 && long.len() - short.len() <= 1 && short.chars().all(|c| rest.any(|x| x == c))
}

/// Opens this truck's card. The arrows below go through all that are there.
fn show(g: &mut Game, p: &Prey) -> Result<bool> {
    const POWER: Area = (200, 655, 140, 34);
    let digits = |s: &str| s.chars().filter(char::is_ascii_digit).collect::<String>();
    let wanted = digits(&match p.power {
        n if n >= 1_000_000 => format!("{:.2}", n as f64 / 1e6),
        n => format!("{:.1}", n as f64 / 1e3),
    });
    let open = |s: &Shot| s.find("Share", (276, 805, 145, 40)).is_some();
    for at in [(180, 180), (345, 180), (365, 340), (175, 425), (390, 425), (190, 515), (360, 515), (200, 260)] {
        g.tap(at)?;
        if open(&g.look()?) {
            break;
        }
    }
    for _ in 0..14 {
        let shot = g.look()?;
        if !open(&shot) {
            return Ok(false);
        }
        if shot.lines_in(POWER).any(|l| nearly(&digits(&l.text), &wanted)) {
            return Ok(true);
        }
        g.tap((471, 762))?;
    }
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn leaves_the_right_trucks_alone() {
        let t = |id: i64, state: i64, abbr: &str, name: &str, quality: i64, power: i64, robbed: i64, left: i64| {
            json!({"uuid": id, "serverId": state, "abbr": abbr, "name": name, "quality": quality, "arriveTime": left * 60_000, "marchInfo": {"power": power, "robTimes": robbed}})
        };
        let trains = json!({"ls": [
            t(1, 7, "ABC", "neighbour", 5, 10, 0, 60),
            t(2, 8, "abc", "same alliance name", 5, 10, 0, 60),
            t(3, 8, "XYZ", "friend", 5, 10, 0, 60),
            t(4, 8, "PAL", "ally", 5, 10, 0, 60),
            t(5, 8, "XYZ", "too strong", 5, 101, 0, 60),
            t(6, 8, "XYZ", "robbed", 5, 10, 1, 60),
            t(7, 8, "XYZ", "nearly there", 5, 10, 0, 4),
            t(8, 8, "XYZ", "poor", 2, 10, 0, 60),
            t(9, 8, "", "good", 4, 100, 0, 60),
            t(10, 8, "XYZ", "best", 5, 90, 0, 60),
        ]});
        let r = Rules { home: Some(7), ours: "ABC".into(), skip: vec!["Friend".into(), " [pal]".into(), "".into()], lowest: 3, strongest: 100, now: 0 };
        assert_eq!(prey(&trains, &r).iter().map(|p| p.id).collect::<Vec<_>>(), [10, 9]);
        let r = Rules { home: None, ours: "ABC".into(), ..r };
        assert!(prey(&trains, &r).iter().all(|p| p.id != 1), "never the own alliance, whatever the state");
    }

    /// Real screenshots stay out of git, so this only runs where they exist.
    #[test]
    fn sees_a_truck_with_a_covered_button() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../research/screens");
        let shot = |n: &str| std::fs::read(dir.join(n)).ok().map(|png| super::Shot::new(png).unwrap());
        if let Some(truck) = shot("fail_vm2-plunder.png") {
            assert!(super::on_map(&truck) && !super::on_map(&shot("26_world.png").unwrap()));
        }
    }

    #[test]
    fn forgives_one_digit() {
        assert!(nearly("2458", "258") && nearly("3249", "13249") && nearly("302", "302"));
        assert!(!nearly("302", "320") && !nearly("50102", "502") && !nearly("30", "302"));
    }

    #[test]
    fn names_grades() {
        assert_eq!([(226, 123, 45), (52, 178, 89), (139, 159, 178)].map(grade_by_colour), [5, 2, 1]);
        assert_eq!((grade("s"), grade("D"), list(&[4, 5, 4])), (5, 1, "1 × S, 2 × A".into()));
    }
}

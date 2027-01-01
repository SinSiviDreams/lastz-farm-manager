//! Building and research: what a headquarters level needs, and starting the next upgrade.

use crate::actions::{agrees, held, Game};
use crate::base::{self, Building};
use crate::now_ms;
use crate::profile::Resource;
use crate::screen::{amount, Area, Shot};
use crate::state::FarmState;
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;
use std::time::Duration;

#[derive(Deserialize)]
struct Kind {
    name: String,
    /// Index = the level the building has; the row is about the upgrade to the next one.
    levels: Vec<Row>,
}

/// Seconds without any bonus, wood and food (as much of each), Zent, steel, and the building levels it needs.
#[derive(Deserialize)]
struct Row(i64, i64, i64, i64, Vec<(i64, i64)>);

/// From the game's own tables.
static TABLE: LazyLock<BTreeMap<i64, Kind>> =
    LazyLock::new(|| serde_json::from_str(include_str!("../data/buildings.json")).expect("the table is part of the program"));

/// Sophia's free speed-up: an upgrade shorter than this can be finished at once.
pub(crate) const FREE: i64 = 3 * 3600;
/// The same from Amelia for research.
const FREE_RESEARCH: i64 = 90 * 60;
const LAB_QUEUE: i64 = 6;

/// Highest level of each kind of building.
pub type Levels = BTreeMap<i64, i64>;

type Price = Vec<(Resource, i64)>;

impl Row {
    fn price(&self) -> Price {
        let all = [(Resource::Wood, self.1), (Resource::Food, self.1), (Resource::Zent, self.2), (Resource::Steel, self.3)];
        all.into_iter().filter(|(_, n)| *n > 0).collect()
    }

    fn allowed(&self, levels: &Levels) -> bool {
        self.4.iter().all(|(k, l)| !TABLE.contains_key(k) || levels.get(k).is_some_and(|have| have >= l))
    }
}

fn row(kind: i64, level: i64) -> Option<&'static Row> {
    TABLE.get(&kind)?.levels.get(level as usize)
}

pub fn name(kind: i64) -> &'static str {
    TABLE.get(&kind).map_or("?", |k| &k.name)
}

/// Everything there is a table for.
fn kinds() -> Vec<i64> {
    TABLE.keys().copied().collect()
}

pub fn levels(login: &Value) -> Levels {
    let mut out = Levels::new();
    for b in base::buildings(login, &kinds()) {
        let l = out.entry(b.kind).or_default();
        *l = b.level.max(*l);
    }
    out
}

/// Adds the upgrades needed to bring this kind of building to a level, in an order in which they can be done.
fn raise(kind: i64, to: i64, levels: &mut Levels, out: &mut Vec<(i64, i64)>) {
    while levels.get(&kind).copied().unwrap_or(0) < to {
        let level = levels.get(&kind).copied().unwrap_or(0);
        let Some(row) = row(kind, level) else { return };
        for &(k, l) in &row.4 {
            if k != kind {
                raise(k, l, levels, out);
            }
        }
        levels.insert(kind, level + 1);
        out.push((kind, level));
    }
}

/// The upgrades between the farm and its goal, as (kind, level it has before).
fn steps(levels: &Levels, headquarters: i64) -> Vec<(i64, i64)> {
    let mut out = Vec::new();
    raise(base::HEADQUARTERS, headquarters.min(30), &mut levels.clone(), &mut out);
    out
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Plan {
    pub goal: i64,
    pub upgrades: usize,
    /// The ones that can be started now, or are under way.
    pub next: Vec<String>,
    /// Buildings that have to be placed by hand first.
    pub missing: Vec<&'static str>,
    /// What all of it costs, and what of that the farm doesn't have.
    pub need: Vec<(&'static str, i64, i64)>,
    /// With all builders on it, day and night, and nothing missing.
    pub days: f64,
}

pub fn plan(s: &FarmState, goal: i64) -> Option<Plan> {
    if goal == 0 || s.levels.is_empty() {
        return None;
    }
    let steps = steps(&s.levels, goal);
    let mut need: BTreeMap<Resource, i64> = BTreeMap::new();
    let (mut seconds, mut longest) = (0.0, 0.0f64);
    for &(k, l) in &steps {
        let row = row(k, l)?;
        let t = (row.0 as f64 / s.build_speed.max(1.0) - FREE as f64).max(0.0);
        (seconds, longest) = (seconds + t, longest.max(t));
        for (r, n) in row.price() {
            *need.entry(r).or_default() += n;
        }
    }
    let builders = s.builders.as_ref().map_or(1, |b| b.total).max(1);
    let startable = |&&(k, l): &&(i64, i64)| s.levels.get(&k) == Some(&l) && row(k, l).is_some_and(|r| r.allowed(&s.levels));
    Some(Plan {
        goal,
        upgrades: steps.len(),
        next: steps.iter().filter(startable).map(|&(k, l)| format!("{} {}", name(k), l + 1)).collect(),
        missing: steps.iter().filter(|(k, _)| !s.levels.contains_key(k)).map(|(k, _)| name(*k)).collect::<BTreeSet<_>>().into_iter().collect(),
        need: need.iter().map(|(&r, &n)| (r.title(), n, (n - held(s, r).unwrap_or(0)).max(0))).collect(),
        days: (seconds / builders as f64).max(longest) / 86_400.0,
    })
}

struct Site {
    b: Building,
    busy: bool,
}

/// What else to build when there is no goal, or none of it can be started.
#[derive(Clone, Copy, PartialEq)]
enum Meanwhile {
    Nothing,
    Free,
    All,
}

#[derive(Debug, PartialEq)]
enum Pick {
    Build(usize),
    /// The next step of the goal waits for this much of these.
    Saving(i64, i64),
    Nothing,
}

fn pick(sites: &[Site], goal: i64, meanwhile: Meanwhile, speed: f64, affordable: &dyn Fn(&Price) -> bool) -> Pick {
    let mut have = Levels::new();
    for s in sites {
        let l = have.entry(s.b.kind).or_default();
        *l = s.b.level.max(*l);
    }
    let time = |b: &Building| row(b.kind, b.level).map_or(i64::MAX, |r| (r.0 as f64 / speed) as i64);
    let steps = steps(&have, goal);
    let mut ready: Vec<usize> = (0..sites.len())
        .filter(|&i| !sites[i].busy && row(sites[i].b.kind, sites[i].b.level).is_some_and(|r| r.allowed(&have)))
        .collect();
    ready.sort_by_key(|&i| time(&sites[i].b));
    let can_pay = |i: usize| row(sites[i].b.kind, sites[i].b.level).is_some_and(|r| affordable(&r.price()));
    let wanted: Vec<usize> = ready.iter().copied().filter(|&i| steps.contains(&(sites[i].b.kind, sites[i].b.level))).collect();
    if let Some(&i) = wanted.iter().find(|&&i| can_pay(i)) {
        return Pick::Build(i);
    }
    let price = |i: usize| row(sites[i].b.kind, sites[i].b.level).map(Row::price).unwrap_or_default();
    // While saving for the goal, only what hardly delays it.
    let saving = wanted.first().map(|&i| price(i));
    let trifle = |i: usize| {
        let Some(goal) = &saving else { return true };
        price(i).iter().all(|(r, n)| goal.iter().any(|(g, all)| g == r && n * 50 <= *all))
    };
    let fits = |i: usize| match meanwhile {
        Meanwhile::Nothing => false,
        Meanwhile::Free => time(&sites[i].b) < FREE,
        Meanwhile::All => true,
    };
    match (ready.iter().find(|&&i| fits(i) && trifle(i) && can_pay(i)), wanted.first()) {
        (Some(&i), _) => Pick::Build(i),
        (None, Some(&i)) => Pick::Saving(sites[i].b.kind, sites[i].b.level + 1),
        _ => Pick::Nothing,
    }
}

fn speed(login: &Value, effect: &str) -> f64 {
    1.0 + login["effect"][effect].as_f64().unwrap_or(0.0) / 100.0
}

pub fn build_speed(login: &Value) -> f64 {
    speed(login, "30070")
}

/// Rows of "has/needs", in the order they are shown.
fn needs(shot: &Shot, area: Area) -> Vec<(i64, i64)> {
    let mut rows: Vec<_> =
        shot.lines_in(area).filter_map(|l| l.text.split_once('/').and_then(|(h, n)| Some((l.y, amount(h)?, amount(n)?)))).collect();
    rows.sort();
    rows.into_iter().map(|(_, h, n)| (h, n)).collect()
}

const LEFT: Area = (105, 675, 165, 50);
const RIGHT: Area = (275, 675, 165, 50);

fn is_green(shot: &Shot, label: &str, area: Area) -> bool {
    shot.find(label, area).is_some_and(|l| shot.is_green(l))
}

/// The buttons in the list of what the lab works on, which can have several rows.
pub(crate) const QUEUE: Area = (300, 290, 185, 330);

/// Ends upgrades that are short enough for Sophia's free speed-up: a bubble with her face floats over them.
pub(crate) fn finish_free(g: &mut Game) -> Result<()> {
    let login = g.s.last("push.init.small").clone();
    let now = now_ms();
    for b in login["building_new"].as_array().into_iter().flatten() {
        let left = b["uT"].as_i64().unwrap_or(0) - now;
        // A little later than possible, so the bubble is surely there.
        if !(1..(FREE - 5) * 1000).contains(&left) {
            continue;
        }
        let Some(site) = base::buildings(&json!({"building_new": [b]}), &kinds()).pop() else { continue };
        g.to_city()?;
        let at = g.bring(site.bubble())?;
        // If nobody asked for help yet, that bubble comes first.
        for _ in 0..2 {
            match g.try_free(at, &["free.building.upgrade.finish", "al.call.help"], &format!("Finish {} for free", name(site.kind)))? {
                Some(r) if r.cmd == "al.call.help" => g.s.pause(Duration::from_secs(2))?,
                Some(_) => {
                    g.achieved(format!("Finished {} {} early, for free", name(site.kind), site.level + 1));
                    break;
                }
                None => break,
            }
        }
        close_level_up(g)?;
    }
    Ok(())
}

fn close_level_up(g: &mut Game) -> Result<()> {
    if let Ok(s) = g.wait_at_most(6, "", |s| s.says("Tap to close")) {
        let at = s.find("Tap to close", (0, 700, 540, 260)).map_or((270, 834), |l| l.centre());
        g.tap(at)?;
    }
    Ok(())
}

pub(crate) fn build(g: &mut Game) -> Result<()> {
    finish_free(g)?;
    let already = std::mem::take(&mut g.done);
    let result = start_upgrades(g);
    g.done.splice(0..0, already);
    result
}

fn start_upgrades(g: &mut Game) -> Result<()> {
    let login = g.s.last("push.init.small").clone();
    let now = now_ms();
    let keep: usize = g.option("keep").parse().unwrap_or(0);
    let goal: i64 = g.option("goal").parse().unwrap_or(0);
    let meanwhile = match g.option("meanwhile") {
        "nothing" => Meanwhile::Nothing,
        "all" => Meanwhile::All,
        _ => Meanwhile::Free,
    };
    let speed = build_speed(&login);
    let until = |uuid: i64| {
        let b = login["building_new"].as_array().and_then(|v| v.iter().find(|b| b["uuid"] == uuid));
        b.and_then(|b| b["uT"].as_i64()).unwrap_or(0)
    };
    let mut sites: Vec<Site> =
        base::buildings(&login, &kinds()).into_iter().filter(|b| b.level > 0).map(|b| Site { busy: until(b.uuid) > now, b }).collect();
    let builders = g.state.builders.as_ref().map_or(0, |b| b.total);
    let mut free = builders.saturating_sub(sites.iter().filter(|s| s.busy).count() + keep);
    let (mut finished, mut lost) = (BTreeMap::<i64, (i64, i64)>::new(), 0);
    let mut started = Vec::new();
    for _ in 0..12 {
        if free == 0 {
            break;
        }
        let i = match pick(&sites, goal, meanwhile, speed, &|p| p.iter().all(|(r, n)| g.may_spend(*r, *n))) {
            Pick::Build(i) => i,
            Pick::Saving(kind, level) => {
                let price = row(kind, level - 1).context("lost")?.price();
                let missing: Vec<_> = price.iter().filter(|(r, n)| !g.may_spend(*r, *n)).map(|(r, n)| format!("{:.1}M of {:.1}M {}", (g.has(*r) - g.keep(*r)).max(0) as f64 / 1e6, *n as f64 / 1e6, r.title())).collect();
                g.remark(format!("Saving for {} {level}: {}", name(kind), missing.join(", ")));
                break;
            }
            Pick::Nothing => break,
        };
        let Building { kind, uuid, level, ground } = sites[i].b.clone();
        let title = format!("{} {}", name(kind), level + 1);
        let dialog = |s: &Shot| s.says("Requirements") && s.find("Upgrade", RIGHT).is_some();
        let (mut shot, mut why) = (None, String::new());
        for again in [false, true] {
            if again { g.recentre()? } else { g.to_city()? };
            let mut at = match again {
                false => g.bring(ground)?,
                // Its menu may have been covered. At the edge of the base there is no more room than before.
                true => g.bring_where(ground, base::has_room).or_else(|_| g.recentre().and_then(|_| g.bring(ground)))?,
            };
            if again {
                // The bubble of the building in front can cover the middle, so this time the roof.
                at = (at.0 + 22, at.1 - 22);
            }
            match open_upgrade(g, at, &title, dialog) {
                Ok(mut s) => {
                    const NAME: Area = (120, 272, 300, 34);
                    if s.find(name(kind), NAME).is_some() || s.look_closer()? && s.find(name(kind), NAME).is_some() {
                        shot = Some(s);
                        break;
                    }
                    why = format!("Another building stood in the way of {title}");
                }
                Err(e) if e.to_string().starts_with("Waited for") => why = format!("The upgrade of {title} could not be opened"),
                Err(e) => return Err(e),
            }
        }
        let Some(shot) = shot else {
            // Something stands in front of it, or it is somewhere else than expected.
            if lost == 2 {
                bail!("{why}.");
            }
            g.remark(why);
            sites[i].busy = true;
            lost += 1;
            continue;
        };
        // Its price is known, too. Bonuses make it a little cheaper.
        let price = row(kind, level).context("lost")?.price();
        let shown = needs(&shot, (120, 490, 200, 125));
        let close = |n: i64| shown.iter().any(|(_, s)| (0.5..=1.02).contains(&(*s as f64 / n as f64)));
        if shown.is_empty() || !price.iter().all(|(_, n)| close(*n)) {
            bail!("The price of {title} is not the expected one, so it was not started.");
        }
        if shown.iter().any(|(have, need)| have < need) {
            g.remark(format!("The game says something is missing for {title}"));
            sites[i].busy = true;
            continue;
        }
        const REPLY: &[&str] = &["free.building.up.new"];
        let at_once = is_green(&shot, "Finish Now", LEFT);
        if !at_once && meanwhile == Meanwhile::Free && !steps_have(&sites, goal, kind, level) {
            sites[i].busy = true; // the table said it would be free, the game says it isn't
            continue;
        }
        let r = if at_once {
            g.press(&shot, "Finish Now", LEFT, REPLY, &format!("Upgrade to {title}, free at once"))?.params
        } else {
            g.press(&shot, "Upgrade", RIGHT, REPLY, &format!("Upgrade to {title}"))?.params
        };
        if r["buildInfo"]["uuid"].as_i64() != Some(uuid) {
            bail!("The game upgraded another building than {title}.");
        }
        for (r, n) in price {
            g.spend(r, n);
        }
        if at_once {
            sites[i].b.level += 1;
            let f = finished.entry(uuid).or_insert((kind, 0));
            f.1 = level + 1;
            close_level_up(g)?;
        } else {
            sites[i].busy = true;
            free -= 1;
            started.push(format!("Started {title}, {:.1} hours", hours_until(&r["buildInfo"]["uT"])));
            let before = g.done.len();
            ask_for_help(g, &sites[i].b)?;
            started.extend(g.done.drain(before..));
        }
        let mut done = BTreeMap::<String, usize>::new();
        for (k, l) in finished.values() {
            *done.entry(format!("{} {l}", name(*k))).or_default() += 1;
        }
        let done: Vec<_> = done.into_iter().map(|(what, n)| if n > 1 { format!("{n} × {what}") } else { what }).collect();
        g.done = (!done.is_empty()).then(|| format!("Upgraded at once: {}", done.join(", "))).into_iter().chain(started.clone()).collect();
    }
    Ok(())
}

/// Taps a building and the green circle in the menu that opens around it.
fn open_upgrade(g: &mut Game, at: (i32, i32), title: &str, dialog: impl Fn(&Shot) -> bool) -> Result<Shot> {
    let before = g.look()?;
    for _ in 0..2 {
        g.tap(at)?; // if there was something to collect, the first tap did only that
        if let Ok(menu) = g.wait_at_most(3, "", |s| s.upgrade_button().is_some()) {
            g.follow(&before, &menu);
            g.tap(menu.upgrade_button().context("lost")?)?;
            return g.wait_at_most(6, &format!("the upgrade of {title}"), dialog);
        }
    }
    bail!("Waited for the menu of {title}, but it did not appear.")
}

fn hours_until(t: &Value) -> f64 {
    (t.as_i64().unwrap_or(0) - now_ms()).max(0) as f64 / 3.6e6
}

/// Taps the handshake over a building where work has just begun.
fn ask_for_help(g: &mut Game, b: &Building) -> Result<()> {
    g.to_city()?;
    g.s.pause(Duration::from_secs(1))?;
    let at = g.bring(b.bubble())?;
    if g.try_free(at, &["al.call.help"], "Ask for help")?.is_some() {
        g.achieved("Asked the alliance for help");
    }
    Ok(())
}

fn steps_have(sites: &[Site], goal: i64, kind: i64, level: i64) -> bool {
    let mut have = Levels::new();
    for s in sites {
        let l = have.entry(s.b.kind).or_default();
        *l = s.b.level.max(*l);
    }
    steps(&have, goal).contains(&(kind, level))
}

pub(crate) fn research(g: &mut Game) -> Result<()> {
    let login = g.s.last("push.init.small").clone();
    let lab = base::buildings(&login, &[base::LAB]).pop();
    let mut idle = false;
    for q in login["queue_new"].as_array().into_iter().flatten().filter(|q| q["type"] == LAB_QUEUE) {
        let left = q["uT"].as_i64().unwrap_or(0) - now_ms();
        if left <= 0 {
            idle = true;
        } else if let Some(lab) = lab.as_ref().filter(|_| left < (FREE_RESEARCH - 5) * 1000) {
            g.to_city()?;
            let at = g.bring(lab.bubble())?;
            g.try_free(at, &["*science*"], "Finish the research for free")?;
            g.s.pause(Duration::from_secs(1))?;
            let now = g.s.last("push.init.small")["queue_new"].as_array().and_then(|v| v.iter().find(|n| n["uuid"] == q["uuid"]));
            if now.is_some_and(|n| n["uT"].as_i64().unwrap_or(0) <= now_ms()) {
                g.achieved("Finished the research early, for free");
                close_level_up(g)?;
                idle = true;
            }
        }
    }
    if !idle {
        return Ok(());
    }
    let city = g.to_city()?;
    // The game's own proposal, marked with an orange thumb.
    let tree = |s: &Shot| s.thumbs_up().is_some();
    let mut shot = g.open_when(&city, (30, 237), "the recommended research", |s| tree(s) || s.says("Research Queue"))?;
    // Finished research has to be collected in a list first.
    while !tree(&shot) {
        shot = g.wait_for("the lab's list", |s| tree(s) || ["Complete", "Research"].iter().any(|b| s.find(b, QUEUE).is_some()))?;
        if shot.find("Complete", QUEUE).is_some() {
            g.press(&shot, "Complete", QUEUE, &["queue.finish"], "Collect the finished research")?;
            g.achieved("Collected the finished research");
            shot = g.wait_for("the lab to be free", |s| tree(s) || s.find("Research", QUEUE).is_some())?;
        }
        if let Some(at) = shot.find("Research", QUEUE).map(|l| l.centre()) {
            shot = g.open_when(&shot, at, "the recommended research", tree)?;
        }
    }
    let (x, y) = shot.thumbs_up().context("lost")?;
    let dialog = |s: &Shot| s.says("Cost") && s.find("Research", RIGHT).is_some();
    let shot = g.open_when(&shot, (x + 42, y + 30), "the research", dialog)?;
    let title = shot.lines_in((205, 200, 250, 32)).next().map_or("a technology".into(), |l| l.text.clone());
    let mut price: Price = Vec::new();
    for (have, need) in needs(&shot, (120, 435, 200, 160)) {
        if have < need {
            g.remark(format!("Not enough for researching {title}"));
            return Ok(());
        }
        // Anything that isn't a resource is badges, which are for research only.
        let off = |r: &Resource| (g.has(*r) - have).abs() as f64 / have.max(1) as f64;
        price.extend(Resource::ALL.into_iter().filter(|r| agrees(g.has(*r), have)).min_by(|a, b| off(a).total_cmp(&off(b))).map(|r| (r, need)));
    }
    if price.is_empty() {
        bail!("The price of researching {title} could not be read.");
    }
    if !g.affordable(&price, &format!("Researching {title}")) {
        return Ok(());
    }
    let (label, area) = if is_green(&shot, "Finish Now", LEFT) { ("Finish Now", LEFT) } else { ("Research", RIGHT) };
    let r = g.press(&shot, label, area, &["science.research.new"], &format!("Research {title}"))?.params;
    for (r, n) in price {
        g.spend(r, n);
    }
    g.achieved(format!("Researching {title}, {:.1} hours", hours_until(&r["queue"]["uT"])));
    if let Some(lab) = lab.filter(|_| label == "Research") {
        ask_for_help(g, &lab)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn site(kind: i64, uuid: i64, level: i64) -> Site {
        Site { b: Building { kind, uuid, level, ground: (0, 0) }, busy: false }
    }

    #[test]
    fn plans_in_an_order_that_works() {
        let start = Levels::from([(base::HEADQUARTERS, 15)]);
        let steps = steps(&start, 17);
        let mut have = start;
        for (k, l) in &steps {
            assert_eq!(have.get(k).copied().unwrap_or(0), *l, "{} skips a level", name(*k));
            assert!(row(*k, *l).unwrap().allowed(&have), "{} {l} too early", name(*k));
            have.insert(*k, l + 1);
        }
        assert_eq!(steps.last(), Some(&(base::HEADQUARTERS, 16)));
        assert!(have[&base::LAB] >= 15);
        assert!(super::steps(&have, 17).is_empty());
    }

    #[test]
    fn saves_for_the_goal() {
        // A headquarters 15 needs lab 15 and riders 15 for level 16.
        let mut sites = vec![site(base::HEADQUARTERS, 1, 15), site(base::LAB, 2, 14), site(425_000, 3, 15), site(409_000, 4, 3)];
        assert_eq!(pick(&sites, 16, Meanwhile::All, 3.0, &|_| true), Pick::Build(1));
        assert_eq!(pick(&sites, 16, Meanwhile::All, 3.0, &|_| false), Pick::Saving(base::LAB, 15));
        let small = |p: &Price| p.iter().all(|(_, n)| *n < 1_000_000);
        assert_eq!(pick(&sites, 16, Meanwhile::Free, 3.0, &small), Pick::Build(3), "costs next to nothing");
        assert_eq!(pick(&sites, 16, Meanwhile::Nothing, 3.0, &small), Pick::Saving(base::LAB, 15));
        sites[1].busy = true;
        assert_eq!(pick(&sites, 16, Meanwhile::Free, 3.0, &|_| true), Pick::Build(3), "a small one while the lab is built");
        assert_eq!(pick(&sites, 16, Meanwhile::Nothing, 3.0, &|_| true), Pick::Nothing);
    }

    #[test]
    fn says_what_is_missing() {
        let mut s = FarmState { levels: [(base::HEADQUARTERS, 15), (base::LAB, 15), (425_000, 15)].into(), build_speed: 2.0, ..Default::default() };
        s.resources.wood = Some(1_000_000);
        let p = plan(&s, 16).unwrap();
        assert_eq!((p.upgrades, p.next.clone()), (1, vec!["Headquarters 16".to_string()]));
        assert!(p.need.contains(&("wood", 14_026_550, 13_026_550)));
        assert!((p.days - (98_715.0 / 2.0 - 10_800.0) / 86_400.0).abs() < 0.01);
        assert_eq!(plan(&s, 0), None);
    }
}

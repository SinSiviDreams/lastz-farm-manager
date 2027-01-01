//! Tasks that send troops across the world map: radar missions, zombies and gathering.

use crate::actions::{held, is_final, Game, ARROW, NO_HERO};
use crate::now_ms;
use crate::profile::Resource;
use crate::schedule::{game_minutes, weekday};
use crate::screen::{amount, Area, Place, Shot, RADAR};
use anyhow::{bail, Context, Result};
use std::time::Duration;

pub(crate) const MIN: i64 = 60_000;
/// Marches back within this time are waited for.
const SHORT: i64 = 7 * MIN;
/// The button under the thing that was tapped on the map.
pub(crate) const MENU: Area = (190, 480, 160, 300);
const SEARCH: (i32, i32) = (30, 776);
/// What the game centres the map on.
const CENTRE: (i32, i32) = (268, 462);
pub(crate) const MARCHED: &[&str] = &["world.march.formation.new", "world.march.change"];

impl Game<'_, '_> {
    pub(crate) fn fuel(&self) -> i64 {
        let now = self.s.last("push.formation.stamina.update.new")["stamina"].as_f64();
        now.map(|f| f as i64).or(self.state.fuel).unwrap_or(0)
    }

    /// Whether another attack fits the task's daily fuel limit. Attacks cost 8 to 16.
    fn fuel_left(&self) -> bool {
        const ATTACK: i64 = 16;
        let max: i64 = self.option("fuel").parse().unwrap_or(0);
        self.fuel() >= ATTACK && self.today("fuel") + ATTACK <= max
    }

    /// Waits for marches of ours that are nearly back, if none is free. Returns how many are free.
    pub(crate) fn free_marches(&mut self) -> Result<usize> {
        let Some(m) = &self.state.marches else { bail!("The game did not say which marches are free.") };
        loop {
            let now = now_ms();
            let idle = m.idle(now).saturating_sub(self.sent.iter().filter(|t| **t > now).count());
            let back = m.busy_until.iter().chain(&*self.sent).copied().filter(|t| *t > now).min();
            match back.filter(|t| idle == 0 && t - now < SHORT) {
                Some(t) => self.s.pause(Duration::from_millis((t - now) as u64 + 500))?,
                None => return Ok(idle),
            }
        }
    }

    pub(crate) fn to_world(&mut self) -> Result<Shot> {
        let shot = self.look()?;
        if shot.place() == Place::World {
            return Ok(shot);
        }
        let city = self.to_city()?;
        self.open_when(&city, crate::actions::HOME_TOGGLE, "the world map", |s| s.place() == Place::World)?;
        self.s.pause(Duration::from_secs(2))?;
        self.look()
    }

    /// The menu of what is in the middle of the map. It opens by itself, but not always.
    pub(crate) fn target(&mut self, buttons: &[&str]) -> Result<Shot> {
        let ready = |s: &Shot| buttons.iter().any(|b| s.find(b, MENU).is_some());
        for tries in 0..4 {
            if tries > 0 {
                self.tap(CENTRE)?;
            }
            if let Ok(shot) = self.wait_at_most(3, "", ready) {
                return Ok(shot);
            }
        }
        bail!("The target on the map did not open.")
    }

    /// Attacks the zombies whose menu is open. `false` if it is not easy, or there is no march for it.
    fn attack(&mut self, menu: &Shot, what: &str) -> Result<bool> {
        // Only bases can be scouted, and those are never attacked.
        if menu.find("Scout", (110, 480, 320, 300)).is_some() {
            return Ok(false);
        }
        let button = menu.find("Attack", MENU).map(|l| (l.centre().0, l.centre().1 - 28));
        let at = button.or(menu.map_button()).context("The Attack button is not there.")?;
        let fuel = self.fuel();
        if menu.says("Area Clearout") {
            self.open_when(menu, at, "the line-up for the fight", |s| s.find("Fight", FIGHT).is_some())?;
            if !self.fight(what, "user.fight.pve.monster", 2)?.0 {
                return Ok(false);
            }
        } else {
            if self.free_marches()? == 0 {
                return Ok(false);
            }
            // What the game suggests for it, against what the whole farm has. A march is about a quarter of that.
            let needed = menu.lines_in((110, 420, 320, 150)).find_map(|l| l.text.split_once("Power:").and_then(|(_, n)| amount(n)));
            let easy = needed.zip(self.state.power).is_some_and(|(n, power)| n < power / 20);
            let shot = self.open_when(menu, at, "the march screen", |s| s.find("March", MARCH).is_some())?;
            let mut shot = self.pick_squad(shot)?;
            if shot.squad_empty() {
                self.s.dev.back()?;
                self.no_troops();
                return Ok(false);
            }
            if !shot.says("Piece of Cake") && !(easy && menu.says("Defeat enemies to gather")) {
                self.s.dev.back()?;
                return Ok(false);
            }
            // Without this the troops stay where they are.
            if let Some(l) = shot.find("Auto Return", (170, 640, 110, 120)) {
                let tick = (l.x - 17, l.centre().1);
                let (r, g, _) = shot.colour(tick.0, tick.1);
                if g < 150 || g < r {
                    self.tap(tick)?;
                    shot = self.look()?;
                }
            }
            self.march(&shot, what, if easy && menu.says("Defeat enemies to gather") { 5 * MIN } else { 0 })?;
        }
        self.count("fuel", fuel - self.fuel());
        Ok(true)
    }

    /// A fight shown on the street, with heroes to choose. Only fought when that many times stronger.
    /// Returns whether it was, and the strength of the best heroes.
    pub(crate) fn fight(&mut self, what: &str, reply: &str, margin: i64) -> Result<(bool, i64)> {
        const OURS: Area = (120, 24, 115, 28);
        const THEIRS: Area = (325, 24, 95, 28);
        const LEFT: Area = (115, 895, 175, 42);
        for _ in 0..3 {
            // The game may line up the last heroes by itself, which takes a moment. A tap would take them out again, so
            // that their strength can't be read is not enough to go by.
            self.s.pause(Duration::from_secs(2))?;
            let shot = self.look()?;
            if shot.number(OURS).unwrap_or(0) > 0 || !shot.no_heroes() {
                break;
            }
            if let Some(all) = shot.find("Select All", LEFT) {
                self.tap(all.centre())?;
            } else {
                for x in [96, 183, 270, 357, 443] {
                    self.s.dev.tap(x, 700)?;
                    self.s.pause(Duration::from_millis(500))?;
                }
            }
        }
        // The number counts up.
        self.s.pause(Duration::from_secs(1))?;
        let ready = |s: &Shot| s.number(OURS).is_some_and(|n| n > 0) && s.number(THEIRS).is_some();
        let shot = self.wait_for("the strengths of both sides", ready)?;
        let (ours, theirs) = shot.number(OURS).zip(shot.number(THEIRS)).context("The strengths could not be read.")?;
        if ours < theirs * margin {
            self.tap(ARROW)?;
            return Ok((false, ours));
        }
        self.press(&shot, "Fight", FIGHT, &[reply], what)?;
        // The outcome is decided; this only skips the film.
        for _ in 0..12 {
            self.s.pause(Duration::from_secs(3))?;
            let shot = self.look()?;
            if let Some(l) = shot.find("Continue", (180, 770, 180, 60)) {
                self.tap(l.centre())?;
                return Ok((true, ours));
            }
            self.s.dev.tap(422, 799)?;
        }
        bail!("The fight did not end.")
    }

    pub(crate) fn no_troops(&mut self) {
        const WHY: &str = "Next to no troops at home, the others are out or wounded";
        if !self.remarks.iter().any(|r| r == WHY) {
            self.remark(WHY);
        }
    }

    /// On the march screen: takes squad 2, or else 3. The game itself offers squad 1 first, which is to stay at home as long
    /// as another one is there. Those that are out must not be touched, that would call them away from where they are.
    /// One without troops is passed over for the next.
    pub(crate) fn pick_squad(&mut self, mut shot: Shot) -> Result<Shot> {
        let home: Vec<i32> = [2, 3, 1].into_iter().filter(|i| shot.squad_home(*i)).collect();
        for squad in home {
            if !shot.squad_chosen(squad) {
                self.tap((501, 495 + 54 * (squad - 1)))?;
                shot = match self.wait_at_most(4, "", |s| s.squad_chosen(squad)) {
                    Ok(shot) => shot,
                    Err(_) => return self.look(),
                };
            }
            if !shot.squad_empty() {
                break;
            }
        }
        Ok(shot)
    }

    /// Presses March. The game asks first if a squad on its way back faster than usual would give that up, and if the way is
    /// long, as it is to an alliance's mine.
    pub(crate) fn press_march(&mut self, shot: &Shot, what: &str) -> Result<serde_json::Value> {
        Ok(self.press_asked(shot, "March", MARCH, &["March Speedup will become invalid", "will take over 20 mins"], MARCHED, what)?.params)
    }

    /// `stays`: how long gathering there takes, if the screen can't be read.
    fn march(&mut self, shot: &Shot, what: &str, stays: i64) -> Result<()> {
        // The second place is that for an alliance's mine.
        let time = |y| shot.lines_in((160, y, 80, 24)).find_map(|l| clock(&l.text));
        let gathering = time(625).or(time(580)).unwrap_or(stays);
        let r = self.press_march(shot, what)?;
        let time = |k: &str| r[k].as_i64().unwrap_or(0);
        let way = (time("endTime") - time("startTime")).max(0);
        self.sent.push(now_ms() + 2 * way + gathering + 15_000);
        Ok(())
    }
}

pub(crate) const FIGHT: Area = (215, 895, 245, 42);

/// "05:43:52" in milliseconds.
pub(crate) fn clock(text: &str) -> Option<i64> {
    // A clock's picture in front of it can look like a letter.
    let time = text.split_whitespace().last()?;
    let parts: Vec<i64> = time.split(':').map(|p| p.trim().parse().ok()).collect::<Option<_>>()?;
    (parts.len() == 3).then(|| (parts[0] * 3600 + parts[1] * 60 + parts[2]) * 1000)
}

pub(crate) const MARCH: Area = (210, 640, 145, 75);

pub(crate) fn radar(g: &mut Game) -> Result<()> {
    let Some(radar) = g.state.radar.clone() else { return Ok(()) };
    let missions = g.wants("missions") && radar.open > 0;
    if radar.finished == 0 && !missions {
        return Ok(());
    }
    // Claiming scores in the alliance duel on Monday and Friday.
    let scores = matches!(weekday(now_ms()), 0 | 4);
    let there = |s: &Shot| stored(s).is_some();
    let Some((city, at)) = g.side(&RADAR)? else {
        g.remark("This base shows no button for the radar");
        return Ok(());
    };
    let mut shot = g.open_when(&city, at, "the radar", there)?;
    if radar.finished > 0 {
        let (n, max) = stored(&shot).context("lost")?;
        const BUTTON: Area = (180, 885, 180, 60);
        if g.option("claim") == "now" || scores || max - n <= NEARLY_FULL {
            // While there are missions the game could finish at once for fuel, it offers only that.
            let quick = |s: &Shot| s.says_in("Quick Finish", BUTTON) || s.says_in("Can complete", (150, 850, 240, 40));
            shot = g.wait_for("the button to claim", |s| s.find("Claim All", BUTTON).is_some() || quick(s))?;
            if shot.find("Claim All", BUTTON).is_some() {
                // It is gold, but the only cost was doing the missions.
                g.press_free(&shot, "Claim All", BUTTON, &["receive.detect.event.reward*"], "Claim radar chests")?;
                g.achieved(format!("Claimed {} radar chests", radar.finished));
                g.dismiss_reward()?;
            } else {
                claim_one_by_one(g, there)?;
            }
        } else {
            g.remark(format!("Holding {} radar chests for {}", radar.finished, if weekday(now_ms()) < 4 { "Friday" } else { "Monday" }));
        }
    }
    if !g.wants("missions") {
        return Ok(());
    }
    // Those that were tried, so they are not tried again.
    let mut tried: Vec<(i32, i32)> = Vec::new();
    let (mut done, mut failed) = (0, 0);
    for _ in 0..16 {
        if !g.fuel_left() {
            break;
        }
        if !there(&g.look()?) {
            let Some((city, at)) = g.side(&RADAR)? else { break };
            g.open_when(&city, at, "the radar", there)?;
        }
        // News about allies' help covers some of it at first.
        g.s.pause(Duration::from_secs(2))?;
        shot = g.look()?;
        let near = |a: (i32, i32), b: (i32, i32)| (a.0 - b.0).abs() < 25 && (a.1 - b.1).abs() < 25;
        let pins = shot.white_icons(PINS).into_iter().chain(shot.ally_pins(PINS));
        let Some(pin) = pins.into_iter().find(|p| !tried.iter().any(|s| near(*s, *p))) else { break };
        tried.push(pin);
        g.tap(pin)?;
        const GO: Area = (180, 890, 180, 50);
        let Ok(card) = g.wait_at_most(3, "the mission", |s| s.find("GO", GO).is_some()) else { continue };
        let at = card.find("GO", GO).context("lost")?.centre();
        match mission(g, &card, at) {
            Ok(true) => {
                done += 1;
                g.done.retain(|d| !d.starts_with("Ran "));
                g.achieved(format!("Ran {done} radar mission{}", if done == 1 { "" } else { "s" }));
            }
            Ok(false) => {}
            // One that does not work is no reason to leave the others.
            Err(e) if failed == 0 && !is_final(&e) => {
                g.s.check_cancelled()?;
                failed += 1;
                g.remark(format!("One mission did not work: {e:#}"));
            }
            Err(e) => return Err(e),
        }
        g.s.pause(Duration::from_secs(1))?;
    }
    Ok(())
}

/// Taps each chest on the radar. New missions take their places, so it looks again after every one.
fn claim_one_by_one(g: &mut Game, there: impl Fn(&Shot) -> bool) -> Result<()> {
    let mut tried: Vec<(i32, i32)> = Vec::new();
    let mut claimed = 0;
    for _ in 0..40 {
        let shot = g.wait_for("the radar", &there)?;
        let near = |a: &(i32, i32), b: &(i32, i32)| (a.0 - b.0).abs() < 12 && (a.1 - b.1).abs() < 12;
        let Some(chest) = shot.radar_chests(PINS).into_iter().find(|c| !tried.iter().any(|t| near(t, c))) else { break };
        if g.try_free(chest, &["receive.detect.event.reward*"], "Claim a radar chest")?.is_none() {
            tried.push(chest);
            // It was something else, which may have opened.
            if !there(&g.look()?) {
                g.s.dev.back()?;
                g.s.pause(Duration::from_secs(1))?;
            }
            continue;
        }
        claimed += 1;
        g.done = vec![format!("Claimed {claimed} radar chest{}", if claimed == 1 { "" } else { "s" })];
        g.dismiss_reward()?;
    }
    if claimed == 0 {
        g.remark("The radar chests could not be claimed");
    }
    Ok(())
}

/// Runs the mission of this card. `false` if it is not one for a farm alone.
fn mission(g: &mut Game, card: &Shot, go: (i32, i32)) -> Result<bool> {
    g.open_when(card, go, "the world map", |s| s.place() == Place::World)?;
    g.s.pause(Duration::from_secs(2))?;
    // Rallies ("Team Up") and treasure need the alliance.
    let buttons = ["Attack", "Team Up", "Gather", "Help"];
    // The map can take long to load. A tap on it before the menu is there may open what stands next to the target.
    let _ = g.wait_at_most(8, "", |s| buttons.iter().any(|b| s.find(b, MENU).is_some()));
    let Ok(menu) = g.target(&buttons) else { return Ok(false) };
    // Every ally's base has a Help button, but only that of the ally in question is about the mission.
    let allies = helped(g.s.last("get.detect.info"));
    if menu.says("Kills") && place_in(&menu).is_some_and(|at| !allies.contains(&at)) {
        return Ok(false);
    }
    let fuel = g.fuel();
    let (label, reply) = if menu.says("Ruins Exploration") { ("Gather", "start.pick.garbage") } else { ("Help", "detect.event.help.start") };
    if menu.find(label, MENU).is_some() {
        // A round button without a price; what looks like gold beside its word is the map, such as the glow of a base.
        g.press_free(&menu, label, MENU, &[reply], "Run a radar mission")?;
        g.count("fuel", fuel - g.fuel());
        return Ok(true);
    }
    Ok(menu.find("Attack", MENU).is_some() && g.attack(&menu, "Run a radar mission")?)
}

/// Where the allies are that the radar's open missions ask to help.
fn helped(radar: &serde_json::Value) -> Vec<(i64, i64)> {
    let open = radar["events"].as_array().into_iter().flatten().filter(|e| e["state"] == 0);
    open.filter_map(|e| e["helpInfo"]["pointId"].as_i64()).map(|p| (p % 1000 - 1, p / 1000)).collect()
}

/// The place in the menu of a base: "(X:420 Y:328)".
fn place_in(menu: &Shot) -> Option<(i64, i64)> {
    menu.lines_in((300, 355, 135, 30)).find_map(|l| {
        let (x, y) = l.text.split_once(['Y', 'y'])?;
        let number = |s: &str| s.chars().filter(char::is_ascii_digit).collect::<String>().parse().ok();
        Some((number(x)?, number(y)?))
    })
}

const PINS: Area = (85, 225, 370, 400);
/// The radar finds 8 events every 8 hours. Chests are claimed on any day when there is no room for more than that.
const NEARLY_FULL: i64 = 8;

/// How many events the radar has stored, and how many it can.
fn stored(s: &Shot) -> Option<(i64, i64)> {
    s.fraction((30, 15, 90, 28))
}

/// Zombies are always the first thing in the search panel and those for rallies the second, whatever the season calls them.
const ZOMBIES: (i32, i32) = (124, 640);
pub(crate) const RALLIED: (i32, i32) = (252, 640);

pub(crate) fn open_search(g: &mut Game, what: (i32, i32)) -> Result<()> {
    let map = g.to_world()?;
    g.open_when(&map, SEARCH, "the search panel", |s| s.find("Search", SEARCH_BUTTON).is_some())?;
    // It opens with the last choice in view, which moves the others.
    g.s.dev.swipe((120, 640), (440, 640), 700)?;
    g.s.pause(Duration::from_secs(1))?;
    g.tap(what)
}

/// Some seasons ask for enough virus resistance: "490/990", what there is and what is needed. Not shown if it is enough.
pub(crate) fn resistance(menu: &Shot) -> Option<(i64, i64)> {
    menu.lines_in((110, 420, 320, 150)).find_map(|l| of(&l.text))
}

/// "Claims: 2/30"
pub(crate) fn of(text: &str) -> Option<(i64, i64)> {
    let (have, max) = text.split_once(':')?.1.split_once('/')?;
    Some((amount(have)?, amount(max)?))
}

/// Opens the search panel and picks what to look for.
fn search_for(g: &mut Game, name: &str) -> Result<()> {
    const TILES: Area = (62, 668, 416, 28);
    let map = g.to_world()?;
    g.open_when(&map, SEARCH, "the search panel", |s| s.find("Search", SEARCH_BUTTON).is_some())?;
    // It opens with the last choice in view, so the others can be on either side.
    g.s.dev.swipe((120, 640), (440, 640), 700)?;
    for _ in 0..4 {
        g.s.pause(Duration::from_secs(1))?;
        if let Ok(shot) = g.wait_at_most(1, name, |s| s.find_name(name, TILES).is_some()) {
            let at = shot.find_name(name, TILES).context("lost")?;
            return g.tap((at.0, at.1 - 45));
        }
        g.s.dev.swipe((400, 640), (180, 640), 900)?;
    }
    bail!("{name} is not in the search panel.")
}

const SEARCH_BUTTON: Area = (195, 895, 150, 40);

fn level(s: &Shot) -> Option<i64> {
    const SLIDER: Area = (100, 818, 340, 26);
    // Looked for by name as well, so that it is read again more closely if it was missed.
    s.find("Lv.", SLIDER);
    s.lines_in(SLIDER).find_map(|l| l.text.to_lowercase().replace(['l', 'i'], "1").split_once("v")?.1.trim_matches(['.', ' ', ',']).parse().ok())
}

/// Moves the level slider to `want`, or as far as it goes. Returns the level it shows.
pub(crate) fn set_level(g: &mut Game, want: i64) -> Result<i64> {
    const LESS: (i32, i32) = (127, 859);
    const MORE: (i32, i32) = (412, 859);
    let read = |g: &mut Game| g.wait_at_most(5, "", |s| level(s).is_some()).ok().and_then(|s| level(&s)).context("The level could not be read.");
    let mut now = read(g)?;
    for _ in 0..8 {
        let d = want - now;
        if d == 0 {
            break;
        }
        let at = if d > 0 { MORE } else { LESS };
        for _ in 0..d.abs().min(12) {
            g.s.dev.tap(at.0, at.1)?;
            g.s.pause(Duration::from_millis(120))?;
        }
        g.s.pause(Duration::from_millis(600))?;
        let next = read(g)?;
        if next == now {
            break;
        }
        now = next;
    }
    Ok(now)
}

/// Presses Search. `false` if nothing was found.
pub(crate) fn found(g: &mut Game) -> Result<bool> {
    let shot = g.look()?;
    let at = shot.find("Search", SEARCH_BUTTON).context("The Search button is not there.")?.centre();
    g.tap(at)?;
    Ok(g.wait_at_most(4, "the map", |s| s.place() == Place::World).is_ok())
}

/// The keys of the gathering shares, with what the search panel calls the place.
pub(crate) const GATHERED: [(Resource, &str, &str); 4] = [
    (Resource::Wood, "wood", "Lumberyard"),
    (Resource::Food, "food", "Farmland"),
    (Resource::Electricity, "electricity", "Power Plant"),
    (Resource::Zent, "zent", "Mining Zone"),
];

/// Presses Gather on the open menu and sends a squad. Returns how much it can carry, or nothing if there are no troops.
fn send_gathering(g: &mut Game, menu: &Shot, what: &str) -> Result<Option<f64>> {
    let at = menu.find("Gather", MENU).context("The Gather button is not there.")?.centre();
    let shot = g.open_when(menu, (at.0, at.1 - 28), "the march screen", |s| s.find("March", MARCH).is_some())?;
    let shot = g.pick_squad(shot)?;
    // A handful is not worth the way.
    if shot.squad_empty() {
        g.no_troops();
        return Ok(None);
    }
    let load = shot.number((255, 625, 80, 24)).or_else(|| shot.number((255, 580, 80, 24)));
    g.march(&shot, what, 120 * MIN)?;
    Ok(Some(load.unwrap_or(3_000_000) as f64))
}

/// Where the coordinates of the alliance's building in this row of the list are. Those that are not built have none.
fn building_place(list: &Shot, y: i32) -> Option<(i32, i32)> {
    let digits = |t: &str| t.chars().any(|c| c.is_ascii_digit());
    let is_place = |t: &str| t.contains('(') && t.split_once(',').is_some_and(|(x, y)| digits(x) && digits(y));
    list.lines_in((370, y - 14, 105, 28)).find(|l| is_place(&l.text)).map(|l| l.centre())
}

/// Whether the alliance's building in this row of the list is still being built.
fn under_construction(list: &Shot, y: i32) -> bool {
    list.find("Constructing", (195, y + 70, 140, 30)).is_some()
}

/// Sends a squad to the alliance's mine, the scarcer one if there are two. Returns which of the shares it is for and how
/// much it brings, or nothing if there is no such mine.
fn gather_at_mine(g: &mut Game, shares: &[(Resource, &str, i64)], have: &[f64]) -> Result<Option<(usize, f64)>> {
    const BUILDINGS: Area = (285, 665, 190, 60);
    const MINES: (i32, i32) = (130, 915);
    let mines = Place::Other("Alliance Mines".into());
    let alliance = g.alliance()?;
    let at = alliance.find("Alliance Buildings", BUILDINGS).map_or((408, 692), |l| l.centre());
    let mut list = g.open_when(&alliance, at, "the alliance's buildings", |s| s.place() == mines || s.says("Alliance Center"))?;
    if list.place() != mines {
        list = g.open_when(&list, MINES, "the alliance's mines", |s| s.place() == mines)?;
    }
    let row = |r: Resource| list.find(&format!("Alliance {}", r.title()), (200, 100, 180, 760)).map(|l| l.centre().1);
    let built = (0..shares.len()).filter_map(|i| Some((i, building_place(&list, row(shares[i].0)?)?)));
    let lack = |i: usize| have[i] / shares[i].2 as f64;
    let Some((i, at)) = built.min_by(|a, b| lack(a.0).total_cmp(&lack(b.0))) else {
        g.remark("The alliance has no mine at the moment");
        return Ok(None);
    };
    if row(shares[i].0).is_some_and(|y| under_construction(&list, y)) {
        g.remark("The alliance's mine is still being built");
        return Ok(None);
    }
    g.open_when(&list, at, "the world map", |s| s.place() == Place::World)?;
    g.s.pause(Duration::from_secs(2))?;
    let menu = g.target(&["Gather"])?;
    Ok(send_gathering(g, &menu, &format!("Gather {} at the alliance's mine", shares[i].0.title()))?.map(|load| (i, load)))
}

pub(crate) fn gather(g: &mut Game) -> Result<()> {
    let keep_free: usize = g.option("free").parse().unwrap_or(0);
    let lowest: i64 = g.option("level").parse().unwrap_or(4);
    let shares: Vec<_> = GATHERED.iter().map(|&(r, key, place)| (r, place, g.option(key).parse::<i64>().unwrap_or(0))).filter(|x| x.2 > 0).collect();
    let mut have: Vec<f64> = shares
        .iter()
        .map(|(r, _, _)| (held(g.state, *r).unwrap_or(0) + if g.option("balance") == "all" { g.elsewhere(*r) } else { 0 }) as f64)
        .collect();
    let mut nothing = vec![false; shares.len()];
    let mut missed = false;
    let (mut mine, mut at_mine) = (g.wants("alliance"), 0);
    // One has to be there when the Tyrant comes.
    let keep_free = if g.tyrant().is_some_and(|(from, _)| from - now_ms() < 4 * 60 * MIN) { keep_free.max(1) } else { keep_free };
    while g.free_marches()? > keep_free {
        if mine {
            match gather_at_mine(g, &shares, &have) {
                Ok(Some((i, load))) => {
                    at_mine += 1;
                    g.achieved_last("Gathering with", format!("Gathering with {at_mine} squad{} at the alliance's mine", if at_mine == 1 { "" } else { "s" }));
                    have[i] += load;
                    continue;
                }
                Ok(None) => {}
                Err(e) if !is_final(&e) => {
                    g.s.check_cancelled()?;
                    // A squad that is there already may be all the game allows.
                    if at_mine == 0 {
                        g.remark(format!("The alliance's mine could not be used: {e:#}"));
                    }
                }
                Err(e) => return Err(e),
            }
            // The rest gathers on the map.
            mine = false;
            continue;
        }
        // What there is least of, for its share.
        let lack = |i: &usize| have[*i] / shares[*i].2 as f64;
        let Some(i) = (0..shares.len()).filter(|i| !nothing[*i]).min_by(|a, b| lack(a).total_cmp(&lack(b))) else { break };
        let (resource, place, _) = shares[i];
        search_for(g, place)?;
        let mut lv = set_level(g, 99)?;
        while !found(g)? {
            if lv <= lowest {
                nothing[i] = true;
                break;
            }
            lv = set_level(g, lv - 1)?;
        }
        if nothing[i] {
            g.remark(format!("No free {place} of level {lowest} or higher nearby"));
            g.to_city()?;
            continue;
        }
        let what = format!("Gather {} at a level {lv} {place}", resource.title());
        let load = match g.target(&["Gather"]).and_then(|menu| send_gathering(g, &menu, &what)) {
            Ok(Some(load)) => load,
            Ok(None) => break,
            // The game may have sent the last squad to an ally's rally just then, or somebody else took the place.
            Err(e) if e.to_string() == NO_HERO => {
                g.remark(NO_HERO);
                break;
            }
            Err(e) if ["Waited for the march screen", "The target on the map"].iter().any(|w| e.to_string().starts_with(w)) => {
                if missed {
                    g.remark("No more squads could be sent; the game may have sent them to rallies");
                    break;
                }
                missed = true;
                continue;
            }
            Err(e) => return Err(e),
        };
        g.achieved(format!("Gathering {} at level {lv}", resource.title()));
        have[i] += load;
        g.s.pause(Duration::from_secs(1))?;
    }
    Ok(())
}

pub(crate) fn zombies(g: &mut Game) -> Result<()> {
    // What was found to be easy earlier today.
    let known = g.today("level");
    let mut want = match g.option("level").parse().unwrap_or(0) {
        0 if known > 0 => known,
        0 => 99,
        n => n,
    };
    let (mut kills, mut tries) = (0, 0);
    while g.fuel_left() && g.free_marches()? > 0 {
        open_search(g, ZOMBIES)?;
        let mut lv = set_level(g, want)?;
        while !found(g)? {
            if lv <= 1 {
                g.remark("No zombies found nearby");
                return Ok(());
            }
            lv = set_level(g, lv - 1)?;
        }
        let menu = g.wait_for("the zombies' menu", |s| s.says("Recommended Power"))?;
        if resistance(&menu).is_some_and(|(have, need)| have < need) || !g.attack(&menu, &format!("Attack level {lv} zombies"))? {
            tries += 1;
            if tries == 15 || lv == 1 {
                g.remark(format!("Level {lv} zombies are still too strong"));
                break;
            }
            want = lv - 1;
            continue;
        }
        g.count("level", lv - g.today("level"));
        kills += 1;
        g.done = vec![format!("Attacked zombies {kills} time{}, level {lv}", if kills == 1 { "" } else { "s" })];
        g.s.pause(Duration::from_secs(1))?;
    }
    Ok(())
}

/// Opens an event by the name of its tab in the Event Center; says whether there is one.
pub(crate) fn open_event(g: &mut Game, city: &Shot, name: &str) -> Result<bool> {
    let mut shot = g.open_when(city, EVENTS, "the Event Center", |s| s.says("Full Preparedness") || s.says(name))?;
    const TABS: Area = (75, 930, 465, 28);
    for swipes in 0.. {
        if let Some(tab) = shot.find_name(name, TABS) {
            g.tap((tab.0, tab.1 - 25))?;
            return Ok(true);
        }
        if swipes == 5 {
            break;
        }
        g.s.dev.swipe((450, 910), (150, 910), 700)?;
        g.s.pause(Duration::from_secs(1))?;
        shot = g.look()?;
        if shot.find_name(name, TABS).is_none() {
            shot.look_closer()?;
        }
    }
    Ok(false)
}

/// How many minutes after its start the Furylord leaves. It comes every 6 hours.
const FURYLORD_STAYS: i64 = 175;

pub(crate) fn furylord(g: &mut Game) -> Result<()> {
    let per_day: i64 = g.option("attacks").parse().unwrap_or(4);
    let here = |now: i64| game_minutes(now) % 360 < FURYLORD_STAYS;
    let mut attacks = 0;
    while here(now_ms()) && g.today("attacks") < per_day && g.fuel() >= 10 && g.free_marches()? > 0 {
        let city = g.to_city()?;
        if !open_event(g, &city, "Furylord")? {
            g.remark("The Furylord is not in the Event Center this week");
            break;
        }
        const GO: Area = (180, 775, 180, 55);
        // Without the button it is not there, or already beaten.
        let Ok(shot) = g.wait_at_most(4, "the Furylord", |s| s.find("GO", GO).is_some()) else { break };
        let go = shot.find("GO", GO).context("lost")?.centre();
        g.open_when(&shot, go, "the world map", |s| s.place() == Place::World)?;
        let menu = g.wait_for("the Furylord on the map", |s| s.says("Challenge Furylord"))?;
        // Two buttons, the right one attacks. Fire and smoke often hide their names.
        let attack = menu.find("Attack", MENU).map(|l| (l.centre().0, l.centre().1 - 28)).or(menu.map_button().map(|b| (308, b.1)));
        let at = attack.context("The Attack button is not there.")?;
        let Ok(line_up) = g.open_when(&menu, at, "the march screen", |s| s.find("March", MARCH).is_some()) else {
            // That is how the game says no once the day's attacks are used up, by hand for example.
            g.remark("The Furylord can't be attacked again today");
            g.count("attacks", per_day);
            break;
        };
        let line_up = g.pick_squad(line_up)?;
        if line_up.squad_empty() {
            g.no_troops();
            break;
        }
        g.march(&line_up, "Attack the Furylord", 60_000)?;
        g.count("attacks", 1);
        attacks += 1;
        g.done = vec![format!("Attacked the Furylord {attacks} time{}", if attacks == 1 { "" } else { "s" })];
        // The fight takes half a minute; a new personal record is then announced.
        let _ = g.wait_at_most(45, "", |s| s.says("New Record"));
        let shot = g.look()?;
        if let Some(l) = shot.find("Confirm", (195, 580, 150, 60)).filter(|_| shot.says("New Record")) {
            let at = l.centre();
            g.tap(at)?;
        }
    }
    Ok(())
}

pub(crate) const EVENTS: (i32, i32) = (503, 72);

#[cfg(test)]
mod tests {
    #[test]
    fn finds_the_ally_to_help() {
        let radar = serde_json::json!({"events": [{"state": 0, "helpInfo": {"pointId": 328421}}, {"state": 1, "helpInfo": {"pointId": 306423}}, {"state": 0}]});
        assert_eq!(super::helped(&radar), [(420, 328)]);
        let Ok(png) = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../research/screens/fail_vm3-help.png")) else { return };
        assert_eq!(super::place_in(&crate::screen::Shot::new(png).unwrap()), Some((420, 328)));
    }

    #[test]
    fn reads_a_level_that_was_missed() {
        let Ok(png) = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../research/screens/fail_vm5-level.png")) else { return };
        let mut shot = crate::screen::Shot::new(png).unwrap();
        assert!(super::level(&shot).is_some() || shot.look_closer().unwrap());
        assert_eq!(super::level(&shot), Some(41));
    }

    #[test]
    fn knows_the_way_to_a_mine() {
        let shot = |n: &str| crate::screen::Shot::new(std::fs::read(format!("{}/../research/screens/{n}.png", env!("CARGO_MANIFEST_DIR"))).ok()?).ok();
        let (Some(list), Some(march), Some(ask)) = (shot("alliance_mine_wood"), shot("mine_march"), shot("ask_long_march")) else { return };
        assert_eq!([132, 297].map(|y| super::building_place(&list, y).is_some()), [true, false]);
        assert_eq!((march.fraction((130, 500, 310, 150)), march.number((255, 580, 80, 24))), (Some((10, 2270)), Some(39_440)));
        assert!(march.squad_chosen(2) && march.squad_home(2) && ask.says("will take over 20 mins"));
        assert!(ask.find("Confirm", (90, 520, 175, 65)).is_some());
    }

    #[test]
    fn finds_the_alliances_buildings() {
        let shot = |n: &str| crate::screen::Shot::new(std::fs::read(format!("{}/../research/screens/{n}.png", env!("CARGO_MANIFEST_DIR"))).ok()?).ok();
        let (Some(centers), Some(mines)) = (shot("alliance_centers"), shot("alliance_mines_none")) else { return };
        assert_eq!([128, 328, 528].map(|y| super::building_place(&centers, y).is_some()), [true; 3]);
        assert_eq!([132, 297].map(|y| super::building_place(&mines, y)), [None, None]);
        assert_eq!(mines.find("Alliance Food", (200, 100, 180, 760)).map(|l| l.centre().1), Some(297));
        let (Some(site), Some(built)) = (shot("alliance_mine_constructing"), shot("alliance_mine_wood")) else { return };
        assert_eq!([&site, &built].map(|s| super::under_construction(s, 132)), [true, false]);
    }

    #[test]
    fn reads_clocks() {
        assert_eq!((super::clock("00:02:58"), super::clock("5h4m")), (Some(178_000), None));
        assert_eq!(super::clock("L 00:00:08"), Some(8_000));
    }
}

//! Everything the app can do in the game, one function per task. The rules they follow are in [`crate::actions`].

use crate::actions::{is_final, Alarm, Game, HOME_TOGGLE, SETTLE};
use crate::base;
use crate::marches;
use crate::missions;
use crate::shield;
use crate::{arena, growth, rallies, shop, speed, trucks};
use crate::now_ms;
use crate::profile::{Resource, TaskOptions};
use crate::screen::{Area, Place, Shot};
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Task {
    Help,
    Gifts,
    Donate,
    Collect,
    Freebies,
    Quests,
    Mail,
    Heal,
    Train,
    Shield,
    Radar,
    Bounties,
    Zombies,
    Gather,
    Furylord,
    Rallies,
    Lead,
    Trucks,
    Plunder,
    Arena,
    Recruit,
    Shop,
    Build,
    Research,
    Speedups,
}

impl Task {
    pub const ALL: [Task; 25] = [
        Task::Shield,
        Task::Collect,
        Task::Heal,
        Task::Speedups,
        Task::Train,
        Task::Build,
        Task::Research,
        Task::Help,
        Task::Gifts,
        Task::Donate,
        Task::Freebies,
        Task::Quests,
        Task::Mail,
        Task::Bounties,
        Task::Trucks,
        Task::Plunder,
        Task::Arena,
        Task::Recruit,
        Task::Shop,
        Task::Radar,
        Task::Rallies,
        Task::Lead,
        Task::Furylord,
        Task::Zombies,
        Task::Gather,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Task::Help => "Help alliance members",
            Task::Gifts => "Claim alliance gifts",
            Task::Donate => "Donate to alliance tech",
            Task::Collect => "Collect from the base",
            Task::Freebies => "Claim VIP and shop freebies",
            Task::Quests => "Claim finished tasks",
            Task::Mail => "Claim mail rewards",
            Task::Heal => "Heal troops",
            Task::Train => "Train troops",
            Task::Shield => "Shield for Saturday",
            Task::Radar => "Radar",
            Task::Bounties => "Bounty missions",
            Task::Zombies => "Hunt zombies",
            Task::Gather => "Gather resources",
            Task::Furylord => "Attack the Furylord",
            Task::Rallies => "Join rallies",
            Task::Lead => "Start rallies",
            Task::Arena => "Fight in the arena",
            Task::Recruit => "Recruit heroes",
            Task::Shop => "Buy in the alliance shop",
            Task::Speedups => "Use speed-ups for the events",
            Task::Build => "Upgrade buildings",
            Task::Research => "Research",
            Task::Trucks => "Send trucks",
            Task::Plunder => "Plunder trucks",
        }
    }

    /// What it does, in the user's words.
    pub fn about(self) -> &'static str {
        match self {
            Task::Help => "Presses Help All, for alliance credits.",
            Task::Gifts => "Claims all common and rare gifts.",
            Task::Donate => "Uses the free attempts on the tech the alliance leaders recommend, paid in resources. Never with diamonds.",
            Task::Collect => "Resources from all buildings, the idle reward and the free fuel at the headquarters.",
            Task::Freebies => "Daily VIP points and chest, everything marked Free in the time-limited and VIP shops, the free weekly chest in the alliance shop, and the chests of Full Preparedness and the alliance duel that have been reached.",
            Task::Quests => "Daily tasks with their chests, and side tasks.",
            Task::Mail => "Presses Claim All per kind of mail. That also marks them as read. Mail is never deleted.",
            Task::Heal => "Collects healed troops, heals all that are waiting and asks the alliance to help. Without speed-ups.",
            Task::Train => "Collects trained troops and trains the highest tier the farm has, as many as fit. Without speed-ups.",
            Task::Shield => "Raises an 8-hour shield 3.5 hours before the reset into Saturday if none is up, and a 24-hour one when it has 3 hours left. Uses shields from the bag, and can buy missing ones in the alliance shop up to two days before. Never costs diamonds. With scheduled checks on, it wakes the farm up at the right time, also in quiet hours.",
            Task::Radar => "Claims radar chests and runs the missions one march can do alone and the game calls easy. Rallies are left out.",
            Task::Bounties => "Claims finished missions, starts the best new ones with the heroes the game suggests, and assists allies.",
            Task::Zombies => "Attacks zombies until the day's fuel is used up, only if the game calls it easy. Shares marches with gathering: the higher priority goes first.",
            Task::Gather => "Sends every free march to gather what is scarcest, at the highest level the search finds.",
            Task::Furylord => "Attacks it while it is there: the first 3 hours after 00:00, 06:00, 12:00 and 18:00 game time. Costs 10 fuel and some wounded troops each time. Needs a check in that time.",
            Task::Arena => "The 5 free fights a day in the 3v3 arena, against the rival with most points who is weak enough. Only free looks for other rivals. Heroes only. Limit the game time to fight shortly before the reset.",
            Task::Recruit => "Uses recruitment tickets. One a day completes a daily task. Saved ones can be used on Thursday, when heroes score in both events. Never diamonds.",
            Task::Shop => "Buys with alliance points what is missing this week. 0 = don't buy. The free chest belongs to the freebies.",
            Task::Speedups => "Speeds up upgrades, research and training that are under way, at the times when that scores. With scheduled checks on, it wakes the farm up when such a time begins, except in quiet hours. Uses only speed-ups of the matching kind, never universal ones and never diamonds.",
            Task::Build => "Starts upgrades with free builders and asks the alliance to help. Upgrades short enough for the free speed-up are finished at once. With a goal, it works out what the headquarters level needs and builds that first; the farm's page shows the plan. Never hires builders, never speeds up for diamonds.",
            Task::Research => "Starts the technology the game recommends as soon as the lab is free, and asks the alliance to help.",
            Task::Trucks => "Unloads trucks that have arrived and sends new ones, 4 a day. Uses the free look for a better truck first, then tickets, never diamonds. If no good one comes, it sends what there is.",
            Task::Plunder => "Fights for trucks of players in other states, up to 4 a day, with heroes only: no troops are lost. Never those of the farm's own alliance. The players see who it was and may strike back.",
            Task::Lead => "Starts rallies on the big zombies, at the highest level the game calls easy for this farm alone, and on the Tyrant when the alliance's leaders let it come. A rally needs an ally to join, costs 16 fuel, and gets it back if nobody does. With scheduled checks on, it wakes the farm up for the Tyrant.",
            Task::Rallies => "Turns on the game's own Auto Team-Up, which joins the alliance's rallies for 12 hours, also while the farm is closed, and the offline participation for the Tyrant. Needs the first march to be free.",
        }
    }

    /// The options only this task has.
    pub fn choices(self) -> Vec<Choice> {
        match self {
            Task::Donate => vec![Choice { key: "leave", label: "Leave this many attempts", values: &[], usual: "0" }],
            Task::Collect => vec![
                yes_no("resources", "Resources"),
                yes_no("idle", "Idle reward"),
                Choice { key: "idle_hours", label: "Idle reward after (hours, full at 8)", values: &[], usual: "4" },
                yes_no("fuel", "Fuel"),
            ],
            Task::Freebies => vec![yes_no("vip", "VIP"), yes_no("shop", "Shop"), yes_no("alliance", "Alliance shop"), yes_no("events", "Chests of Full Preparedness and the duel")],
            Task::Quests => vec![yes_no("daily", "Daily tasks"), yes_no("side", "Side tasks"), yes_no("season", "Season tasks")],
            Task::Mail => vec![
                yes_no("system", "System"),
                yes_no("alliance", "Alliance"),
                yes_no("jungle", "Jungle"),
                Choice { key: "report", label: "Reports", values: YES_NO, usual: "no" },
            ],
            Task::Train => vec![yes_no("423000", "Shooters"), yes_no("424000", "Assaulters"), yes_no("425000", "Riders")],
            Task::Radar => vec![
                Choice { key: "claim", label: "Claim chests", values: &[("duel", "Monday and Friday, for the duel, or when nearly full"), ("now", "At every check")], usual: "duel" },
                yes_no("missions", "Run missions"),
                Choice { key: "fuel", label: "Fuel per day at most", values: &[], usual: "150" },
            ],
            Task::Bounties => vec![
                Choice { key: "rank", label: "Start missions of rank", values: &[("b", "B and better"), ("a", "A and better"), ("s", "S only")], usual: "b" },
                Choice { key: "tickets", label: "Refresh tickets per day", values: &[], usual: "0" },
                yes_no("assist", "Assist allies"),
            ],
            Task::Zombies => vec![
                Choice { key: "level", label: "Level (0 = the highest available)", values: &[], usual: "0" },
                Choice { key: "fuel", label: "Fuel per day at most", values: &[], usual: "150" },
            ],
            Task::Gather => vec![
                Choice { key: "alliance", label: "Alliance Building", values: &[("yes", "First, then the map"), ("no", "Never, only the map")], usual: "yes" },
                Choice { key: "balance", label: "Scarcest", values: &[("farm", "On this farm"), ("all", "On all farms together")], usual: "farm" },
                Choice { key: "wood", label: "Share of wood (0 = none)", values: &[], usual: "1" },
                Choice { key: "food", label: "Share of food", values: &[], usual: "1" },
                Choice { key: "electricity", label: "Share of electricity", values: &[], usual: "1" },
                Choice { key: "zent", label: "Share of Zent", values: &[], usual: "1" },
                Choice { key: "level", label: "Lowest level", values: &[], usual: "4" },
                Choice { key: "free", label: "Marches to keep free", values: &[], usual: "0" },
            ],
            Task::Furylord => vec![Choice { key: "attacks", label: "Attacks per day", values: &[], usual: "4" }],
            Task::Arena => vec![Choice { key: "margin", label: "Only when stronger by", values: &[("120", "20%"), ("150", "50%"), ("200", "100%")], usual: "150" }],
            Task::Recruit => vec![
                Choice { key: "daily", label: "Tickets each day", values: &[], usual: "1" },
                Choice { key: "saved", label: "Tickets on Thursday when they score twice", values: &[], usual: "0" },
            ],
            Task::Shop => vec![
                Choice { key: "tickets", label: "Recruitment tickets a week (up to 10)", values: &[], usual: "0" },
                Choice { key: "shield8", label: "8-hour shields (3)", values: &[], usual: "0" },
                Choice { key: "shield24", label: "24-hour shields (1)", values: &[], usual: "0" },
                Choice { key: "fragments", label: "Hero fragments (20)", values: &[], usual: "0" },
                Choice { key: "speedups", label: "1-hour speed-up chests (80)", values: &[], usual: "0" },
                Choice { key: "keep", label: "Alliance points to keep", values: &[], usual: "100000" },
            ],
            Task::Trucks => vec![
                Choice { key: "quality", label: "Wait for at least", values: GRADES, usual: "s" },
                Choice { key: "tickets", label: "Refresh tickets per day at most", values: &[], usual: "12" },
            ],
            Task::Plunder => vec![
                Choice { key: "plunders", label: "Trucks per day", values: &[], usual: "4" },
                Choice { key: "quality", label: "At least", values: GRADES, usual: "b" },
                Choice { key: "margin", label: "Only when this many times stronger", values: &[], usual: "2" },
                Choice { key: "own_state", label: "Own state too", values: YES_NO, usual: "no" },
                Choice { key: "skip", label: "Never these alliances or players, separated by commas", values: &[], usual: "" },
            ],
            Task::Speedups => vec![
                Choice { key: "building", label: "Hours a day for building", values: &[], usual: "0" },
                Choice { key: "research", label: "Hours a day for research", values: &[], usual: "0" },
                Choice { key: "training", label: "Hours a day for training", values: &[], usual: "0" },
                Choice { key: "when", label: "Only when it scores", values: &[("both", "In Full Preparedness and the duel at once"), ("duel", "In the duel"), ("always", "Always")], usual: "both" },
                Choice { key: "points", label: "Stop at this many duel points a day (0 = don't)", values: &[], usual: "0" },
            ],
            Task::Build => vec![
                Choice { key: "goal", label: "Headquarters level to reach (0 = no goal)", values: &[], usual: "0" },
                Choice { key: "meanwhile", label: "Beside the goal", values: &[("free", "Only upgrades that are finished at once"), ("all", "Everything, shortest first"), ("nothing", "Nothing")], usual: "free" },
                Choice { key: "keep", label: "Builders to keep free", values: &[], usual: "0" },
            ],
            Task::Lead => vec![
                Choice { key: "zombies", label: "Rallies on zombies per day", values: &[], usual: "15" },
                Choice { key: "level", label: "Level (0 = the highest that is easy)", values: &[], usual: "0" },
                Choice { key: "wait", label: "Time for allies to join", values: &[("1", "1 minute"), ("5", "5 minutes")], usual: "1" },
                yes_no("tyrant", "Rallies on the Tyrant"),
            ],
            Task::Rallies => vec![yes_no("tyrant", "Offline participation for the Tyrant")],
            Task::Shield => vec![
                yes_no("buy", "Buy missing shields with alliance points (6,000 and 20,000)"),
                Choice { key: "keep", label: "Alliance points to keep", values: &[], usual: "0" },
            ],
            Task::Help | Task::Gifts | Task::Heal | Task::Research => vec![],
        }
    }

    /// Sensible options to start from.
    pub fn usual(self) -> TaskOptions {
        let (every_mins, priority) = match self {
            Task::Help | Task::Donate => (0, 5),
            Task::Gifts => (180, 4),
            Task::Collect => (0, 9),
            Task::Heal | Task::Speedups => (0, 8),
            Task::Train => (0, 7),
            Task::Build | Task::Research => (0, 6),
            Task::Shield => (0, 10),
            Task::Radar => (0, 3),
            Task::Trucks => (0, 4),
            Task::Arena | Task::Recruit => (240, 2),
            Task::Shop => (720, 2),
            Task::Plunder => (240, 2),
            Task::Bounties => (0, 4),
            Task::Zombies => (0, 2),
            Task::Gather => (0, 1),
            Task::Furylord => (0, 3),
            Task::Rallies => (360, 2),
            Task::Lead => (0, 2),
            Task::Freebies | Task::Quests | Task::Mail => (240, 3),
        };
        TaskOptions { every_mins, priority, ..Default::default() }
    }

    /// Worth doing on a farm that only has to produce resources.
    pub fn fits_pure_farm(self) -> bool {
        !matches!(self, Task::Zombies | Task::Furylord | Task::Rallies | Task::Plunder | Task::Arena | Task::Recruit)
    }

    pub(crate) fn run(self, g: &mut Game) -> Result<()> {
        match self {
            Task::Help => help(g),
            Task::Gifts => gifts(g),
            Task::Donate => donate(g),
            Task::Collect => collect(g),
            Task::Freebies => freebies(g),
            Task::Quests => quests(g),
            Task::Mail => mail(g),
            Task::Heal => heal(g),
            Task::Train => train(g),
            Task::Shield => shield(g),
            Task::Radar => marches::radar(g),
            Task::Bounties => missions::bounties(g),
            Task::Zombies => marches::zombies(g),
            Task::Gather => marches::gather(g),
            Task::Furylord => marches::furylord(g),
            Task::Rallies => rallies::rallies(g),
            Task::Lead => rallies::lead(g),
            Task::Speedups => speed::speed_ups(g),
            Task::Build => growth::build(g),
            Task::Research => growth::research(g),
            Task::Trucks => trucks::send(g),
            Task::Arena => arena::arena(g),
            Task::Recruit => shop::recruit(g),
            Task::Shop => shop::alliance_shop(g),
            Task::Plunder => trucks::plunder(g),
        }
    }
}

/// An option of one task, described well enough for the settings screen to show it.
#[derive(Debug, Serialize)]
pub struct Choice {
    pub key: &'static str,
    pub label: &'static str,
    /// Allowed values and their names. Empty = a whole number, or words if the usual value is empty.
    pub values: &'static [(&'static str, &'static str)],
    pub usual: &'static str,
}

fn yes_no(key: &'static str, label: &'static str) -> Choice {
    Choice { key, label, values: YES_NO, usual: "yes" }
}

const GRADES: &[(&str, &str)] = &[("s", "S"), ("a", "A"), ("b", "B"), ("c", "C"), ("d", "D")];
const YES_NO: &[(&str, &str)] = &[("yes", "Yes"), ("no", "No")];

impl Task {
    /// The name used in settings and file names.
    pub fn key(self) -> String {
        serde_json::to_value(self).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default()
    }
}

const BOTTOM: Area = (120, 885, 300, 70);

fn help(g: &mut Game) -> Result<()> {
    let alliance = g.alliance()?;
    let shot = g.open(&alliance, "Help", (285, 500, 190, 70), "Help")?;
    if shot.find("Help All", BOTTOM).is_none() {
        return Ok(()); // the button is only there when somebody can be helped
    }
    let reply = g.press(&shot, "Help All", BOTTOM, &["al.help.all"], "Help all alliance members")?;
    let points = reply.params["helpPoint"].as_i64().unwrap_or(0);
    g.achieved(if points > 0 { format!("Helped everyone, {points} credits") } else { "Helped everyone".into() });
    Ok(())
}

fn gifts(g: &mut Game) -> Result<()> {
    let waiting = g.s.last("alliance.reward.list")["info"].as_array().map(|v| v.iter().filter(|x| x["receiveState"] == 0).count());
    if waiting == Some(0) {
        return Ok(());
    }
    let alliance = g.alliance()?;
    let mut shot = g.open(&alliance, "Alliance Gifts", (285, 570, 190, 80), "Alliance Gifts")?;
    let mut claimed = 0;
    for tab in ["Common", "Rare"] {
        const TABS: Area = (0, 330, 540, 50);
        let at = shot.find(tab, TABS).map(|l| l.centre()).with_context(|| format!("The {tab} tab is not there."))?;
        g.tap(at)?;
        shot = g.look()?;
        if shot.find("Claim All", BOTTOM).is_some() {
            let reply = g.press(&shot, "Claim All", BOTTOM, &["alliance.reward.allreceive"], "Claim all alliance gifts")?;
            claimed += reply.params["results"].as_array().map_or(0, Vec::len);
            shot = g.dismiss_reward()?;
        }
    }
    if claimed > 0 {
        g.achieved(format!("Claimed {claimed} gift{}", if claimed == 1 { "" } else { "s" }));
    }
    Ok(())
}

fn donate(g: &mut Game) -> Result<()> {
    let leave = g.option("leave").parse().unwrap_or(0);
    let mut left = g.s.last("al.science.refreshNum")["useNum"].as_i64().unwrap_or(0) - leave;
    if left <= 0 {
        return Ok(());
    }
    let techs = &g.s.last("science.data.refresh")["allianceScience"];
    let recommended = techs.as_array().and_then(|v| v.iter().find(|t| t["state"] == 1)).and_then(|t| t["scienceId"].as_i64());
    let Some(tech) = recommended else {
        g.remark("The alliance leaders recommend no tech at the moment");
        return Ok(());
    };
    let alliance = g.alliance()?;
    let mut shot = g.open(&alliance, "Alliance Techs", (70, 570, 190, 80), "Alliance Techs")?;
    let tab = ["Develop", "Combat", "Dominator"][(tech / 1_000_000 - 1).clamp(0, 2) as usize];
    let at = shot.find(tab, (0, 60, 540, 50)).map(|l| l.centre()).with_context(|| format!("The {tab} tab is not there."))?;
    g.tap(at)?;
    let mut thumb = None;
    for _ in 0..8 {
        shot = g.look()?;
        thumb = shot.thumbs_up();
        if thumb.is_some() {
            break;
        }
        g.s.dev.swipe((270, 750), (270, 350), 700)?;
        g.s.pause(SETTLE)?;
    }
    let (x, y) = thumb.context("The recommended tech was not found.")?;
    g.tap((x + 42, y + 30))?; // the thumb sits on the corner of the tech
    // The left button costs diamonds, the right one resources.
    const RIGHT: Area = (274, 640, 180, 95);
    shot = g.wait_for("the donation window", |s| s.find("Donate", RIGHT).is_some())?;
    let (mut times, mut credits) = (0, 0);
    while left > 0 {
        if !g.may_spend(Resource::Zent, 50) {
            break;
        }
        let r = g.press(&shot, "Donate", RIGHT, &["al.science.donate"], &format!("Donate {left} times"))?.params;
        let paid = Resource::from_code(r["resourceCostType"].as_i64().unwrap_or(0)).context("The donation was paid with something unexpected.")?;
        g.spend(paid, r["resourceCostValue"].as_i64().unwrap_or(0));
        if let Some((now, had)) = r["gold"].as_i64().zip(g.state.diamonds).filter(|(now, had)| now < had) {
            return Err(Alarm(format!("Donating brought the diamonds from {had} down to {now}.")).into());
        }
        times += 1;
        credits += r["contributeValue"].as_i64().unwrap_or(0);
        left = r["useNum"].as_i64().unwrap_or(0) - leave;
        g.done = vec![format!("Donated {times} time{}, {credits} contribution", if times == 1 { "" } else { "s" })];
        let (at, full) = (r["currentPro"].as_i64().unwrap_or(0), r["needPro"].as_i64().unwrap_or(0));
        if at >= full || r["donateAvailable"] != 1 {
            break; // this tech is finished; the rest can go to the next one at the next check
        }
        // Flying numbers cover the button for a moment.
        shot = g.wait_for("the donation button", |s| s.find("Donate", RIGHT).is_some())?;
    }
    Ok(())
}

/// The chest for idle rewards stands in the same place next to every headquarters.
const IDLE_CHEST: (i32, i32) = (260, 562);
const HQ_BUBBLE: (i32, i32) = (325, 335);

fn collect(g: &mut Game) -> Result<()> {
    let login = g.s.last("push.init.small").clone();
    g.to_city()?;
    if g.wants("resources") {
        if let Some(b) = base::producer(&login) {
            let at = g.bring(b.bubble())?;
            if g.try_free(at, &["user.res.syn.new.batch"], "Collect resources")?.is_some() {
                g.achieved("Collected resources");
            } else {
                g.to_city()?; // without a bubble, the tap opened the building
            }
        }
    }
    if g.wants("fuel") {
        // Two gifts share this bubble: one from a hero, one from the headquarters. One shows after the other.
        for _ in 0..2 {
            let at = g.bring(HQ_BUBBLE)?;
            let Some(r) = g.try_free(at, &["use.hero.effect.skill", "survival.get.energy"], "Collect fuel")? else { break };
            g.achieved(format!("{} fuel", r.params["addEnergy"].as_i64().unwrap_or(0)));
            g.s.pause(Duration::from_secs(4))?;
        }
        g.to_city()?;
    }
    if g.wants("idle") {
        let since = g.s.last("get.story.info")["startTime"].as_i64().unwrap_or(0);
        let hours: i64 = g.option("idle_hours").parse().unwrap_or(4);
        if now_ms() - since >= hours * 3_600_000 {
            let at = g.bring(IDLE_CHEST)?;
            g.tap(at)?;
            let reward = |s: &Shot| s.says("Idle Reward") && s.find("Collect", (180, 680, 180, 65)).is_some();
            // Sometimes the chest leads to the exploration first, with the reward behind a button there.
            const CLAIM: Area = (440, 680, 90, 40);
            let road = |s: &Shot| s.title() == "Area Exploration" && s.find("Claim", CLAIM).is_some();
            let mut shot = g.wait_for("the idle reward", |s| reward(s) || road(s))?;
            if !reward(&shot) {
                shot = g.open_when(&shot, (485, 699), "the idle reward", reward)?;
            }
            g.press(&shot, "Collect", (180, 680, 180, 65), &["receive.story.time.reward"], "Collect the idle reward")?;
            g.achieved("Collected the idle reward");
            g.dismiss_reward()?;
        }
    }
    Ok(())
}

fn freebies(g: &mut Game) -> Result<()> {
    let shown = |s: &Shot| s.says("Daily Freebies");
    g.to_city()?;
    g.tap((28, 113))?;
    let mut shot = g.wait_for("the VIP screen", shown)?;
    if g.wants("vip") {
        const POINTS: Area = (430, 215, 90, 30);
        const DAILY: Area = (385, 655, 120, 45);
        for (area, reply, what) in [(POINTS, "vip.add.login.score", "Daily VIP points"), (DAILY, "vip.get.every.day.reward", "Daily VIP chest")] {
            if shot.find("Claim", area).is_some() {
                g.press(&shot, "Claim", area, &[reply], what)?;
                g.achieved(what);
                g.dismiss_reward()?;
                shot = g.wait_for("the VIP screen", shown)?;
            }
        }
    }
    if g.wants("shop") {
        let at = shot.find("Shop", (430, 135, 90, 30)).map(|l| l.centre()).context("The VIP shop button is not there.")?;
        g.tap((at.0, at.1 - 18))?;
        const TABS: Area = (70, 915, 470, 40);
        for tab in ["VIP", "Time-Limited"] {
            shot = g.wait_for("the shop", |s| s.find(tab, TABS).is_some())?;
            let at = shot.find(tab, TABS).context("lost")?.centre();
            g.tap(at)?;
            // Below the banner, whose free button only draws new offers.
            const OFFERS: Area = (60, 310, 425, 200);
            shot = g.look()?;
            if shot.find("Free", (60, 175, 425, 330)).is_none_or(|l| tab == "Time-Limited" && l.centre().1 < OFFERS.1) {
                continue;
            }
            let area = if tab == "VIP" { (60, 175, 425, 330) } else { OFFERS };
            if shot.find("Free", area).is_some() {
                g.press(&shot, "Free", area, &["user.shop.buy.new"], &format!("Free item in the {tab} shop"))?;
                g.achieved(format!("Free item in the {tab} shop"));
                g.dismiss_reward()?;
            }
        }
    }
    if g.wants("alliance") {
        let alliance = g.alliance()?;
        // The badge on the Shop button is there as long as the week's chest is.
        if alliance.is_badge((240, 648, 36, 32)) {
            const CHEST: Area = (60, 495, 205, 45);
            let shot = g.open_when(&alliance, (194, 693), "the alliance shop", |s| s.says("Purchase limit refreshes"))?;
            if shot.find("Free", CHEST).is_some() {
                g.press(&shot, "Free", CHEST, &["new.al.shop.buy.usr"], "Free chest in the alliance shop")?;
                g.achieved("Free chest in the alliance shop");
                g.dismiss_reward()?;
            }
        }
    }
    if g.wants("events") {
        event_chests(g)?;
    }
    Ok(())
}

/// Chests for points that were reached in an event.
fn event_chests(g: &mut Game) -> Result<()> {
    // Of each event: its number, name and chests. One tap claims all that are reached.
    const PREPARED: (&str, &str, [(i32, i32); 3]) = ("60002", "Full Preparedness chest", [(127, 462), (269, 462), (411, 462)]);
    const MEDALS: (&str, &str, [(i32, i32); 3]) = ("60004", "Medal chest", [(267, 293), (361, 293), (455, 293)]);
    const DUEL: (&str, &str, [(i32, i32); 3]) = ("70000", "Duel chest", [(139, 412), (271, 412), (401, 412)]);
    // On Sunday the duel's screen shows how the week ended, without chests.
    let screens: [(_, &str, &str, &[_]); 2] =
        [(marches::EVENTS, "Calendar", "Calendar", &[PREPARED, MEDALS]), ((503, 208), "Today's Theme", "Total Score", &[DUEL])];
    for (button, sign, over, events) in screens {
        let city = g.to_city()?;
        if button == marches::EVENTS {
            // Another event can be in front of it.
            if !marches::open_event(g, &city, "Full Preparedness")? {
                continue;
            }
            g.wait_for(sign, |s| s.says(sign))?;
        } else {
            g.open_when(&city, button, sign, |s| s.says(sign) || s.says(over))?;
        }
        g.s.pause(Duration::from_secs(1))?;
        if !g.look()?.says(sign) {
            continue;
        }
        for (id, name, chests) in events {
            let event = g.s.last(&format!("hero.event.info.get {id}"))["eventList"][0].clone();
            if event["userScore"]["canRwdFlag"] != 1 {
                continue;
            }
            for at in chests {
                if g.try_free(*at, &["accept.personal.reward.batch"], &format!("Claim: {name}"))?.is_some() {
                    g.achieved(*name);
                    g.dismiss_reward()?;
                    break;
                }
                // An unreached chest shows what is in it; that goes away with a tap beside it.
                g.tap((270, 555))?;
            }
        }
    }
    Ok(())
}

/// Whether the Tasks screen has a tab for the season, which leaves less room for the others. The name of the tab in front is
/// dark and not read, but then the other one is.
pub(crate) fn season_tab(s: &Shot) -> Option<bool> {
    if s.find("Season", (280, 70, 115, 35)).is_some() {
        return Some(true);
    }
    s.find("Daily Tasks", (130, 70, 280, 35)).map(|l| l.centre().0 < 240)
}

fn quests(g: &mut Game) -> Result<()> {
    g.to_city()?;
    g.tap((28, 838))?;
    const MAIN: (i32, i32) = (75, 86);
    let shot = g.wait_for("the Tasks screen", |s| s.place() == Place::Other("Tasks".into()))?;
    let season = season_tab(&shot).or_else(|| g.wait_at_most(3, "", |s| season_tab(s).is_some()).ok().and_then(|s| season_tab(&s)));
    let season = season.unwrap_or(false);
    if g.wants("daily") {
        g.tap(if season { (203, 86) } else { (270, 86) })?;
        g.s.pause(Duration::from_secs(1))?;
        let shot = g.look()?;
        if shot.find("Claim All", BOTTOM).is_some() {
            let r = g.press(&shot, "Claim All", BOTTOM, &["receive.daily.task.and.stage.reward"], "Claim daily tasks")?.params;
            let n = r["tasks"].as_array().map_or(0, Vec::len);
            g.achieved(format!("Claimed {n} daily task{}", if n == 1 { "" } else { "s" }));
            g.dismiss_reward()?;
        }
    }
    if g.wants("side") {
        claim_each(g, MAIN, (365, 210, 100, 640), "side")?;
    }
    if season && g.wants("season") {
        claim_each(g, (338, 86), (365, 185, 100, 665), "season")?;
    }
    Ok(())
}

/// Claims the finished tasks on this tab, one at a time. They are at the top of the list.
fn claim_each(g: &mut Game, tab: (i32, i32), buttons: Area, kind: &str) -> Result<()> {
    g.tap(tab)?;
    let mut claimed = 0;
    for _ in 0..15 {
        g.s.pause(Duration::from_millis(800))?;
        let shot = g.look()?;
        if shot.find("Claim", buttons).is_none() {
            break;
        }
        g.press(&shot, "Claim", buttons, &["task.reward.get"], &format!("Claim a {kind} task"))?;
        claimed += 1;
        g.dismiss_reward()?;
    }
    if claimed > 0 {
        g.achieved(format!("Claimed {claimed} {kind} task{}", if claimed == 1 { "" } else { "s" }));
    }
    Ok(())
}

fn mail(g: &mut Game) -> Result<()> {
    let city = g.to_city()?;
    let mut shot = g.open_at(&city, (506, 780), "Mail")?;
    // Middle of each tab; the one in front has dark letters that are not always read.
    for (key, name, x) in [("system", "system", 315), ("alliance", "alliance", 226), ("jungle", "jungle", 135), ("report", "report", 46)] {
        if !g.wants(key) || !shot.is_badge((x - 10, 52, 50, 26)) {
            continue;
        }
        g.tap((x, 90))?;
        shot = g.look()?;
        let at = shot.find("Claim All", (360, 925, 130, 35)).map(|l| l.centre()).context("The Claim All button is not there.")?;
        // Mail without a reward gets no such answer.
        if let Some(r) = g.try_free((at.0, at.1 - 16), &["mail.reward.batch"], &format!("Claim {name} mail"))? {
            let n = r.params["goods"].as_array().map_or(0, Vec::len);
            g.achieved(format!("Claimed {name} mail ({n} kinds of items)"));
        }
        shot = g.dismiss_reward()?;
    }
    Ok(())
}

/// The queue of this building, and whether its work is over and waiting to be collected.
fn queue(login: &Value, building: i64) -> Option<(&Value, bool)> {
    let q = login["queue_new"].as_array()?.iter().find(|q| q["funcUuid"].as_i64() == Some(building))?;
    let end = q["uT"].as_i64().unwrap_or(0);
    Some((q, end > 0 && end < now_ms()))
}

pub(crate) fn running(q: &Value) -> bool {
    q["uT"].as_i64().unwrap_or(0) > now_ms()
}

/// The numbers are the troop's kind (hundreds) and its tier less one (the rest).
fn tier(army: i64) -> i64 {
    army % 100 + 1
}

fn train(g: &mut Game) -> Result<()> {
    let login = g.s.last("push.init.small").clone();
    // The hospital has an entry for every tier that is unlocked.
    let unlocked: Vec<i64> =
        login["hospital"].as_array().into_iter().flatten().filter_map(|a| a["armyId"].as_str()?.parse().ok()).collect();
    g.to_city()?;
    for camp in base::buildings(&login, &base::CAMPS) {
        let name = ["shooters", "assaulters", "riders"][base::CAMPS.iter().position(|c| *c == camp.kind).unwrap_or(0)];
        let Some((q, finished)) = queue(&login, camp.uuid) else { continue };
        if !g.wants(&camp.kind.to_string()) || running(q) {
            continue;
        }
        if finished {
            if !g.collect_finished(camp.bubble(), &format!("Collect {name}"))? {
                bail!("The finished {name} could not be collected.");
            }
            let n = q["itemObj"]["itemId"].as_str().and_then(|s| s.split(';').nth(1)).unwrap_or("");
            g.achieved(format!("Collected {n} {name}"));
            g.s.pause(Duration::from_secs(3))?;
        }
        let at = g.bring(camp.bubble())?;
        let mut shot = g.open_building(at, "Train", &format!("the training screen for {name}"), |s| s.find("Train", BUTTON).is_some())?;
        const PRICE: Area = (60, 590, 420, 50);
        if shot.prices(PRICE).is_empty() {
            // It can come up a little later than the button.
            shot = g.wait_for("the price of training", |s| !s.prices(PRICE).is_empty())?;
        }
        let prices = shot.prices(PRICE);
        if !prices.is_empty() && prices.iter().all(|(n, _)| *n == 0) {
            g.remark("The unit cap is reached, so no more can be trained. Upgrading the Military Center raises it");
            break;
        }
        if !best_tier(&shot) {
            let Some(better) = choose_best_tier(g)? else {
                g.remark(format!("The highest tier of {name} could not be chosen, so none were trained"));
                g.to_city()?;
                continue;
            };
            shot = better;
        }
        let price = g.price(&shot, PRICE, &[Resource::Food, Resource::Wood])?;
        if g.affordable(&price, &format!("Training {name}")) {
            let r = g.press(&shot, "Train", BUTTON, &["army.add"], &format!("Train {name}"))?.params;
            let item: Vec<i64> =
                r["queue"]["itemObj"]["itemId"].as_str().unwrap_or("").split(';').filter_map(|x| x.parse().ok()).collect();
            let &[army, count, ..] = item.as_slice() else {
                // It can refuse, close to the unit cap. Nothing is paid then.
                let why = r["errorCode"].as_str().map_or_else(|| r.to_string().chars().take(120).collect(), str::to_string);
                g.remark(format!("The game trained no {name}, perhaps because the unit cap is close (its answer: {why})"));
                g.to_city()?;
                continue;
            };
            for (resource, n) in price {
                g.spend(resource, n);
            }
            g.achieved(format!("Training {count} {name}, tier {}", tier(army)));
            if let Some(best) = unlocked.iter().filter(|a| *a / 100 == army / 100).max().filter(|b| **b > army) {
                g.remark(format!("Tier {} was offered although tier {} is unlocked", tier(army), tier(*best)));
            }
        }
        g.to_city()?;
    }
    Ok(())
}

const BUTTON: Area = (310, 885, 175, 40);

/// The button to train is blue while a lower tier than possible is chosen. Pressed then, the game asks whether that is
/// meant. It chooses one by itself if the farm has lower troops that can be promoted.
fn best_tier(s: &Shot) -> bool {
    s.find("Train", BUTTON).is_some_and(|b| s.is_green(b))
}

/// On the training screen, picks the highest tier that is unlocked.
fn choose_best_tier(g: &mut Game) -> Result<Option<Shot>> {
    // Those that are locked are grey.
    let unlocked = |s: &Shot, x: i32| {
        [-28, 28].iter().any(|dx| {
            let (r, g, b) = s.colour(x + dx, 762);
            r.max(g).max(b) - r.min(g).min(b) > 25
        })
    };
    // To the end of the row, where the highest are.
    for _ in 0..2 {
        g.s.dev.swipe((440, 800), (100, 800), 700)?;
        g.s.pause(SETTLE)?;
    }
    for _ in 0..3 {
        let shot = g.look()?;
        for x in [432, 335, 238, 141] {
            if unlocked(&shot, x) {
                g.tap((x, 789))?;
                if let Ok(s) = g.wait_at_most(2, "", best_tier) {
                    return Ok(Some(s));
                }
            }
        }
        g.s.dev.swipe((120, 800), (410, 800), 900)?;
        g.s.pause(SETTLE)?;
    }
    Ok(None)
}

fn heal(g: &mut Game) -> Result<()> {
    let login = g.s.last("push.init.small").clone();
    let hospitals = base::buildings(&login, &[base::HOSPITAL]);
    // Several hospitals share one queue, which belongs to one of them.
    let Some((bubble, q, finished)) = hospitals.iter().find_map(|h| queue(&login, h.uuid).map(|(q, f)| (h.bubble(), q, f))) else {
        return Ok(());
    };
    let waiting: i64 = login["hospital"].as_array().into_iter().flatten().filter_map(|a| a["dead"].as_i64()).sum();
    if running(q) && q["isHelped"] == 1 || !running(q) && !finished && waiting == 0 {
        return Ok(());
    }
    g.to_city()?;
    if finished {
        if !g.collect_finished(bubble, "Collect healed troops")? {
            bail!("The healed troops could not be collected.");
        }
        g.achieved("Collected healed troops");
        g.s.pause(Duration::from_secs(3))?;
    }
    let at = g.bring(bubble)?;
    if !running(q) && waiting > 0 {
        const BUTTON: Area = (345, 812, 130, 35);
        let ready = |s: &Shot| s.title() == "Hospital" && s.find("Heal", BUTTON).is_some();
        let shot = g.open_building(at, "Heal", "the hospital", ready)?;
        let price = g.price(&shot, (10, 725, 520, 40), &[Resource::Food, Resource::Wood])?;
        if !g.affordable(&price, "Healing") {
            return Ok(());
        }
        let r = g.press(&shot, "Heal", BUTTON, &["hospital.cure"], "Heal all wounded troops")?.params;
        for (resource, n) in price {
            g.spend(resource, n);
        }
        let n: i64 = r["hospitalArray"].as_array().into_iter().flatten().filter_map(|a| a["heal"].as_i64()).sum();
        g.achieved(format!("Healing {n} troops"));
        g.to_city()?;
        g.s.pause(Duration::from_secs(1))?;
    }
    if (running(q) || waiting > 0) && g.try_free(at, &["al.call.help"], "Ask for help")?.is_some() {
        g.achieved("Asked the alliance for help");
    }
    Ok(())
}

fn shield(g: &mut Game) -> Result<()> {
    let mut bag = g.state.items.clone();
    if g.wants("buy") {
        // Without a list of what is in the bag nothing is bought: it may be there already.
        for hours in bag.as_ref().map_or(vec![], |b| shield::missing(now_ms(), g.state.shield_until, b)) {
            match shop::buy_shield(g, hours) {
                Ok(true) => *bag.get_or_insert_default().entry(shield::item(hours)).or_default() += 1,
                Ok(false) => {}
                // One that is in the bag can go up all the same.
                Err(e) if !is_final(&e) && !g.s.dev.game_closed() => {
                    g.s.check_cancelled()?;
                    g.remark(format!("The {hours}-hour shield could not be bought: {e:#}"));
                }
                Err(e) => return Err(e),
            }
        }
    }
    let next = shield::next(now_ms(), g.state.shield_until, bag.as_ref());
    if next.at > now_ms() {
        return Ok(());
    }
    let name = format!("{}h Peace Shield", next.hours);
    if !next.owned {
        g.remark(format!("A shield is due, but there is no {name} in the bag"));
        return Ok(());
    }
    let city = g.to_city()?;
    g.open_when(&city, HOME_TOGGLE, "the world map", |s| s.place() == Place::World)?;
    g.s.pause(Duration::from_secs(2))?;
    // The map opens with the own base in the middle.
    g.tap((266, 460))?;
    const BUFF: Area = (270, 598, 80, 32);
    let menu = g.wait_for("the menu of the own base", |s| s.find("Buff", BUFF).is_some())?;
    let list = g.open_at(&menu, (308, 588), "Formation")?;
    const ENTRY: Area = (165, 280, 270, 40);
    const ROWS: Area = (150, 535, 190, 260);
    let entry = list.find("Peace Shield", ENTRY).map(|l| l.centre()).context("The Peace Shield entry is not there.")?;
    let shot = g.open_when(&list, entry, "the list of shields", |s| s.find(&name, ROWS).is_some())?;
    let y = shot.find(&name, ROWS).context("lost")?.centre().1;
    // Shields the farm doesn't own can be bought in the same place, for diamonds.
    let button: Area = (350, y - 6, 105, 48);
    let owned = shot.number_after("Owned", (150, y + 18, 150, 35));
    if shot.says_in("Purchase", button) || owned.is_none_or(|n| n < 1) {
        bail!("The game says there is no {name} to use.");
    }
    const REPLIES: &[&str] = &["item.use", "push.item.del", "push.item.update"];
    // While another one is up: "Further activation will replace the current one. Continue?"
    g.press_asked(&shot, "Use", button, &["replace the current one"], REPLIES, &format!("Raise the {name}"))?;
    g.wait_for("the shield to be active", |s| s.says("Buff Info") && s.find("Inactive", (395, 185, 80, 28)).is_none())?;
    g.shield_raised(now_ms() + next.hours * 3_600_000);
    g.achieved(format!("Raised the {name}"));
    Ok(())
}

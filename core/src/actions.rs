//! Doing things in the game: pressing its buttons, and believing only what the server answers.
//!
//! Rules every task follows, enforced here:
//! - Moving between screens is checked on a screenshot after each tap.
//! - A button is pressed only through [`Game::press`], which needs the button's own words on the screen, and counts as
//!   done only when the server sends the expected reply.
//! - When rehearsing, `press` stops just short of pressing.
//! - Diamonds may not go down. If they do, the farm is stopped until the user looks at it.

use crate::base;
use crate::now_ms;
use crate::refresh::InUse;
use crate::profile::{Mode, Profile, Resource, TaskOptions};
use crate::screen::{not_responding, Area, Place, Shot, SideButton, ANYWHERE, TRUCKS};
use crate::session::Session;
use crate::sfs::Message;
use crate::state::FarmState;
use crate::tasks::Task;
use crate::store::{Entry, Store};
use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Outcome {
    Done,
    /// Rehearsed: everything was in place, and the button was left alone.
    Ready,
    Nothing,
    Failed,
}

/// Not a failure: the rehearsal reached the button.
#[derive(Debug)]
struct Rehearsed(String);
impl std::fmt::Display for Rehearsed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for Rehearsed {}

/// Whether a task has to end with this, rather than go on with the next thing it can do.
/// The game does not send a squad off that has a place for a hero left.
pub(crate) const NO_HERO: &str = "The squad has an empty place for a hero, so the game did not send it.";

pub(crate) fn is_final(e: &anyhow::Error) -> bool {
    e.is::<Rehearsed>() || e.is::<Alarm>()
}

/// Something is wrong enough that nothing more may be pressed on this farm until the user has looked.
#[derive(Debug)]
pub(crate) struct Alarm(pub String);
impl std::fmt::Display for Alarm {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for Alarm {}

/// The game shut down by itself in the middle of a task, as it sometimes does. Logging in again is all that helps.
#[derive(Debug)]
pub(crate) struct GameClosed;
impl std::fmt::Display for GameClosed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("The game closed by itself.")
    }
}
impl std::error::Error for GameClosed {}

const SHIELDED: &str = "shield until";
const TYRANT_FROM: &str = "tyrant from";
const TYRANT_UNTIL: &str = "tyrant until";
/// The alliance duel in the server's list of events.
const DUEL: &str = "110030";
/// The way back at the bottom left of many screens.
pub(crate) const ARROW: (i32, i32) = (38, 913);
pub(crate) const HOME_TOGGLE: (i32, i32) = (492, 930);
pub(crate) const SETTLE: Duration = Duration::from_millis(1200);

pub struct Game<'g, 's> {
    pub s: &'g mut Session<'s>,
    pub state: &'g FarmState,
    pub profile: &'g Profile,
    task: Task,
    options: &'g TaskOptions,
    mode: Mode,
    /// How far the ground of the base was moved since login.
    view: &'g mut base::Tiles,
    say: &'g dyn Fn(&str),
    /// What was achieved by the task now running.
    pub done: Vec<String>,
    pub(crate) remarks: Vec<String>,
    /// What the farm has, as of the last answer that said so, also one to an earlier task.
    stock: &'g mut BTreeMap<Resource, i64>,
    spent: BTreeMap<Resource, i64>,
    /// Spent earlier today, for the daily limits.
    spent_today: BTreeMap<Resource, i64>,
    /// When the marches sent since login will be back.
    pub(crate) sent: &'g mut Vec<i64>,
    tally: &'g mut Tally,
    /// What the other farms have together.
    elsewhere: &'g BTreeMap<Resource, i64>,
}

/// What was used up during one game day, for limits that are not about resources: fuel, tickets.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Tally {
    day: i64,
    used: BTreeMap<String, i64>,
}

impl Tally {
    fn load(store: &Store, vm: u32, day: i64) -> Result<Self> {
        let mut t: Tally = store.note(&Self::name(vm))?.unwrap_or_default();
        if t.day != day {
            t.day = day;
            // Times that are still to come outlast the day; so does the end of what was yesterday.
            t.used.retain(|key, n| [SHIELDED, TYRANT_FROM, TYRANT_UNTIL].contains(&key.as_str()) && *n > day - 86_400_000);
        }
        Ok(t)
    }

    fn name(vm: u32) -> String {
        format!("used {vm}")
    }

    fn tyrant(&self) -> Option<(i64, i64)> {
        self.used.get(TYRANT_FROM).copied().zip(self.used.get(TYRANT_UNTIL).copied())
    }
}

/// When the Tyrant comes to this farm's alliance and leaves, if its leaders have set a time.
pub(crate) fn tyrant(store: &Store, vm: u32) -> Result<Option<(i64, i64)>> {
    Ok(store.note::<Tally>(&Tally::name(vm))?.and_then(|t| t.tyrant()))
}

impl Game<'_, '_> {
    /// The value of one of the task's own options.
    pub fn option(&self, key: &str) -> &str {
        let usual = || self.task.choices().into_iter().find(|c| c.key == key).map_or("", |c| c.usual);
        self.options.own.get(key).map_or_else(usual, String::as_str)
    }

    pub(crate) fn today(&self, what: &str) -> i64 {
        self.tally.used.get(&format!("{} {what}", self.task.key())).copied().unwrap_or(0)
    }

    pub(crate) fn count(&mut self, what: &str, n: i64) {
        *self.tally.used.entry(format!("{} {what}", self.task.key())).or_default() += n;
    }

    /// Remembers a shield raised just now; the farm's state only knows about it after the next login.
    pub(crate) fn shield_raised(&mut self, until: i64) {
        self.tally.used.insert(SHIELDED.into(), until);
    }

    pub(crate) fn tyrant(&self) -> Option<(i64, i64)> {
        self.tally.tyrant()
    }

    pub(crate) fn set_tyrant(&mut self, from: i64, until: i64) {
        self.tally.used.extend([(TYRANT_FROM.into(), from), (TYRANT_UNTIL.into(), until)]);
    }

    pub(crate) fn shielded(&self) -> bool {
        self.state.shield_until.max(self.tally.used.get(SHIELDED).copied()).is_some_and(|t| t > now_ms())
    }

    pub(crate) fn elsewhere(&self, r: Resource) -> i64 {
        self.elsewhere.get(&r).copied().unwrap_or(0)
    }

    pub fn wants(&self, key: &str) -> bool {
        self.option(key) == "yes"
    }

    pub fn look(&mut self) -> Result<Shot> {
        for _ in 0..25 {
            self.s.listen(Duration::ZERO)?;
            self.s.dev.close_ads();
            let shot = Shot::new(self.s.dev.screenshot_png()?)?;
            if let Some(wait) = not_responding(&shot.lines) {
                self.s.dev.tap(wait.0, wait.1)?;
                self.s.pause(Duration::from_secs(3))?;
            } else if let Some(at) = shot.announcement() {
                self.tap(at)?;
            } else {
                return Ok(shot);
            }
        }
        bail!("The game stopped responding, or something covers it.")
    }

    /// A tap that only moves between screens or closes something.
    pub fn tap(&mut self, at: (i32, i32)) -> Result<()> {
        self.s.dev.tap(at.0, at.1)?;
        self.s.pause(SETTLE)
    }

    /// Looks until `ok` says the screen is right.
    pub fn wait_for(&mut self, what: &str, ok: impl Fn(&Shot) -> bool) -> Result<Shot> {
        self.wait_at_most(10, what, ok)
    }

    pub(crate) fn wait_at_most(&mut self, seconds: u64, what: &str, ok: impl Fn(&Shot) -> bool) -> Result<Shot> {
        let end = Instant::now() + Duration::from_secs(seconds);
        loop {
            let mut shot = self.look()?;
            if ok(&shot) || shot.look_closer()? && ok(&shot) {
                return Ok(shot);
            }
            if Instant::now() > end {
                bail!("Waited for {what}, but it did not appear.");
            }
            self.s.pause(Duration::from_millis(500))?;
        }
    }

    /// After the login, news can come up one after another, some seconds apart. This waits until the base stays in view.
    /// If it doesn't, the first task will say why.
    fn settle(&mut self) {
        for _ in 0..5 {
            let _ = self.to_city().and_then(|_| self.s.pause(Duration::from_secs(3)));
            if self.look().is_ok_and(|s| s.place() == Place::City) {
                return;
            }
        }
    }

    /// From wherever the game is, back to the base with nothing covering it.
    pub fn to_city(&mut self) -> Result<Shot> {
        for _ in 0..12 {
            let shot = self.look()?;
            match (shot.place(), shot.close_button()) {
                // Pop-ups darken the rest, so its corner would not be readable under one. What looks like their button here
                // is a bubble of the base: the red one with crossed swords, for example.
                (Place::City, _) => return Ok(shot),
                (Place::ExitDialog, _) => {
                    let cancel = shot.find("Cancel", ANYWHERE).map(|l| l.centre()).context("The exit question has no Cancel.")?;
                    self.tap(cancel)?;
                }
                (Place::World, _) => {
                    self.tap(HOME_TOGGLE)?;
                    // The game then shows the base as it does after login.
                    *self.view = (0.0, 0.0);
                }
                (_, Some(x)) => self.tap(x)?,
                _ if shot.find("Tap to close", (150, 800, 240, 150)).is_some() => self.tap((270, 916))?,
                _ => {
                    self.s.dev.back()?;
                    self.s.pause(SETTLE)?;
                    if self.s.dev.game_closed() {
                        return Err(GameClosed.into());
                    }
                    // Some screens only close by their own arrow.
                    let now = self.look()?;
                    if now.place() == shot.place() {
                        if now.has_arrow() {
                            self.tap(ARROW)?;
                        } else if let Some(cross) = now.cross() {
                            self.tap(cross)?;
                        }
                    }
                }
            }
        }
        bail!("The way back to the base was not found.")
    }

    /// The base with this button at its left, and where that is. Nothing if this base does not have it now; that takes seeing
    /// the others without it twice, because news can cover the base at any time.
    pub(crate) fn side(&mut self, icon: &SideButton) -> Result<Option<(Shot, (i32, i32))>> {
        let mut without = 0;
        for _ in 0..4 {
            self.to_city()?;
            if let Ok(shot) = self.wait_at_most(4, "", |s| s.place() == Place::City && s.side_button(icon).is_some()) {
                let at = shot.side_button(icon).context("lost")?;
                return Ok(Some((shot, at)));
            }
            let shot = self.look()?;
            without += (shot.place() == Place::City && shot.side_button(&TRUCKS).is_some()) as i32;
            if without == 2 {
                return Ok(None);
            }
        }
        bail!("The buttons at the left of the base could not be seen.")
    }

    /// Goes to the world map and back. That puts the base exactly where it was after login, however far off the count of
    /// its movements is by now.
    pub(crate) fn recentre(&mut self) -> Result<Shot> {
        let city = self.to_city()?;
        self.open_when(&city, HOME_TOGGLE, "the world map", |s| s.place() == Place::World)?;
        self.s.pause(Duration::from_secs(1))?;
        self.to_city()?;
        self.s.pause(Duration::from_secs(1))?;
        self.look()
    }

    /// Taps something that opens the screen called `title`.
    pub fn open(&mut self, from: &Shot, label: &str, area: Area, title: &str) -> Result<Shot> {
        // A screen's title is drawn before its buttons.
        let at = match from.find(label, area) {
            Some(l) => l.centre(),
            None => {
                let shot = self.wait_for(label, |s| s.find(label, area).is_some())?;
                shot.find(label, area).context("lost")?.centre()
            }
        };
        self.open_at(from, at, title)
    }

    /// The same, for a button that always is in the same place.
    pub fn open_at(&mut self, from: &Shot, at: (i32, i32), title: &str) -> Result<Shot> {
        let there = Place::Other(title.into());
        self.open_when(from, at, &format!("the {title} screen"), |s| s.place() == there)
    }

    /// The same, for a screen that is recognised by something else than its title.
    pub fn open_when(&mut self, from: &Shot, at: (i32, i32), what: &str, there: impl Fn(&Shot) -> bool) -> Result<Shot> {
        let before = from.place();
        let mut told: Option<String> = None;
        let mut waits = 3;
        let mut tries = 0;
        while tries < 2 {
            tries += 1;
            if tries == 1 {
                self.tap(at)?;
            } else {
                // The game says why it ignored a tap, but only from half a second after it until one more has passed.
                self.s.dev.tap(at.0, at.1)?;
                self.s.pause(Duration::from_millis(600))?;
                let now = self.look()?;
                told = now.message_since(from).filter(|_| now.place() == before).or(told);
                // A squad that should be back by now is still on its last steps.
                if waits > 0 && told.as_ref().is_some_and(|t| t.contains("march queues")) {
                    (waits, tries, told) = (waits - 1, 1, None);
                    self.s.pause(Duration::from_secs(20))?;
                    continue;
                }
            }
            // A tap is lost when another screen is still closing. If nothing at all happened, it can be repeated.
            match self.wait_at_most(5, what, &there) {
                Ok(shot) => return Ok(shot),
                Err(_) if self.look()?.place() == before => continue,
                Err(_) => break,
            }
        }
        let end = self.wait_at_most(5, what, there);
        end.map_err(|e| if let Some(t) = told { anyhow!("{e:#} The screen said: \"{t}\".") } else { e })
    }

    /// Closes the "Congratulations!" screen that shows what was won. It can take a moment to come up.
    pub fn dismiss_reward(&mut self) -> Result<Shot> {
        let reward = |s: &Shot| ["Congratulat", "ratulations"].iter().any(|t| s.says(t));
        if self.wait_at_most(6, "", reward).is_err() {
            return self.look();
        }
        for _ in 0..5 {
            // It covers everything else. The top is free on all of them; further down, some list who took a share.
            self.tap((270, 45))?;
            // The title moves at first and can be misread, so one look is not enough.
            if !reward(&self.look()?) {
                self.s.pause(Duration::from_millis(500))?;
                let shot = self.look()?;
                if !reward(&shot) {
                    return Ok(shot);
                }
            }
        }
        bail!("The reward screen did not close.")
    }

    /// Like [`Game::press`] for a picture without words, or where no answer means there was nothing to get.
    /// `at` has to be something free: there is no button to check.
    pub fn try_free(&mut self, at: (i32, i32), replies: &[&str], what: &str) -> Result<Option<Message>> {
        if self.mode != Mode::Act {
            return Err(Rehearsed(what.into()).into());
        }
        (self.say)(what);
        self.s.forget()?;
        self.s.dev.tap(at.0, at.1)?;
        let reply = self.s.reply(replies, Duration::from_secs(4))?;
        if let Some(r) = &reply {
            self.take_stock(&r.params);
        }
        Ok(reply)
    }

    /// Moves the view until this point of the base (as seen after login) is not covered by buttons, and returns where it
    /// is now.
    pub fn bring(&mut self, point: (i32, i32)) -> Result<(i32, i32)> {
        self.bring_where(point, base::uncovered)
    }

    pub(crate) fn bring_where(&mut self, point: (i32, i32), good: fn((i32, i32)) -> bool) -> Result<(i32, i32)> {
        // Every movement is measured with a small error, so a new one starts from the known position.
        if *self.view != (0.0, 0.0) && !good(base::shifted(point, *self.view)) {
            self.recentre()?;
        }
        for _ in 0..6 {
            let now = base::shifted(point, *self.view);
            if good(now) {
                return Ok(now);
            }
            let step = |from: i32, to: i32, max: i32| (to - from).clamp(-max, max);
            let (dx, dy) = (step(now.0, 270, 300), step(now.1, 480, 400));
            let from = (270 - dx / 2, 520 - dy / 2);
            // Slow enough that the view stops where the finger does.
            let ms = 800 + (dx as f64).hypot(dy as f64) as u32 * 13;
            let before = self.look()?;
            self.s.dev.swipe(from, (from.0 + dx, from.1 + dy), ms)?;
            self.s.pause(Duration::from_millis(600))?;
            // The view goes a little further than the finger, and not beyond the edge of the base.
            let (a, b) = (base::to_tiles(from), base::to_tiles((from.0 + dx, from.1 + dy)));
            let expected = (b.0 - a.0, b.1 - a.1);
            let moved = before.moved(&self.look()?, expected).unwrap_or(expected);
            *self.view = (self.view.0 + moved.0, self.view.1 + moved.1);
        }
        bail!("That part of the base could not be reached.")
    }

    /// Taps the bubble of finished work in the base. Returns whether the server handed it over.
    pub(crate) fn collect_finished(&mut self, bubble: (i32, i32), what: &str) -> Result<bool> {
        for again in [false, true] {
            if again {
                self.recentre()?;
            }
            let at = self.bring(bubble)?;
            if self.try_free(at, &["queue.finish"], what)?.is_some() {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// The game slides the view when a building's menu would not fit on the screen; this keeps track of that.
    pub(crate) fn follow(&mut self, before: &Shot, after: &Shot) {
        if let Some(by) = before.moved(after, (0.0, 0.0)) {
            *self.view = (self.view.0 + by.0, self.view.1 + by.1);
        }
    }

    /// Opens a building's screen. A tap on its bubble does that directly; without a bubble the tap opens the building's
    /// round menu, which has a button called `entry`.
    pub fn open_building(&mut self, at: (i32, i32), entry: &str, what: &str, there: impl Fn(&Shot) -> bool) -> Result<Shot> {
        let city = self.look()?;
        let mut shot = None;
        for _ in 0..4 {
            // The menu hangs below the building.
            let menu: Area = (at.0 - 130, at.1, 260, 340);
            let seen: &Shot = shot.as_ref().unwrap_or(&city);
            let in_menu = seen.find(entry, menu).filter(|l| l.centre().1 < 860).map(|l| (l.centre().0, l.centre().1 - 28));
            // Its last button is where it is even if the scenery makes the word unreadable: right of the green one.
            let last = seen.upgrade_button().map(|(x, y)| (x + 59, y - 14));
            let open = shot.is_some() && ["Details", "Upgrade", "Lv."].iter().any(|t| seen.says_in(t, menu));
            self.tap(in_menu.unwrap_or(if open { last.unwrap_or((at.0 + 83, at.1 + 127)) } else { at }))?;
            match self.wait_at_most(4, what, &there) {
                Ok(s) => return Ok(s),
                Err(_) => {
                    let now = self.look()?;
                    self.follow(shot.as_ref().unwrap_or(&city), &now);
                    shot = Some(now);
                }
            }
        }
        bail!("Waited for {what}, but it did not appear.")
    }

    pub fn alliance(&mut self) -> Result<Shot> {
        let city = self.to_city()?;
        self.open_at(&city, (506, 718), "Alliance")
    }

    /// Presses a button that changes something, and returns the server's answer.
    ///
    /// `label` must be on the screen in `area`, word for word. No answer means failure, even if the screen looks right.
    pub fn press(&mut self, shot: &Shot, label: &str, area: Area, replies: &[&str], what: &str) -> Result<Message> {
        let button = shot.find(label, area).with_context(|| format!("The \"{label}\" button is not there."))?;
        // Some free things are sold for "Free" in a shop where every button is gold.
        if shot.is_gold(button) && label != "Free" {
            let shot = self.not_gold(label, area)?;
            return self.press_free(&shot, label, area, replies, what);
        }
        self.press_free(shot, label, area, replies, what)
    }

    /// For a button that looks gold. Sparks and coins fly over the screen after some actions, so it only counts if it stays
    /// that way. Returns the screen on which it is not gold.
    fn not_gold(&mut self, label: &str, area: Area) -> Result<Shot> {
        for _ in 0..5 {
            self.s.pause(Duration::from_millis(700))?;
            let shot = self.look()?;
            if shot.find(label, area).is_some_and(|b| !shot.is_gold(b)) {
                return Ok(shot);
            }
        }
        Err(Alarm(format!("\"{label}\" is a gold button, which means it costs diamonds. It was not pressed.")).into())
    }

    /// [`Game::press`] for the few gold buttons that are known to cost nothing.
    pub fn press_free(&mut self, shot: &Shot, label: &str, area: Area, replies: &[&str], what: &str) -> Result<Message> {
        let button = shot.find(label, area).with_context(|| format!("The \"{label}\" button is not there."))?;
        let at = button.centre();
        if self.mode != Mode::Act {
            return Err(Rehearsed(what.into()).into());
        }
        (self.say)(what);
        self.s.forget()?;
        self.s.dev.tap(at.0, at.1)?;
        // Usually it takes a second; much longer when the computer or the line is busy.
        let reply = self.s.reply(replies, Duration::from_secs(20))?;
        let reply = reply.with_context(|| {
            let heard = self.s.heard().join(", ");
            let heard = if heard.is_empty() { "nothing".into() } else { heard };
            format!("\"{label}\" was pressed, but the server did not confirm it. It sent: {heard}.")
        })?;
        self.take_stock(&reply.params);
        Ok(reply)
    }

    /// [`Game::press`] for a button after which the game may ask something first. Only these `questions` are confirmed.
    pub fn press_asked(&mut self, shot: &Shot, label: &str, area: Area, questions: &[&str], replies: &[&str], what: &str) -> Result<Message> {
        let button = shot.find(label, area).with_context(|| format!("The \"{label}\" button is not there."))?;
        let mut at = button.centre();
        if shot.is_gold(button) {
            let shot = self.not_gold(label, area)?;
            at = shot.find(label, area).context("lost")?.centre();
        }
        if self.mode != Mode::Act {
            return Err(Rehearsed(what.into()).into());
        }
        (self.say)(what);
        self.s.forget()?;
        self.s.dev.tap(at.0, at.1)?;
        let end = Instant::now() + Duration::from_secs(20);
        let mut told = None;
        while Instant::now() < end {
            // If the game says why not, that is there for about a second.
            if let Some(reply) = self.s.reply(replies, Duration::from_millis(600))? {
                self.take_stock(&reply.params);
                return Ok(reply);
            }
            let before = shot;
            let shot = self.look()?;
            told = told.or_else(|| shot.message_since(before));
            if shot.says("available Hero Position") {
                if let Some(cross) = shot.cross() {
                    self.tap(cross)?;
                }
                bail!(NO_HERO);
            }
            if questions.iter().any(|q| shot.says(q)) {
                // There can be one after the other.
                let confirm = shot.find("Confirm", (90, 520, 175, 65)).context("The question has no Confirm.")?.centre();
                self.tap(confirm)?;
            }
        }
        if let Some(asked) = self.look()?.question() {
            bail!("\"{label}\" was pressed, and the game asked something new: \"{asked}\"");
        }
        if let Some(told) = told {
            bail!("\"{label}\" was pressed, but the server did not confirm it. The screen said: \"{told}\".");
        }
        let heard = self.s.heard().join(", ");
        bail!("\"{label}\" was pressed, but the server did not confirm it. It sent: {}.", if heard.is_empty() { "nothing" } else { &heard })
    }

    pub fn achieved(&mut self, what: impl Into<String>) {
        self.done.push(what.into());
    }

    /// The same, but takes the place of the last one if that begins alike: for things that are counted.
    pub(crate) fn achieved_last(&mut self, begins: &str, what: String) {
        let kind = |s: &str| s.rsplit(' ').next().unwrap_or("").to_string();
        if self.done.last().is_some_and(|d| d.starts_with(begins) && kind(d) == kind(&what)) {
            self.done.pop();
        }
        self.done.push(what);
    }

    /// Something worth saying in the log that isn't an achievement.
    pub fn remark(&mut self, what: impl Into<String>) {
        self.remarks.push(what.into());
    }

    /// Many answers of the server contain what the farm has now.
    fn take_stock(&mut self, answer: &Value) {
        self.stock.extend(stock_in(answer));
    }

    pub fn has(&self, r: Resource) -> i64 {
        self.stock.get(&r).copied().or(held(self.state, r)).unwrap_or(0)
    }

    /// Points in today's alliance duel; only known once something scored since login.
    pub(crate) fn duel_points(&self) -> Option<i64> {
        self.s.last(&format!("push.act.score.obtain {DUEL}"))["score"].as_str()?.parse().ok()
    }

    /// Whether this much may be spent, given what the farm has and the profile's limits.
    pub fn may_spend(&self, r: Resource, amount: i64) -> bool {
        let limit = self.profile.limits.get(&r).cloned().unwrap_or_default();
        let today = self.spent_today.get(&r).unwrap_or(&0) + self.spent.get(&r).unwrap_or(&0);
        self.has(r) - amount >= limit.keep && limit.per_day.is_none_or(|max| today + amount <= max)
    }

    /// How much of it the profile wants to keep.
    pub(crate) fn keep(&self, r: Resource) -> i64 {
        self.profile.limits.get(&r).map_or(0, |l| l.keep)
    }

    pub fn spend(&mut self, r: Resource, amount: i64) {
        *self.spent.entry(r).or_default() += amount;
    }

    /// The price shown in this area of the screen. Which resource it is follows from the amount the farm has of it, or
    /// else from the order in which this screen shows them, if that is known.
    pub fn price(&mut self, shot: &Shot, area: Area, order: &[Resource]) -> Result<Vec<(Resource, i64)>> {
        let prices = shot.prices(area);
        if prices.is_empty() {
            bail!("The price could not be read.");
        }
        if let Some(found) = match_prices(&prices, |r| self.has(r)) {
            return Ok(found);
        }
        if prices.len() != order.len() {
            bail!("The price could not be matched to a resource.");
        }
        // What the screen says the farm has is newer than what is remembered.
        self.stock.extend(order.iter().copied().zip(prices.iter().map(|p| p.1)));
        Ok(order.iter().copied().zip(prices.iter().map(|p| p.0)).collect())
    }

    /// Whether all of this may be spent; if not, the log says why.
    pub fn affordable(&mut self, price: &[(Resource, i64)], what: &str) -> bool {
        let short = price.iter().find(|(r, n)| !self.may_spend(*r, *n)).map(|(r, _)| *r);
        if let Some(r) = short {
            self.remark(format!("{what}: not enough {} within your limits", r.title()));
        }
        short.is_none()
    }
}

impl Resource {
    pub const ALL: [Resource; 5] =
        [Resource::Zent, Resource::Food, Resource::Wood, Resource::Electricity, Resource::Steel];

    pub fn title(self) -> &'static str {
        match self {
            Resource::Zent => "Zent",
            Resource::Food => "food",
            Resource::Wood => "wood",
            Resource::Electricity => "electricity",
            Resource::Steel => "steel",
        }
    }

    fn name_on_server(self) -> &'static str {
        match self {
            Resource::Zent => "money",
            Resource::Food => "metal",
            Resource::Wood => "wood",
            Resource::Electricity => "electricity",
            Resource::Steel => "steel",
        }
    }

    /// The numbers the server uses for resources.
    pub fn from_code(n: i64) -> Option<Self> {
        (n == 14).then_some(Resource::Zent)
    }
}

/// What an answer says the farm has now.
fn stock_in(answer: &Value) -> Vec<(Resource, i64)> {
    let v = if answer["resource"].is_object() { &answer["resource"] } else { answer };
    let named = Resource::ALL.into_iter().filter_map(|r| Some((r, v[r.name_on_server()].as_i64()?)));
    // Rewards are listed as what was added and what that makes, with numbers for the resources.
    let kind = |x: &Value| match x["type"].as_i64()? {
        20 => Some(Resource::Zent),
        1 => Some(Resource::Food),
        31 => Some(Resource::Wood),
        _ => None,
    };
    let added = answer["reward"].as_array().into_iter().flatten().filter_map(|x| Some((kind(x)?, x["total"].as_i64()?)));
    named.chain(added).collect()
}

/// Whether an amount can be shown like this. "1.3M" stands for anything up to 1.4M.
pub(crate) fn agrees(real: i64, shown: i64) -> bool {
    let step = [1_000_000_000, 1_000_000, 1_000].into_iter().find(|n| shown >= *n).map_or(0, |n| n / 10);
    (real - shown).abs() as f64 <= (shown as f64 * 0.03).max(step as f64)
}

/// Tells by the amounts the farm has which resources these prices ("needed/available") are in.
fn match_prices(prices: &[(i64, i64)], has: impl Fn(Resource) -> i64) -> Option<Vec<(Resource, i64)>> {
    let mut left = Resource::ALL.to_vec();
    let mut out = Vec::new();
    for &(need, have) in prices {
        let off = |r: &Resource| (has(*r) - have).abs();
        let i = (0..left.len()).min_by_key(|i| off(&left[*i])).filter(|i| agrees(has(left[*i]), have))?;
        out.push((left.remove(i), need));
    }
    Some(out)
}

pub fn held(s: &FarmState, r: Resource) -> Option<i64> {
    match r {
        Resource::Zent => s.resources.zent,
        Resource::Food => s.resources.food,
        Resource::Wood => s.resources.wood,
        Resource::Electricity => s.resources.electricity,
        Resource::Steel => s.resources.steel,
    }
}

/// Runs the farm's tasks that are due, or, if any are named, `only` those. Returns whether anything in the game was changed.
pub fn run(
    s: &mut Session,
    state: &FarmState,
    vm: u32,
    profile: &Profile,
    only: &[Task],
    store: &Store,
    say: &dyn Fn(&str),
    hold: &dyn Fn() -> bool,
) -> Result<bool> {
    if profile.mode == Mode::Watch || (only.is_empty() && store.stopped(vm)?.is_some()) {
        return Ok(false);
    }
    let day = game_day(state);
    let mut due = Vec::new();
    for (task, o) in profile.plan() {
        if only.is_empty() && is_due(store, vm, task, o, day)? {
            due.push((task, o.clone()));
        }
    }
    due.extend(only.iter().map(|t| (*t, profile.tasks.get(t).cloned().unwrap_or_default())));
    if due.is_empty() {
        return Ok(false);
    }
    say("Waiting for the base");
    s.pause(Duration::from_secs(6))?;
    let mut diamonds = state.diamonds;
    let mut settled = false;
    let (mut changed, mut failures, mut view) = (false, 0, (0.0, 0.0));
    let (mut sent, mut stock) = (Vec::new(), BTreeMap::new());
    let mut tally = Tally::load(store, vm, day)?;
    // The Tyrant only stays for a quarter of an hour, so nothing else goes first then.
    if tally.tyrant().is_some_and(|(from, until)| (from - crate::rallies::TYRANT_WAIT..until).contains(&now_ms())) {
        due.sort_by_key(|(t, _)| *t != Task::Lead);
    }
    let elsewhere = store.held_elsewhere(vm)?;
    for (task, options) in due {
        if hold() {
            break;
        }
        say(task.title());
        let mut g = Game {
            s: &mut *s,
            state,
            profile,
            task,
            options: &options,
            mode: profile.mode,
            view: &mut view,
            say,
            done: Vec::new(),
            remarks: Vec::new(),
            stock: &mut stock,
            spent: BTreeMap::new(),
            spent_today: store.spent_since(vm, day)?,
            sent: &mut sent,
            tally: &mut tally,
            elsewhere: &elsewhere,
        };
        if !std::mem::replace(&mut settled, true) {
            g.settle();
        }
        let mut result = task.run(&mut g).and_then(|()| check_diamonds(&mut g, &mut diamonds));
        g.s.check_cancelled()?;
        // Whatever it was waiting for then, this is the reason.
        let closed = result.as_ref().is_err_and(|e| !e.is::<Alarm>() && !e.is::<Rehearsed>()) && g.s.dev.game_closed();
        if closed {
            result = Err(GameClosed.into());
        }
        let fault = result.as_ref().is_err_and(|e| !is_final(e));
        let kicked = fault && !closed && g.s.dev.screenshot_png().and_then(Shot::new).is_ok_and(|s| s.logged_in_elsewhere());
        if kicked {
            result = Err(InUse::Elsewhere.into());
        }
        let done = std::mem::take(&mut g.done);
        let remarks = std::mem::take(&mut g.remarks);
        let all = |last: Option<String>| done.iter().chain(&remarks).cloned().chain(last).collect::<Vec<_>>().join("; ");
        let (outcome, text) = match &result {
            Ok(()) if done.is_empty() && remarks.is_empty() => (Outcome::Nothing, "Nothing to do".to_string()),
            Ok(()) if done.is_empty() => (Outcome::Nothing, all(None)),
            Ok(()) => (Outcome::Done, all(None)),
            Err(e) if e.is::<Rehearsed>() => (Outcome::Ready, format!("Would: {e}")),
            Err(e) => (Outcome::Failed, all(Some(format!("{e:#}")))),
        };
        changed |= !done.is_empty();
        let (mut picture, mut gone) = (None, false);
        if outcome == Outcome::Failed {
            match g.s.dev.screenshot_png() {
                Ok(png) => picture = crate::refresh::save_picture(&format!("vm{vm}-{}", task.key()), &png).ok(),
                Err(_) => gone = true,
            }
        }
        let spent = std::mem::take(&mut g.spent);
        store.save_note(&Tally::name(vm), &tally)?;
        store.log(&Entry { vm, at: now_ms(), task, outcome, text: text.clone(), spent, picture })?;
        if let Some(e) = result.as_ref().err().filter(|e| e.is::<Alarm>()) {
            store.stop(vm, Some(&e.to_string()))?;
            break;
        }
        if gone {
            // Closed by hand, for example. That says nothing about the tasks, so it does not count against the farm.
            bail!("The connection to the emulator was lost while the app was busy with: {}.", task.title());
        }
        if closed {
            // No fault of the task either.
            return Err(GameClosed.into());
        }
        if kicked {
            return Err(InUse::Elsewhere.into());
        }
        failures = if outcome == Outcome::Failed { failures + 1 } else { 0 };
        if failures == 2 {
            store.stop(vm, Some(&format!("Two tasks in a row did not work. The last one: {text}")))?;
            break;
        }
    }
    Ok(changed)
}

/// Start of the farm's current game day.
fn game_day(state: &FarmState) -> i64 {
    const DAY: i64 = 86_400_000;
    let now = now_ms();
    let reset = state.reset_at.unwrap_or(crate::schedule::next_reset(now));
    if reset > now { reset - DAY } else { reset }
}

fn is_due(store: &Store, vm: u32, task: Task, o: &TaskOptions, day: i64) -> Result<bool> {
    let now = now_ms();
    if !o.in_window(now) {
        return Ok(false);
    }
    let (last, today) = store.last_done(vm, task, day)?;
    let rested = last.is_none_or(|t| now - t >= o.every_mins as i64 * 60_000);
    Ok(rested && (o.per_day == 0 || today < o.per_day as i64))
}

/// Compares the counter on the base screen with what it was. Nothing here is meant to cost diamonds.
fn check_diamonds(g: &mut Game, before: &mut Option<i64>) -> Result<()> {
    let Some(had) = *before else { return Ok(()) };
    let mut lower = None;
    for _ in 0..3 {
        // Read again before raising the alarm: a digit can be misread.
        match g.to_city()?.diamonds() {
            Some(n) if n >= had => {
                *before = Some(n);
                return Ok(());
            }
            Some(n) if lower == Some(n) => {
                return Err(Alarm(format!("Diamonds went down from {had} to {n}. Nothing should cost diamonds, so this farm is stopped.")).into());
            }
            n => lower = n.or(lower),
        }
        g.s.pause(Duration::from_secs(1))?;
    }
    if lower.is_some() {
        return Err(anyhow!("The diamond counter could not be read reliably."));
    }
    Ok(()) // not readable at all, for example behind a banner; the next login shows the exact number
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn knows_the_stock_from_answers() {
        let named = json!({"resource": {"money": 5, "metal": 7}, "reward": []});
        assert_eq!(stock_in(&named), [(Resource::Zent, 5), (Resource::Food, 7)]);
        let idle = json!({"reward": [{"total": 900, "type": 20, "value": 3}, {"total": 80, "type": 1, "value": 6}, {"total": 70, "type": 31, "value": 6}, {"type": 7, "total": 1}]});
        assert_eq!(stock_in(&idle), [(Resource::Zent, 900), (Resource::Food, 80), (Resource::Wood, 70)]);
    }

    #[test]
    fn tells_prices_by_the_stock() {
        let has = |r| match r { Resource::Food => 1_000, Resource::Wood => 2_000, _ => 0 };
        assert_eq!(match_prices(&[(10, 1_990), (20, 1_001)], has), Some(vec![(Resource::Wood, 10), (Resource::Food, 20)]));
        assert_eq!(match_prices(&[(10, 1_500)], has), None);
        assert!(agrees(1_393_000, 1_300_000) && !agrees(1_450_000, 1_300_000) && agrees(67_940_000, 67_900_000));
    }
}

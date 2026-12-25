//! What the desktop app talks to: the list of farms, the refreshes under way, and what happens by itself (scheduled
//! checks and alerts).

use crate::actions;
use crate::advice::{advise, Advice, Kind, Level};
use crate::alerts::{self, Need};
use crate::emulator::LdPlayer;
use crate::refresh::{refresh, InUse, Maintenance, Options, Reading};
use crate::schedule::{Last, Outcome};
use crate::settings::{data_dir, Settings};
use crate::session::Session;
use crate::state::FarmState;
use crate::store::{Entry, Point, Store};
use crate::events;
use crate::growth;
use crate::harvest::{self, Harvest};
use crate::profile::Profile;
use crate::items::{speed_ups, SpeedUps};
use crate::now_ms;
use crate::profile::Mode;
use crate::shield;
use crate::speed;
use crate::tasks::Task;
use anyhow::Result;
use serde::Serialize;
use std::collections::{BTreeSet, HashMap};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "lowercase", tag = "kind", content = "text")]
pub enum Job {
    Waiting,
    Running(String),
    /// The game is open; needs the user's go-ahead.
    Inuse(String),
    /// Will be tried again by itself.
    Maintenance(String),
    Failed(String),
}

#[derive(Debug, Serialize)]
pub struct Farm {
    pub index: u32,
    pub vm: String,
    pub rooted: bool,
    pub running: bool,
    pub selected: bool,
    pub state: Option<FarmState>,
    pub advice: Vec<Advice>,
    pub speed_ups: Vec<SpeedUps>,
    /// What the headquarters level the farm is to reach still takes.
    pub growth: Option<growth::Plan>,
    pub job: Option<Job>,
    /// Why the last check failed, if it did; survives a restart, unlike `job`.
    pub last_error: Option<String>,
    /// Why the app doesn't act on this farm until the user allows it again.
    pub stopped: Option<String>,
    /// When it will be checked by itself. In the past if it is waiting for its turn.
    pub next_check: Option<i64>,
}

/// What a farm is opened for.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Purpose {
    /// Reads it and does the tasks that are due.
    Check,
    /// Gets it ready for an attack by the main account.
    Prepare,
    /// Only reads it, to see what the attack took.
    Measure,
}

#[derive(Default)]
struct Jobs {
    status: HashMap<u32, Job>,
    cancel: HashMap<u32, Arc<AtomicBool>>,
    running: usize,
}

pub struct Manager {
    settings: Mutex<Settings>,
    store: Store,
    jobs: Mutex<Jobs>,
    slot_free: Condvar,
    hooks: Hooks,
    /// Problem with sending the last alert.
    alert_error: Mutex<Option<String>>,
}

/// How the manager reaches the desktop app.
pub struct Hooks {
    pub changed: Box<dyn Fn() + Send + Sync>,
    /// Shows a Windows notification with this title and text.
    pub notify: Box<dyn Fn(&str, &str) + Send + Sync>,
}

fn raises_shields(vm: u32, cfg: &Settings) -> bool {
    let p = cfg.profile(vm);
    p.mode != Mode::Watch && p.tasks.get(&Task::Shield).is_some_and(|o| o.on)
}

fn buys_shields(vm: u32, cfg: &Settings) -> bool {
    raises_shields(vm, cfg) && cfg.profile(vm).tasks[&Task::Shield].own.get("buy").is_none_or(|v| v == "yes")
}

/// Everything the base produced goes into the store, and all troops go out, so that nobody defends it.
fn for_harvest(mut p: Profile) -> Profile {
    p.tasks.entry(Task::Collect).or_default().own.extend([("resources".into(), "yes".into()), ("idle_hours".into(), "0".into())]);
    p.tasks.entry(Task::Gather).or_default().own.insert("free".into(), "0".into());
    p
}

/// The headquarters level the farm is to reach, 0 if there is none.
fn build_goal(vm: u32, cfg: &Settings) -> i64 {
    let p = cfg.profile(vm);
    p.tasks.get(&Task::Build).filter(|o| o.on).and_then(|o| o.own.get("goal")?.parse().ok()).unwrap_or(0)
}

/// What the farm's state says, and what its profile needs.
fn advice(vm: u32, s: &FarmState, cfg: &Settings, now: i64) -> Vec<Advice> {
    let mut out = advise(s, cfg, now);
    if raises_shields(vm, cfg) {
        let next = shield::next(now, s.shield_until, s.items.as_ref());
        // If it can buy one, there is still time until it is due.
        let notice = if buys_shields(vm, cfg) { 0 } else { shield::NOTICE };
        if !next.owned && next.at - now <= notice {
            let text = "No 8-hour or 24-hour shield in the bag for Saturday".to_string();
            out.push(Advice { kind: Kind::Shield, level: Level::Note, text, since: None });
        }
    }
    out
}

/// What is known about earlier alerts, kept so a restart doesn't repeat them.
#[derive(Default, Serialize, serde::Deserialize)]
struct Told {
    at: i64,
    about: BTreeSet<(u32, Kind)>,
}

/// How soon to try again if a shield could not be raised.
const SHIELD_RETRY: i64 = 30 * 60_000;
const SLOT_BEGUN: i64 = 5 * 60_000;
/// Enough for starting the emulator and logging in.
const BEFORE_TYRANT: i64 = 4 * 60_000;
const TICK: Duration = Duration::from_secs(20);
/// Alerts are gathered up, so that several farms finishing something means one message.
const BETWEEN_ALERTS: i64 = 30 * 60_000;
/// An older reading says little about what a farm needs now.
const ALERT_MAX_AGE: i64 = 26 * 3_600_000;

impl Manager {
    pub fn new(hooks: Hooks) -> Result<Arc<Self>> {
        Ok(Arc::new(Self {
            settings: Mutex::new(Settings::load()?),
            store: Store::open(&data_dir()?.join("farms.db"))?,
            jobs: Mutex::default(),
            slot_free: Condvar::new(),
            hooks,
            alert_error: Mutex::default(),
        }))
    }

    pub fn settings(&self) -> Settings {
        self.settings.lock().unwrap().clone()
    }

    pub fn save_settings(&self, mut s: Settings) -> Result<()> {
        s.check()?;
        s.save()?;
        *self.settings.lock().unwrap() = s;
        self.slot_free.notify_all();
        (self.hooks.changed)();
        Ok(())
    }

    pub fn farms(&self) -> Result<Vec<Farm>> {
        let cfg = self.settings();
        let now = now_ms();
        let instances = LdPlayer::new(&cfg.ldconsole).list()?;
        let status = self.jobs.lock().unwrap().status.clone();
        instances
            .into_iter()
            .map(|i| {
                let state = self.store.latest(i.index)?;
                let last = self.store.attempt(i.index)?;
                let selected = cfg.farms.contains(&i.index);
                Ok(Farm {
                    next_check: if selected && !cfg.paused { self.next_check(i.index, &cfg)? } else { None },
                    stopped: self.store.stopped(i.index)?,
                    last_error: last.and_then(|(l, e)| e.filter(|_| l.outcome != Outcome::Inuse)),
                    advice: state.as_ref().map(|s| advice(i.index, s, &cfg, now)).unwrap_or_default(),
                    speed_ups: state.as_ref().and_then(|s| s.items.as_ref()).map(speed_ups).unwrap_or_default(),
                    growth: state.as_ref().and_then(|s| growth::plan(s, build_goal(i.index, &cfg))),
                    state,
                    job: status.get(&i.index).cloned(),
                    selected,
                    index: i.index,
                    vm: i.name,
                    rooted: i.rooted,
                    running: i.running,
                })
            })
            .collect()
    }

    /// The farms in the order in which to harvest them.
    pub fn harvest(&self) -> Result<Vec<harvest::Row>> {
        let cfg = self.settings();
        let now = now_ms();
        let mut rows = Vec::new();
        for i in LdPlayer::new(&cfg.ldconsole).list()?.into_iter().filter(|i| cfg.farms.contains(&i.index)) {
            if let Some(s) = self.store.latest(i.index)? {
                let round = harvest::round(&self.store, i.index, now)?;
                let acts = cfg.profile(i.index).mode == Mode::Act && self.store.stopped(i.index)?.is_none();
                rows.push(harvest::row(i.index, i.name, &s, &cfg.harvest, acts, round, now));
            }
        }
        harvest::sort(&mut rows);
        Ok(rows)
    }

    pub fn harvests(&self) -> Result<Vec<Harvest>> {
        harvest::harvests(&self.store)
    }

    /// Collects what the base produced and sends the troops out, then leaves the farm alone until it is measured.
    pub fn prepare_harvest(self: &Arc<Self>, index: u32) {
        self.queue(&[index], Options::default(), Purpose::Prepare);
    }

    pub fn measure_harvest(self: &Arc<Self>, index: u32) {
        self.queue(&[index], Options::default(), Purpose::Measure);
    }

    pub fn end_harvest(&self, index: u32) -> Result<()> {
        harvest::end(&self.store, index)?;
        (self.hooks.changed)();
        Ok(())
    }

    pub fn history(&self, index: u32, from: i64) -> Result<Vec<Point>> {
        self.store.history(index, from)
    }

    pub fn actions(&self, index: u32) -> Result<Vec<Entry>> {
        self.store.actions(index, 30)
    }

    /// The user has looked at a stopped farm and lets the app act on it again.
    pub fn allow(&self, index: u32) -> Result<()> {
        self.store.stop(index, None)?;
        (self.hooks.changed)();
        Ok(())
    }

    fn last_check(&self, vm: u32) -> Result<Option<Last>> {
        Ok(match self.store.attempt(vm)? {
            Some((last, _)) => Some(last),
            None => self.store.latest(vm)?.map(|s| Last { at: s.captured_at, outcome: Outcome::Ok }),
        })
    }

    fn next_check(&self, vm: u32, cfg: &Settings) -> Result<Option<i64>> {
        let next = cfg.schedule.next(self.last_check(vm)?);
        Ok(next.into_iter().chain(self.shield_check(vm, cfg)?).chain(self.speed_check(vm, cfg)?).chain(self.tyrant_check(vm, cfg)?).min())
    }

    /// When the farm has to be woken up to raise a shield.
    fn shield_check(&self, vm: u32, cfg: &Settings) -> Result<Option<i64>> {
        if !cfg.schedule.on || !raises_shields(vm, cfg) || self.store.stopped(vm)?.is_some() {
            return Ok(None);
        }
        let Some(state) = self.store.latest(vm)? else { return Ok(None) };
        let next = shield::next(now_ms(), state.shield_until, state.items.as_ref());
        // One that has to be bought first may be too expensive or sold out; that seldom changes.
        let retry = if next.owned { SHIELD_RETRY } else { 4 * SHIELD_RETRY };
        let rested = self.last_check(vm)?.map_or(0, |l| l.at + retry);
        Ok((next.owned || buys_shields(vm, cfg)).then(|| next.at.max(rested)))
    }

    /// When the farm has to be woken up to fight the Tyrant.
    fn tyrant_check(&self, vm: u32, cfg: &Settings) -> Result<Option<i64>> {
        let profile = cfg.profile(vm);
        let leads = profile.tasks.get(&Task::Lead).is_some_and(|o| o.on && o.own.get("tyrant").is_none_or(|v| v == "yes"));
        if !leads || profile.mode == Mode::Watch || !cfg.schedule.on || self.store.stopped(vm)?.is_some() {
            return Ok(None);
        }
        let Some((from, until)) = actions::tyrant(&self.store, vm)? else { return Ok(None) };
        let at = from - BEFORE_TYRANT;
        let last = self.last_check(vm)?.map_or(0, |l| l.at);
        Ok((last < at && now_ms() < until && !cfg.schedule.quiet(at)).then_some(at))
    }

    /// When the farm has to be woken up because its speed-ups score twice.
    fn speed_check(&self, vm: u32, cfg: &Settings) -> Result<Option<i64>> {
        let profile = cfg.profile(vm);
        let Some(o) = profile.tasks.get(&Task::Speedups).filter(|o| o.on && profile.mode != Mode::Watch && cfg.schedule.on) else {
            return Ok(None);
        };
        if o.own.get("when").is_some_and(|w| w != "both") || self.store.stopped(vm)?.is_some() {
            return Ok(None);
        }
        let last = self.last_check(vm)?.map_or(0, |l| l.at);
        let wanted = speed::KINDS.iter().filter(|(key, ..)| o.own.get(*key).is_some_and(|h| h != "0"));
        // A little after it begins, and only once each time.
        let times = wanted.filter_map(|(_, _, what)| events::next_match(what, now_ms())).map(|(from, _)| from + SLOT_BEGUN);
        Ok(times.filter(|t| *t > last && !cfg.schedule.quiet(*t)).min())
    }

    /// Runs scheduled checks and alerts until the app ends.
    pub fn start_clock(self: &Arc<Self>) {
        let me = self.clone();
        std::thread::spawn(move || loop {
            // A problem here (say, the disk is full) must not end the schedule; the next tick tries again.
            if let Err(e) = me.tick(now_ms()) {
                *me.alert_error.lock().unwrap() = Some(format!("{e:#}"));
                (me.hooks.changed)();
            }
            std::thread::sleep(TICK);
        });
    }

    fn tick(self: &Arc<Self>, now: i64) -> Result<()> {
        let cfg = self.settings();
        if cfg.paused {
            return Ok(());
        }
        let quiet = cfg.schedule.quiet(now);
        let mut due = Vec::new();
        for &vm in &cfg.farms {
            // Waiting for the main account's attack: no shield now, and nothing that changes what there is.
            if harvest::round(&self.store, vm, now)?.is_some() {
                continue;
            }
            // Only a shield can't wait until the quiet hours are over.
            let next = if quiet { self.shield_check(vm, &cfg)? } else { self.next_check(vm, &cfg)? };
            if next.is_some_and(|t| t <= now) {
                due.push(vm);
            }
        }
        if !due.is_empty() {
            self.queue(&due, Options { only_if_closed: true, ..Default::default() }, Purpose::Check);
        } else if !quiet && cfg.alerts.on() && !self.busy() {
            self.alert(&cfg, now)?;
        }
        Ok(())
    }

    fn alert(&self, cfg: &Settings, now: i64) -> Result<()> {
        let mut told: Told = self.store.note("told")?.unwrap_or_default();
        if now - told.at < BETWEEN_ALERTS {
            return Ok(());
        }
        let mut needs = Vec::new();
        for i in LdPlayer::new(&cfg.ldconsole).list()?.iter().filter(|i| cfg.farms.contains(&i.index)) {
            let state = self.store.latest(i.index)?.filter(|s| now - s.captured_at < ALERT_MAX_AGE);
            let advice = state.map(|s| advice(i.index, &s, cfg, now)).unwrap_or_default();
            // Neither maintenance nor somebody playing needs an alert.
            let error = self.store.attempt(i.index)?.filter(|(l, _)| l.outcome == Outcome::Failed).and_then(|(_, e)| e);
            let error = self.store.stopped(i.index)?.map(|why| format!("Actions stopped: {why}")).or(error);
            needs.push(Need::new(i.index, &i.name, &advice, error.as_deref(), &cfg.alerts.kinds));
        }
        let message = alerts::message(&needs, &told.about);
        let about: BTreeSet<_> = needs.iter().flat_map(|n| n.items.iter().map(|(k, _)| (n.vm, *k))).collect();
        if message.is_none() && about == told.about {
            return Ok(());
        }
        told.about = about;
        if let Some((title, text)) = message {
            told.at = now;
            // Written down first: failing to send must not turn into sending it again every few seconds.
            self.store.save_note("told", &told)?;
            return self.send_alert(cfg, &title, &text);
        }
        self.store.save_note("told", &told)
    }

    fn send_alert(&self, cfg: &Settings, title: &str, text: &str) -> Result<()> {
        if cfg.alerts.windows {
            (self.hooks.notify)(title, text);
        }
        let sent = match cfg.alerts.discord_webhook.as_str() {
            "" => Ok(()),
            url => alerts::send_discord(url, title, text),
        };
        *self.alert_error.lock().unwrap() = sent.as_ref().err().map(|e| format!("{e:#}"));
        (self.hooks.changed)();
        sent
    }

    pub fn test_alert(&self) -> Result<()> {
        let cfg = self.settings();
        if !cfg.alerts.on() {
            anyhow::bail!("Alerts are off. Turn on Windows notifications or enter a Discord webhook, and save.");
        }
        self.send_alert(&cfg, "Test alert", "This is how Last Z Farm Manager will tell you that a farm needs attention.")
    }

    pub fn alert_error(&self) -> Option<String> {
        self.alert_error.lock().unwrap().clone()
    }

    /// Queues refreshes; at most `max_parallel` emulators are worked on at once. Farms already queued are skipped.
    pub fn refresh(self: &Arc<Self>, farms: &[u32], takeover: bool) {
        self.queue(farms, Options { takeover, ..Default::default() }, Purpose::Check);
    }

    fn queue(self: &Arc<Self>, farms: &[u32], opt: Options, purpose: Purpose) {
        for &index in farms {
            let cancel = Arc::new(AtomicBool::new(false));
            {
                let mut jobs = self.jobs.lock().unwrap();
                if jobs.cancel.contains_key(&index) {
                    continue;
                }
                jobs.cancel.insert(index, cancel.clone());
                jobs.status.insert(index, Job::Waiting);
            }
            let me = self.clone();
            std::thread::spawn(move || me.work(index, opt, purpose, &cancel));
        }
        (self.hooks.changed)();
    }

    pub fn cancel(&self, index: u32) {
        if let Some(c) = self.jobs.lock().unwrap().cancel.get(&index) {
            c.store(true, Ordering::Relaxed);
        }
        self.slot_free.notify_all();
    }

    /// Stops everything and waits until our emulators are closed, or `limit` passes.
    pub fn shut_down(&self, limit: Duration) {
        let mut jobs = self.jobs.lock().unwrap();
        jobs.cancel.values().for_each(|c| c.store(true, Ordering::Relaxed));
        self.slot_free.notify_all();
        let deadline = Instant::now() + limit;
        while !jobs.cancel.is_empty() {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            jobs = self.slot_free.wait_timeout(jobs, left).unwrap().0;
        }
    }

    pub fn busy(&self) -> bool {
        !self.jobs.lock().unwrap().cancel.is_empty()
    }

    fn keep(&self, index: u32, r: Reading, purpose: Purpose) -> Result<()> {
        if let Some(decoder_key) = r.new_key {
            self.save_settings(Settings { decoder_key, ..self.settings() })?;
        }
        self.store.save(index, &r.state)?;
        match purpose {
            Purpose::Check => Ok(()),
            Purpose::Prepare => harvest::begin(&self.store, index, &r.state),
            Purpose::Measure => harvest::measure(&self.store, index, &r.state),
        }
    }

    fn work(&self, index: u32, opt: Options, purpose: Purpose, cancel: &AtomicBool) {
        let cancelled = || cancel.load(Ordering::Relaxed);
        {
            let mut jobs = self.jobs.lock().unwrap();
            while !cancelled() && jobs.running >= self.settings().max_parallel {
                jobs = self.slot_free.wait(jobs).unwrap();
            }
            jobs.running += 1;
        }
        // A harvest that is under way is only measured, whatever button was used.
        let waiting = matches!(harvest::round(&self.store, index, now_ms()), Ok(Some(_)));
        let purpose = if waiting && purpose == Purpose::Check { Purpose::Measure } else { purpose };
        let outcome = if cancelled() {
            None
        } else {
            let progress = |text: &str| {
                self.jobs.lock().unwrap().status.insert(index, Job::Running(text.into()));
                (self.hooks.changed)();
            };
            progress("Starting");
            let cfg = self.settings();
            let mut work = |s: &mut Session, state: &FarmState| {
                if cfg.paused {
                    return Ok(false);
                }
                let profile = cfg.profile(index);
                let (profile, only): (Profile, &[Task]) = match purpose {
                    Purpose::Check => (profile, &[]),
                    Purpose::Measure => return Ok(false),
                    // Rehearsing would leave it as it is.
                    Purpose::Prepare if profile.mode != Mode::Act || self.store.stopped(index)?.is_some() => return Ok(false),
                    Purpose::Prepare => (for_harvest(profile), &[Task::Collect, Task::Gather]),
                };
                actions::run(s, state, index, &profile, only, &self.store, &progress, &|| self.settings().paused)
            };
            match refresh(index, &cfg, opt, &progress, &cancelled, &mut work)
                .and_then(|r| self.keep(index, r, purpose))
            {
                Ok(()) => None,
                Err(_) if cancelled() => None,
                Err(e) if e.is::<InUse>() => Some(Job::Inuse(e.to_string())),
                Err(e) if e.is::<Maintenance>() => Some(Job::Maintenance(e.to_string())),
                Err(e) => Some(Job::Failed(format!("{e:#}"))),
            }
        };
        if !cancelled() {
            let (outcome, message) = match &outcome {
                Some(Job::Inuse(e)) => (Outcome::Inuse, Some(e)),
                Some(Job::Maintenance(e)) => (Outcome::Maintenance, Some(e)),
                Some(Job::Failed(e)) => (Outcome::Failed, Some(e)),
                _ => (Outcome::Ok, None),
            };
            let last = Last { at: now_ms(), outcome };
            let _ = self.store.save_attempt(index, last, message.map(String::as_str));
        }
        {
            let mut jobs = self.jobs.lock().unwrap();
            jobs.running -= 1;
            jobs.cancel.remove(&index);
            match outcome {
                Some(j) => jobs.status.insert(index, j),
                None => jobs.status.remove(&index),
            };
        }
        self.slot_free.notify_all();
        (self.hooks.changed)();
    }
}

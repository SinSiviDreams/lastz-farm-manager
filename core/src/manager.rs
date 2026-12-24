//! What the desktop app talks to: the list of farms and the refreshes under way.

use crate::advice::{advise, Advice};
use crate::emulator::LdPlayer;
use crate::refresh::{refresh, InUse, Options};
use crate::settings::{data_dir, Settings};
use crate::state::FarmState;
use crate::store::{Point, Store};
use crate::now_ms;
use anyhow::Result;
use serde::Serialize;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "lowercase", tag = "kind", content = "text")]
pub enum Job {
    Waiting,
    Running(String),
    /// The game is open; needs the user's go-ahead.
    Inuse(String),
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
    pub job: Option<Job>,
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
    changed: Box<dyn Fn() + Send + Sync>,
}

impl Manager {
    pub fn new(changed: impl Fn() + Send + Sync + 'static) -> Result<Arc<Self>> {
        Ok(Arc::new(Self {
            settings: Mutex::new(Settings::load()?),
            store: Store::open(&data_dir()?.join("farms.db"))?,
            jobs: Mutex::default(),
            slot_free: Condvar::new(),
            changed: Box::new(changed),
        }))
    }

    pub fn settings(&self) -> Settings {
        self.settings.lock().unwrap().clone()
    }

    pub fn save_settings(&self, mut s: Settings) -> Result<()> {
        s.max_parallel = s.max_parallel.clamp(1, 8);
        s.login_timeout_secs = s.login_timeout_secs.clamp(60, 900);
        s.save()?;
        *self.settings.lock().unwrap() = s;
        self.slot_free.notify_all();
        (self.changed)();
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
                Ok(Farm {
                    advice: state.as_ref().map(|s| advise(s, &cfg, now)).unwrap_or_default(),
                    state,
                    job: status.get(&i.index).cloned(),
                    selected: cfg.farms.contains(&i.index),
                    index: i.index,
                    vm: i.name,
                    rooted: i.rooted,
                    running: i.running,
                })
            })
            .collect()
    }

    pub fn history(&self, index: u32, from: i64) -> Result<Vec<Point>> {
        self.store.history(index, from)
    }

    /// Queues refreshes; at most `max_parallel` emulators are worked on at once. Farms already queued are skipped.
    pub fn refresh(self: &Arc<Self>, farms: &[u32], takeover: bool) {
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
            std::thread::spawn(move || me.work(index, takeover, &cancel));
        }
        (self.changed)();
    }

    pub fn cancel(&self, index: u32) {
        if let Some(c) = self.jobs.lock().unwrap().cancel.get(&index) {
            c.store(true, Ordering::Relaxed);
        }
        self.slot_free.notify_all();
    }

    /// Stops everything and waits until our emulators are closed, or `limit` passes.
    pub fn shut_down(&self, limit: std::time::Duration) {
        let mut jobs = self.jobs.lock().unwrap();
        jobs.cancel.values().for_each(|c| c.store(true, Ordering::Relaxed));
        self.slot_free.notify_all();
        let deadline = std::time::Instant::now() + limit;
        while !jobs.cancel.is_empty() {
            let left = deadline.saturating_duration_since(std::time::Instant::now());
            if left.is_zero() {
                break;
            }
            jobs = self.slot_free.wait_timeout(jobs, left).unwrap().0;
        }
    }

    pub fn busy(&self) -> bool {
        !self.jobs.lock().unwrap().cancel.is_empty()
    }

    fn work(&self, index: u32, takeover: bool, cancel: &AtomicBool) {
        let cancelled = || cancel.load(Ordering::Relaxed);
        {
            let mut jobs = self.jobs.lock().unwrap();
            while !cancelled() && jobs.running >= self.settings().max_parallel {
                jobs = self.slot_free.wait(jobs).unwrap();
            }
            jobs.running += 1;
        }
        let outcome = if cancelled() {
            None
        } else {
            let progress = |text: &str| {
                self.jobs.lock().unwrap().status.insert(index, Job::Running(text.into()));
                (self.changed)();
            };
            progress("Starting");
            let opt = Options { takeover, keep_open: false };
            match refresh(index, &self.settings(), opt, &progress, &cancelled)
                .and_then(|s| self.store.save(index, &s))
            {
                Ok(()) => None,
                Err(_) if cancelled() => None,
                Err(e) if e.is::<InUse>() => Some(Job::Inuse(e.to_string())),
                Err(e) => Some(Job::Failed(format!("{e:#}"))),
            }
        };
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
        (self.changed)();
    }
}

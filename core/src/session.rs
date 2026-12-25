//! A running game that is being listened to: what the server sends, as it arrives.

use crate::adb::{Device, PacketStream};
use crate::net::Decoder;
use crate::sfs::Message;
use crate::state::Collector;
use anyhow::{anyhow, bail, Result};
use serde_json::Value;
use std::collections::{HashMap, VecDeque};
use std::io::Read;
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

pub struct Session<'a> {
    pub dev: &'a Device,
    pub seen: Collector,
    pub decoder: Decoder,
    inbox: VecDeque<Message>,
    /// The newest message of each name.
    latest: HashMap<String, Value>,
    rx: Receiver<Vec<u8>>,
    _stream: PacketStream,
    cancelled: &'a dyn Fn() -> bool,
}

const LOGIN: &str = "push.init.small";

/// Keeps the login message's buildings and queues up to date with what later answers say about them.
fn update(login: &mut Value, news: &Value) {
    for (key, list) in [("buildInfo", "building_new"), ("queue", "queue_new")] {
        let new = &news[key];
        if new["uuid"].is_null() {
            continue;
        }
        if let Some(old) = login[list].as_array_mut().and_then(|v| v.iter_mut().find(|x| x["uuid"] == new["uuid"])) {
            *old = new.clone();
        }
    }
}

impl<'a> Session<'a> {
    /// Restarts the game, listening from before its first message.
    pub fn start(dev: &'a Device, key: &str, cancelled: &'a dyn Fn() -> bool) -> Result<Self> {
        dev.stop_game()?;
        let mut stream = dev.stream_packets()?;
        let mut pipe = stream.child.stdout.take().expect("piped");
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let mut buf = vec![0u8; 1 << 16];
            while let Ok(n) = pipe.read(&mut buf) {
                if n == 0 || tx.send(buf[..n].to_vec()).is_err() {
                    break;
                }
            }
        });
        let mut decoder = Decoder::new(key);
        // tcpdump announces itself with a file header; only then is it safe to start the game without missing the login.
        let first = rx
            .recv_timeout(Duration::from_secs(15))
            .map_err(|_| anyhow!("Could not listen to the game's traffic (tcpdump did not start)."))?;
        decoder.feed(&first)?;
        dev.start_game()?;
        Ok(Self { dev, seen: Collector::default(), decoder, inbox: VecDeque::new(), latest: HashMap::new(), rx, _stream: stream, cancelled })
    }

    pub fn check_cancelled(&self) -> Result<()> {
        if (self.cancelled)() {
            bail!("cancelled");
        }
        Ok(())
    }

    /// Takes in whatever arrives during `wait`; returns early once something did.
    pub fn listen(&mut self, wait: Duration) -> Result<()> {
        self.check_cancelled()?;
        match self.rx.recv_timeout(wait) {
            Ok(bytes) => {
                for m in self.decoder.feed(&bytes)? {
                    if !m.cmd.contains("chat") {
                        if let Some(login) = self.latest.get_mut(LOGIN) {
                            update(login, &m.params);
                        }
                        self.latest.insert(m.cmd.clone(), m.params.clone());
                        if m.cmd.contains("arena") {
                            // Several answers have the same name, but not the same content.
                            for (key, name) in [("targetArr", "arena rivals"), ("power", "arena power")] {
                                if !m.params[key].is_null() {
                                    self.latest.insert(name.into(), m.params.clone());
                                }
                            }
                        }
                        // All events share one name, and so do their scores.
                        let scored = m.cmd == "push.act.score.obtain";
                        if let Some(id) = m.params[if scored { "id" } else { "activityId" }].as_str() {
                            self.latest.insert(format!("{} {id}", m.cmd), m.params.clone());
                        }
                    }
                    self.inbox.push_back(m.clone());
                    if self.inbox.len() > 2000 {
                        self.inbox.pop_front();
                    }
                    self.seen.add(m);
                }
                Ok(())
            }
            Err(RecvTimeoutError::Timeout) => Ok(()),
            Err(RecvTimeoutError::Disconnected) => bail!("The connection to the emulator was lost."),
        }
    }

    /// Keeps listening for the whole time.
    pub fn pause(&mut self, time: Duration) -> Result<()> {
        let end = Instant::now() + time;
        while let Some(left) = end.checked_duration_since(Instant::now()).filter(|d| !d.is_zero()) {
            self.listen(left.min(Duration::from_millis(250)))?;
        }
        Ok(())
    }

    /// Forgets messages so far, so that a reply found afterwards belongs to what is done next.
    pub fn forget(&mut self) -> Result<()> {
        self.listen(Duration::ZERO)?;
        self.inbox.clear();
        Ok(())
    }

    /// The first message with one of these names since `forget`, waiting up to `limit` for it.
    ///
    /// A name with a `*` stands for all that contain the rest of it.
    pub fn reply(&mut self, names: &[&str], limit: Duration) -> Result<Option<Message>> {
        let end = Instant::now() + limit;
        loop {
            if let Some(i) = self.inbox.iter().position(|m| names.iter().any(|n| *n == m.cmd || n.contains('*') && m.cmd.contains(n.trim_matches('*')))) {
                return Ok(self.inbox.remove(i));
            }
            if Instant::now() > end {
                return Ok(None);
            }
            self.listen(Duration::from_millis(200))?;
        }
    }

    /// The newest message with this name since the game started, `Null` if there was none.
    pub fn last(&self, name: &str) -> &Value {
        self.latest.get(name).unwrap_or(&Value::Null)
    }

    /// Names of the messages since `forget`, for working out what a button causes.
    pub fn heard(&self) -> Vec<String> {
        let mut v: Vec<String> = self.inbox.iter().map(|m| m.cmd.clone()).collect();
        v.dedup();
        v
    }

    pub fn inbox(&self) -> impl Iterator<Item = &Message> {
        self.inbox.iter()
    }
}

#[cfg(test)]
mod tests {
    use super::update;
    use serde_json::json;

    #[test]
    fn login_stays_up_to_date() {
        let mut login = json!({"building_new": [{"uuid": 1, "lv": 4, "uT": 99}, {"uuid": 2, "lv": 7}], "queue_new": [{"uuid": 5, "uT": 99}]});
        update(&mut login, &json!({"buildInfo": {"uuid": 1, "lv": 5}}));
        update(&mut login, &json!({"queue": {"uuid": 5}}));
        update(&mut login, &json!({"buildInfo": {"uuid": 3}}));
        assert_eq!(login, json!({"building_new": [{"uuid": 1, "lv": 5}, {"uuid": 2, "lv": 7}], "queue_new": [{"uuid": 5}]}));
    }
}

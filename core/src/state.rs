//! What we know about one farm, taken from the messages the server sends at login.
//!
//! Only fields whose meaning was checked against the game's own screens are used here. Everything that can be missing is
//! an `Option`: "unknown" must never look like "zero".

use crate::sfs::Message;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;

/// Every farm gets the same number of truck runs and plunders a day (the game's "0/4" counters).
pub const TRUCKS_PER_DAY: i64 = 4;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FarmState {
    pub captured_at: i64,
    pub uid: String,
    pub name: String,
    pub server: Option<i64>,
    pub alliance: Option<String>,
    pub hq_level: Option<i64>,
    pub vip_level: Option<i64>,
    pub power: Option<i64>,
    pub diamonds: Option<i64>,
    pub fuel: Option<i64>,
    pub resources: Resources,
    pub shield_until: Option<i64>,
    /// Next daily reset.
    pub reset_at: Option<i64>,
    pub builders: Option<Slots>,
    pub labs: Option<Slots>,
    pub training: Vec<Training>,
    pub marches: Option<Slots>,
    pub wounded: Option<i64>,
    pub radar: Option<Radar>,
    pub trucks_sent: Option<i64>,
    pub trucks_plundered: Option<i64>,
    pub bounties: Option<Bounties>,
    pub donations: Option<Donations>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Resources {
    pub zent: Option<i64>,
    pub wood: Option<i64>,
    pub electricity: Option<i64>,
    pub steel: Option<i64>,
}

/// Things that work in parallel: builders, labs, marches. `busy_until` has one entry per busy slot (0 = no end time known).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Slots {
    pub total: usize,
    pub busy_until: Vec<i64>,
}

impl Slots {
    pub fn idle(&self, now: i64) -> usize {
        self.total.saturating_sub(self.busy_until.iter().filter(|&&t| t == 0 || t > now).count())
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Training {
    /// `None` when the queue is empty.
    pub done_at: Option<i64>,
    pub troops: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Radar {
    pub finished: usize,
    pub open: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Bounties {
    pub waiting: usize,
    /// End times of missions under way or finished but not collected.
    pub sent: Vec<i64>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Donations {
    pub available: i64,
    pub max: i64,
    pub refill_ms: i64,
}

/// Messages worth waiting for after login. The first one is essential, the others arrive within seconds of it.
pub const WANTED: [&str; 9] = [
    "push.init.small",
    "push.init.other",
    "get.detect.info",
    "train.data",
    "get.dispatch.mission.info",
    "al.science.refreshNum",
    "world.get.march.infos",
    "al.rank",
    "alliance.rank",
];

const TROOP_QUEUES: [i64; 3] = [1, 8, 9];
const LAB_QUEUE: i64 = 6;
const HEADQUARTERS: i64 = 400000;

/// Keeps the newest copy of each message we use, and nothing else.
#[derive(Default)]
pub struct Collector {
    latest: HashMap<&'static str, Value>,
}

impl Collector {
    pub fn add(&mut self, m: Message) {
        if let Some(name) = WANTED.iter().find(|w| **w == m.cmd) {
            self.latest.insert(name, m.params);
        }
    }

    pub fn logged_in(&self) -> bool {
        self.latest.contains_key(WANTED[0])
    }

    pub fn complete(&self) -> bool {
        WANTED.iter().all(|w| self.latest.contains_key(w))
    }

    pub fn state(&self, captured_at: i64) -> Option<FarmState> {
        let main = self.latest.get(WANTED[0])?;
        let get = |name: &str| self.latest.get(name);
        let user = &main["user"];
        let player = &main["playerInfo"];
        let res = &main["resource"];
        let buildings = main["building_new"].as_array();
        let queues = main["queue_new"].as_array();

        let powers = ["heroPower", "buildingPower", "sciencePower", "armyPower", "tankPower"].map(|k| int(&player[k]));
        let alliance_id = get("al.rank").and_then(|a| text(&a["allianceId"]));

        Some(FarmState {
            captured_at,
            uid: text(&user["uid"]).unwrap_or_default(),
            name: text(&user["name"]).unwrap_or_default(),
            server: int(&user["serverId"]),
            alliance: get("alliance.rank").zip(alliance_id).and_then(|(r, id)| {
                let row = list(&r["allianceRanking"]).iter().find(|x| {
                    ["allianceid", "allianceId", "uid", "aid"].iter().any(|k| x[*k].as_str() == Some(&id))
                })?;
                text(&row["abbr"])
            }),
            hq_level: buildings.and_then(|b| {
                b.iter().filter(|b| int(&b["bId"]) == Some(HEADQUARTERS)).filter_map(|b| int(&b["lv"])).max()
            }),
            vip_level: int(&main["vip"]["vipInfo"]["level"]),
            power: powers.into_iter().sum(),
            diamonds: int(&user["gold"]),
            fuel: int(&player["stamina"]),
            resources: Resources {
                zent: int(&res["money"]),
                wood: int(&res["wood"]),
                electricity: int(&res["electricity"]),
                steel: int(&res["steel"]),
            },
            shield_until: int(&main["defend_wall"]["protectEndTime"]),
            reset_at: int(&main["tomorrow"]).map(|t| if t < 100_000_000_000 { t * 1000 } else { t }),
            builders: main["user_robots"].as_array().zip(buildings).map(|(r, b)| Slots {
                total: r.len(),
                busy_until: b.iter().filter_map(|b| int(&b["uT"])).filter(|&t| t > captured_at).collect(),
            }),
            labs: queues.map(|q| {
                let labs: Vec<_> = q.iter().filter(|q| int(&q["type"]) == Some(LAB_QUEUE)).collect();
                Slots {
                    total: labs.len(),
                    busy_until: labs.iter().filter_map(|q| int(&q["uT"])).filter(|&t| t > 0).collect(),
                }
            }),
            training: queues.map(|q| q.iter().filter_map(training).collect()).unwrap_or_default(),
            marches: main["army_formation"].as_array().zip(get("world.get.march.infos")).map(|(f, m)| Slots {
                total: f.len(),
                // The end time of a march isn't mapped yet, so 0: out, return time unknown.
                busy_until: vec![0; list(&m["marchInfos"]).len().min(f.len())],
            }),
            wounded: main["hospital"].as_array().map(|h| h.iter().filter_map(|a| int(&a["dead"])).sum()),
            radar: get("get.detect.info").and_then(|d| d["events"].as_array()).map(|e| {
                let finished = e.iter().filter(|e| int(&e["state"]) == Some(1)).count();
                let open = e.iter().filter(|e| int(&e["state"]) == Some(0)).count();
                Radar { finished, open }
            }),
            trucks_sent: get("train.data").and_then(|t| int(&t["dailySendCount"])),
            trucks_plundered: get("train.data").and_then(|t| int(&t["dailyRobCount"])),
            bounties: get("get.dispatch.mission.info").and_then(|d| d["missions"].as_array()).map(|m| Bounties {
                waiting: m.iter().filter(|m| int(&m["startTime"]) == Some(0)).count(),
                sent: m
                    .iter()
                    .filter(|m| int(&m["startTime"]).unwrap_or(0) > 0 && int(&m["rewarded"]) == Some(0))
                    .filter_map(|m| int(&m["finishTime"]))
                    .collect(),
            }),
            donations: get("al.science.refreshNum").and_then(|d| {
                Some(Donations {
                    available: int(&d["useNum"])?,
                    max: int(&d["maxNum"])?,
                    refill_ms: int(&d["refreshTimeBlock"])?,
                })
            }),
        })
    }
}

fn training(q: &Value) -> Option<Training> {
    int(&q["type"]).filter(|t| TROOP_QUEUES.contains(t))?;
    let done_at = int(&q["uT"]).filter(|&t| t > 0);
    // itemId is "troop id;amount;flag"
    let troops = q["itemObj"]["itemId"].as_str().and_then(|s| s.split(';').nth(1)?.parse().ok()).unwrap_or(0);
    Some(Training { done_at, troops })
}

fn int(v: &Value) -> Option<i64> {
    v.as_i64().or_else(|| v.as_f64().map(|f| f as i64)).or_else(|| v.as_str()?.parse().ok())
}

fn text(v: &Value) -> Option<String> {
    v.as_str().filter(|s| !s.is_empty()).map(str::to_string)
}

fn list(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or(&[])
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn msg(cmd: &str, params: Value) -> Message {
        Message { cmd: cmd.into(), params }
    }

    #[test]
    fn reads_a_login() {
        let now = 1_000_000_000_000;
        let mut c = Collector::default();
        assert!(c.state(now).is_none());
        c.add(msg("chat.room.message", json!({"text": "private"})));
        c.add(msg("push.init.small", json!({
            "user": {"uid": "42", "name": "Test", "serverId": 1, "gold": 10},
            "playerInfo": {"heroPower": 1, "buildingPower": 2, "sciencePower": 3, "armyPower": 4, "tankPower": 5, "stamina": 7.0},
            "resource": {"wood": 3, "money": 4},
            "tomorrow": 1_000_000_100,
            "user_robots": [{}, {}, {}],
            "building_new": [{"bId": 400000, "lv": 9, "uT": now + 5}, {"bId": 1, "lv": 2, "uT": now - 5}, {"bId": 2, "lv": 1}],
            "queue_new": [
                {"type": 1, "uT": now - 10, "itemObj": {"itemId": "107007;145;0"}},
                {"type": 8, "itemObj": {}}, {"type": 6, "itemObj": {}}, {"type": 46, "itemObj": {}}],
            "army_formation": [{}, {}],
        })));
        assert!(c.logged_in() && !c.complete());
        assert_eq!(c.latest.len(), 1, "unwanted messages must not be kept");
        c.add(msg("get.detect.info", json!({"events": [{"state": 1}, {"state": 0}, {"state": 1}]})));
        c.add(msg("al.rank", json!({"allianceId": "x"})));
        c.add(msg("alliance.rank", json!({"allianceRanking": [{"allianceId": "y", "abbr": "NO"}, {"allianceId": "x", "abbr": "AVD"}]})));
        let s = c.state(now).unwrap();
        assert_eq!((s.name.as_str(), s.power, s.hq_level, s.fuel), ("Test", Some(15), Some(9), Some(7)));
        assert_eq!(s.alliance.as_deref(), Some("AVD"));
        assert_eq!(s.reset_at, Some(1_000_000_100_000));
        assert_eq!(s.builders.as_ref().map(|b| (b.idle(now), b.idle(now + 6))), Some((2, 3)));
        assert_eq!(s.labs.as_ref().map(|l| l.idle(now)), Some(1));
        assert_eq!(s.training, [Training { done_at: Some(now - 10), troops: 145 }, Training { done_at: None, troops: 0 }]);
        assert_eq!(s.radar, Some(Radar { finished: 2, open: 1 }));
        // Not sent, so unknown rather than zero.
        assert_eq!((s.trucks_sent, s.resources.electricity, s.marches), (None, None, None));
    }
}

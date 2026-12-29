//! What we know about one farm, taken from the messages the server sends at login.
//!
//! Only fields whose meaning was checked against the game's own screens are used here. Everything that can be missing is
//! an `Option`: "unknown" must never look like "zero".

use crate::growth;
use crate::items::{self, Bag};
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
    /// Where the base is on the map, X and Y.
    pub place: Option<(i64, i64)>,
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
    /// All troops there are, wounded ones too, and how many the farm may have.
    pub units: Option<Units>,
    pub marches: Option<Slots>,
    /// Waiting to be healed; troops already being healed are in `healing`.
    pub wounded: Option<i64>,
    pub healing: Option<Healing>,
    /// How much of each protected resource (food, wood, electricity) can't be plundered. Zent is not protected.
    pub protected: Option<i64>,
    pub radar: Option<Radar>,
    pub trucks_sent: Option<i64>,
    pub trucks_plundered: Option<i64>,
    pub bounties: Option<Bounties>,
    pub donations: Option<Donations>,
    /// How many of each item there are; only items the app has a use for.
    pub items: Option<Bag>,
    /// Highest level of each kind of building.
    pub levels: growth::Levels,
    /// How many times faster than usual the farm builds.
    pub build_speed: f64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Resources {
    pub zent: Option<i64>,
    pub food: Option<i64>,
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
pub struct Units {
    pub total: i64,
    pub cap: i64,
}

impl Units {
    pub fn full(&self) -> bool {
        self.cap > 0 && self.total >= self.cap
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Healing {
    pub troops: i64,
    pub done_at: i64,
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
const HOSPITAL_QUEUE: i64 = 3;
/// The builder who can only work on the current season's buildings.
const SEASON_BUILDER: i64 = 1007;
/// Entry of the `effect` table with the amount of wood the warehouses protect; food and electricity have the same amount.
const PROTECTED: &str = "30222";
/// Entry of the `effect` table with the greatest number of troops the farm may have.
const UNIT_CAP: &str = "40049";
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

    /// A field of the main login message, for working out what the game sends.
    pub fn login_field(&self, name: &str) -> Option<&Value> {
        self.latest.get(WANTED[0])?.get(name)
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
        // The fourth squad needs the monthly pass. It stays in the list when that has run out, but can't be sent.
        let me = get("al.rank").and_then(|a| list(&a["list"]).iter().find(|m| m["uid"].is_string() && m["uid"] == user["uid"]));
        let no_pass = me.and_then(|m| int(&m["monthCardEndTime"])).is_some_and(|end| end * 1000 < captured_at);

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
            place: int(&main["worldMainPoint"]).filter(|p| *p > 0).map(|p| (p % 1000 - 1, p / 1000)),
            hq_level: buildings.and_then(|b| {
                b.iter().filter(|b| int(&b["bId"]) == Some(HEADQUARTERS)).filter_map(|b| int(&b["lv"])).max()
            }),
            vip_level: int(&main["vip"]["vipInfo"]["level"]),
            power: powers.into_iter().sum(),
            diamonds: int(&user["gold"]),
            fuel: int(&player["stamina"]),
            resources: Resources {
                zent: int(&res["money"]),
                food: int(&res["metal"]), // the game's own name for it
                wood: int(&res["wood"]),
                electricity: int(&res["electricity"]),
                steel: int(&res["steel"]),
            },
            shield_until: int(&main["defend_wall"]["protectEndTime"]),
            reset_at: int(&main["tomorrow"]).map(|t| if t < 100_000_000_000 { t * 1000 } else { t }),
            builders: main["user_robots"].as_array().zip(buildings).map(|(r, b)| {
                // Hired builders stay in the list after their time is up.
                let mine = |r: &&Value| {
                    int(&r["robotId"]) != Some(SEASON_BUILDER)
                        && int(&r["expireTime"]).is_none_or(|t| t == 0 || t > captured_at)
                };
                let mine: Vec<_> = r.iter().filter(mine).collect();
                let finish = |r: &&Value| {
                    let site = int(&r["occupyUuid"]).filter(|&u| u != 0)?;
                    int(&b.iter().find(|b| int(&b["uuid"]) == Some(site))?["uT"]).filter(|&t| t > captured_at)
                };
                Slots { total: mine.len(), busy_until: mine.iter().filter_map(finish).collect() }
            }),
            labs: queues.map(|q| {
                let labs: Vec<_> = q.iter().filter(|q| int(&q["type"]) == Some(LAB_QUEUE)).collect();
                Slots {
                    total: labs.len(),
                    busy_until: labs.iter().filter_map(|q| int(&q["uT"])).filter(|&t| t > 0).collect(),
                }
            }),
            training: queues.map(|q| q.iter().filter_map(training).collect()).unwrap_or_default(),
            units: units(main),
            levels: growth::levels(main),
            build_speed: growth::build_speed(main),
            marches: main["army_formation"].as_array().zip(get("world.get.march.infos")).map(|(f, m)| Slots {
                total: f.iter().filter(|f| !(no_pass && int(&f["index"]) == Some(4))).count(),
                // The list also holds trucks and other players' marches (allies, attackers); ours name one of our
                // formations.
                busy_until: list(&m["marchInfos"])
                    .iter()
                    .filter(|m| int(&m["ownerFormationUuid"]).is_some_and(|u| f.iter().any(|f| int(&f["uuid"]) == Some(u))))
                    .map(march_back)
                    .collect(),
            }),
            wounded: main["hospital"].as_array().map(|h| h.iter().filter_map(|a| int(&a["dead"])).sum()),
            healing: queues.zip(main["hospital"].as_array()).and_then(|(q, h)| {
                let done_at = q.iter().filter(|q| int(&q["type"]) == Some(HOSPITAL_QUEUE)).filter_map(|q| int(&q["uT"])).max()?;
                let troops = h.iter().filter_map(|a| int(&a["heal"])).sum();
                (done_at > 0 && troops > 0).then_some(Healing { troops, done_at })
            }),
            protected: int(&main["effect"][PROTECTED]),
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
            items: bag(main),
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

fn bag(login: &Value) -> Option<Bag> {
    let mut bag = Bag::new();
    for i in login["items"].as_array()? {
        if let (Some(id), Some(n)) = (int(&i["itemId"]).and_then(|i| u32::try_from(i).ok()), int(&i["count"])) {
            if items::kept(id) {
                *bag.entry(id).or_default() += n;
            }
        }
    }
    Some(bag)
}

pub fn units(login: &Value) -> Option<Units> {
    let sum = |list: &str, keys: &[&str]| -> Option<i64> {
        Some(login[list].as_array()?.iter().map(|a| keys.iter().filter_map(|k| int(&a[*k])).sum::<i64>()).sum())
    };
    let total = sum("army", &["free", "march", "train"])? + sum("hospital", &["dead", "heal"])?;
    Some(Units { total, cap: int(&login["effect"][UNIT_CAP])? })
}

const GATHERING: i64 = 3;

/// When a march is home again, or 0 if that can't be told yet: on the way out, its end time is only the arrival.
fn march_back(m: &Value) -> i64 {
    let known = || {
        let end = int(&m["endTime"]).filter(|_| int(&m["status"]) == Some(GATHERING))?;
        let (dx, dy) = m["diffPoint"].as_str()?.split_once(';')?;
        let speed = m["speed"].as_f64().filter(|&s| s > 0.0)?; // tiles per second
        let tiles = dx.parse::<f64>().ok()?.hypot(dy.parse().ok()?);
        Some(end + (tiles / speed * 1000.0) as i64)
    };
    known().unwrap_or(0)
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
            "resource": {"wood": 3, "money": 4, "metal": 5},
            "effect": {"30222": 5278000.0, "40049": 145.0},
            "army": [{"id": "107208", "free": 100, "train": 10}, {"id": "107207"}],
            "items": [{"itemId": "200201", "count": 3}, {"itemId": "200201", "count": 1}, {"itemId": "210508", "count": 9}],
            "hospital": [{"dead": 2, "heal": 30}, {"dead": 0, "heal": 1}],
            "tomorrow": 1_000_000_100,
            // Busy, idle (its last job is over), hired until yesterday, and season only.
            "user_robots": [
                {"robotId": 1001, "expireTime": 0, "occupyUuid": 71}, {"robotId": 1003, "expireTime": 0, "occupyUuid": 72},
                {"robotId": 1002, "expireTime": now - 9, "occupyUuid": 73}, {"robotId": 1007, "expireTime": 0, "occupyUuid": 0}],
            "building_new": [
                {"uuid": 71, "bId": 400000, "lv": 9, "uT": now + 5}, {"uuid": 72, "bId": 1, "lv": 2, "uT": now - 5}, {"uuid": 73, "bId": 2, "lv": 1}],
            "queue_new": [
                {"type": 3, "uT": now + 50, "itemObj": {}},
                {"type": 1, "uT": now - 10, "itemObj": {"itemId": "107007;145;0"}},
                {"type": 8, "itemObj": {}}, {"type": 6, "itemObj": {}}, {"type": 46, "itemObj": {}}],
            "army_formation": [{"uuid": 11}, {"uuid": 12}],
        })));
        assert!(c.logged_in() && !c.complete());
        assert_eq!(c.latest.len(), 1, "unwanted messages must not be kept");
        c.add(msg("get.detect.info", json!({"events": [{"state": 1}, {"state": 0}, {"state": 1}]})));
        c.add(msg("al.rank", json!({"allianceId": "x"})));
        c.add(msg("alliance.rank", json!({"allianceRanking": [{"allianceId": "y", "abbr": "NO"}, {"allianceId": "x", "abbr": "AVD"}]})));
        assert_eq!(c.state(now).unwrap().marches, None, "not sent, so unknown rather than zero");
        // One of ours, an ally's, and a truck.
        c.add(msg("world.get.march.infos", json!({"marchInfos": [{"ownerFormationUuid": 12, "status": 3, "endTime": now + 1000, "speed": 0.5, "diffPoint": "3;-4"}, {"ownerFormationUuid": 99}, {"type": 15}]})));
        let s = c.state(now).unwrap();
        assert_eq!(s.marches, Some(Slots { total: 2, busy_until: vec![now + 11_000] }));
        // A fourth squad only counts with the monthly pass.
        let squads = |c: &mut Collector, end: i64| {
            c.add(msg("al.rank", json!({"allianceId": "x", "list": [{"uid": "7", "monthCardEndTime": -1}, {"uid": "77", "monthCardEndTime": end}]})));
            let login = c.latest.get_mut("push.init.small").unwrap();
            login["user"]["uid"] = "77".into();
            login["army_formation"] = json!([{"uuid": 11, "index": 1}, {"uuid": 12, "index": 2}, {"uuid": 13, "index": 4}]);
            c.state(now).unwrap().marches.unwrap().total
        };
        let mut with = Collector { latest: c.latest.clone(), ..Default::default() };
        assert_eq!((squads(&mut with, now / 1000 - 9), squads(&mut with, now / 1000 + 9)), (2, 3));
        assert_eq!((s.name.as_str(), s.power, s.hq_level, s.fuel), ("Test", Some(15), Some(9), Some(7)));
        assert_eq!(s.alliance.as_deref(), Some("AVD"));
        assert_eq!(s.reset_at, Some(1_000_000_100_000));
        assert_eq!(s.builders.as_ref().map(|b| (b.idle(now), b.idle(now + 6))), Some((1, 2)));
        assert_eq!((s.wounded, s.healing.as_ref().map(|h| (h.troops, h.done_at))), (Some(2), Some((31, now + 50))));
        assert_eq!((s.resources.food, s.protected), (Some(5), Some(5_278_000)));
        assert_eq!(s.units, Some(Units { total: 143, cap: 145 }));
        assert_eq!(s.items, Some([(200_201, 4)].into()));
        assert_eq!(s.labs.as_ref().map(|l| l.idle(now)), Some(1));
        assert_eq!(s.training, [Training { done_at: Some(now - 10), troops: 145 }, Training { done_at: None, troops: 0 }]);
        assert_eq!(s.radar, Some(Radar { finished: 2, open: 1 }));
        // Not sent, so unknown rather than zero.
        assert_eq!((s.trucks_sent, s.resources.electricity), (None, None));
    }
}

//! Where a building of the base is on the screen.
//!
//! Every farm arranges its base differently, but the view after login is always centred on the headquarters, and the
//! server sends every building's place on the grid. The camera looks down at a slant, so things get smaller towards the
//! top. Fitted to three pictures of a 540x960 screen with an error of about 2 pixels.

use serde_json::Value;

pub const HEADQUARTERS: i64 = 400_000;
pub const LAB: i64 = 403_000;
pub const HOSPITAL: i64 = 411_000;
pub const ARENA: i64 = 703_000;
/// Shooters, assaulters, riders.
pub const CAMPS: [i64; 3] = [423_000, 424_000, 425_000];
/// Farm, lumber mill, wind turbine, residence, smelter: one tap on any of their bubbles collects from all of them.
const PRODUCERS: [i64; 5] = [412_000, 413_000, 444_000, 409_000, 812_000];

#[derive(Debug, Clone, PartialEq)]
pub struct Building {
    pub kind: i64,
    pub uuid: i64,
    pub level: i64,
    /// Ground in the middle of the building, in the view after login.
    pub ground: (i32, i32),
}

impl Building {
    /// The round bubble that floats over it when it has something to say.
    pub fn bubble(&self) -> (i32, i32) {
        let up = if PRODUCERS.contains(&self.kind) { 43.0 } else { 46.0 };
        (self.ground.0, self.ground.1 - (up + (self.ground.1 - 480) as f64 * 0.045).round() as i32)
    }
}

const WALLS: i64 = 779_000;
const MILITARY_CENTER: i64 = 797_000;
const SMELTER: i64 = 812_000;

/// Edge length in tiles.
fn size(kind: i64) -> f64 {
    match kind {
        HEADQUARTERS | WALLS | MILITARY_CENTER => 4.0,
        SMELTER => 3.0,
        HOSPITAL => 2.0,
        k if PRODUCERS.contains(&k) => 2.0,
        _ => 3.0,
    }
}

fn on_screen(place: i64, size: f64) -> (i32, i32) {
    let half = (size - 1.0) / 2.0;
    let (x, y) = ((place % 80) as f64 - half - 44.0, (place / 80) as f64 - half - 18.0);
    to_screen((x + y + 2.2, x - y + 8.9))
}

/// Tiles to the right of and below the middle of the view.
pub type Tiles = (f64, f64);

const WIDTH: f64 = 24.1;
const HEIGHT: f64 = 16.0;
const SLANT: f64 = 0.0041;

pub fn to_screen((right, down): Tiles) -> (i32, i32) {
    let w = 1.0 - SLANT * down;
    ((270.0 + WIDTH * right / w).round() as i32, (480.0 + HEIGHT * down / w).round() as i32)
}

pub fn to_tiles((x, y): (i32, i32)) -> Tiles {
    let y = (y as f64 - 480.0) / HEIGHT;
    let down = y / (1.0 + SLANT * y);
    ((x as f64 - 270.0) / WIDTH * (1.0 - SLANT * down), down)
}

/// Where a point of the screen went when the ground moved by `by`.
pub fn shifted(point: (i32, i32), by: Tiles) -> (i32, i32) {
    let t = to_tiles(point);
    to_screen((t.0 + by.0, t.1 + by.1))
}

/// Every building of these kinds, from the login message.
pub fn buildings(login: &Value, kinds: &[i64]) -> Vec<Building> {
    let row = |b: &Value| {
        let kind = b["bId"].as_i64().filter(|k| kinds.contains(k))?;
        Some(Building {
            kind,
            uuid: b["uuid"].as_i64()?,
            level: b["lv"].as_i64().unwrap_or(0),
            ground: on_screen(b["pId"].as_i64().filter(|&p| p > 0)?, size(kind)),
        })
    };
    login["building_new"].as_array().into_iter().flatten().filter_map(row).collect()
}

/// The part of the screen where the base isn't covered by buttons.
pub fn uncovered((x, y): (i32, i32)) -> bool {
    (75..460).contains(&x) && (190..790).contains(&y)
}

/// The same for the menu that opens below a building: it reaches 60 to each side of it and about 140 down, and the bubble
/// for helping allies can lie on it at the right.
pub fn has_room(at: (i32, i32)) -> bool {
    uncovered(at) && (140..375).contains(&at.0) && at.1 < 620
}

/// The producer nearest to the middle of the screen.
pub fn producer(login: &Value) -> Option<Building> {
    let middle = |b: &Building| (b.ground.0 - 270).pow(2) + (b.ground.1 - 470).pow(2);
    buildings(login, &PRODUCERS).into_iter().filter(|b| b.level > 0).min_by_key(middle)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Places from a real base, positions measured on its picture.
    #[test]
    fn finds_buildings() {
        let at = |kind: i64, x: i64, y: i64| {
            buildings(&json!({"building_new": [{"bId": kind, "uuid": 1, "lv": 5, "pId": y * 80 + x}]}), &[kind])[0].bubble()
        };
        let near = |(x, y): (i32, i32), (a, b): (i32, i32)| (x - a).abs() <= 12 && (y - b).abs() <= 12;
        assert!(near(at(423_000, 36, 19), (105, 432)));
        assert!(near(at(425_000, 36, 22), (180, 388)));
        assert!(near(at(424_000, 45, 19), (325, 575)));
        assert!(near(at(LAB, 47, 13), (224, 712)));
        assert!(near(at(413_000, 37, 28), (368, 318)));
        assert!(near(at(412_000, 39, 28), (417, 345)));
        assert!(near(at(409_000, 41, 28), (465, 375)));
        assert!(near(at(444_000, 43, 28), (515, 405)));
    }
}

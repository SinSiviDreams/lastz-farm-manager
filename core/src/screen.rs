//! Works out what the game is showing, from the text on a screenshot and a few colours.

use crate::base::{self, Tiles};
use crate::ocr::{read_ink, read_part, Ink, Line};
use anyhow::{bail, Context, Result};
use std::cell::RefCell;

/// Every emulator must have this size; the positions used here depend on it.
pub const SIZE: (usize, usize) = (540, 960);

/// x, y, width, height.
pub type Area = (i32, i32, i32, i32);
pub const ANYWHERE: Area = (0, 0, 540, 960);

pub struct Shot {
    pub png: Vec<u8>,
    rgb: Vec<u8>,
    pub lines: Vec<Line>,
    /// Small areas where something was looked for in vain, for [`Shot::look_closer`].
    missed: RefCell<Vec<Area>>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Place {
    City,
    World,
    /// "Exit the game?", after going back once too often.
    ExitDialog,
    /// Anything else, with the title at the top if there is one.
    Other(String),
}

/// Letters and digits only, in lower case, with look-alikes made the same: recognition is unsure about those.
fn plain(s: &str) -> String {
    let same = |c| match c {
        'i' | '1' | '|' | 'í' | 'ì' | 'ï' => 'l',
        '0' | 'ö' | 'ó' | 'ò' => 'o',
        'ä' | 'á' | 'à' | 'å' => 'a',
        'é' | 'è' | 'ë' => 'e',
        'ü' | 'ú' | 'ù' => 'u',
        c => c,
    };
    s.chars().filter(|c| c.is_alphanumeric() || *c == '|').flat_map(char::to_lowercase).map(same).collect()
}

/// Whether recognised text says `want`. One wrong letter is allowed in longer words ("Tiain" for "Train").
fn same(text: &str, want: &str) -> bool {
    let (a, b) = (plain(text), plain(want));
    let wrong = || a.chars().zip(b.chars()).filter(|(x, y)| x != y).count();
    a == b || (b.chars().count() >= 5 && a.chars().count() == b.chars().count() && wrong() == 1)
}

/// "578.5K" and the like. Recognition may take a zero for the letter O.
pub(crate) fn amount(s: &str) -> Option<i64> {
    let s = s.trim().replace(['O', 'o'], "0").replace(',', "");
    let (number, times) = match s.chars().last()? {
        'K' | 'k' => (&s[..s.len() - 1], 1e3),
        'M' => (&s[..s.len() - 1], 1e6),
        'B' => (&s[..s.len() - 1], 1e9),
        _ => (s.as_str(), 1.0),
    };
    // Sometimes a gap is seen before the letter: "53.31 M".
    Some((number.trim_end().parse::<f64>().ok()? * times).round() as i64)
}

/// Adds what a second reading found that the first one did not.
fn add(lines: &mut Vec<Line>, more: Vec<Line>) {
    for l in more {
        if !lines.iter().any(|w| (w.x - l.x).abs() < 12 && (w.y - l.y).abs() < 8 && plain(&w.text) == plain(&l.text)) {
            lines.push(l);
        }
    }
}

/// Where to tap when Android says that the game isn't responding: on Wait. It only needs time, on a busy computer.
pub(crate) fn not_responding(lines: &[Line]) -> Option<(i32, i32)> {
    lines.iter().find(|l| plain(&l.text).contains(&plain("isn't responding")))?;
    Some(lines.iter().find(|l| plain(&l.text) == plain("Wait")).map_or((181, 573), Line::centre))
}

fn inside(l: &Line, a: Area) -> bool {
    let (x, y) = l.centre();
    (a.0..a.0 + a.2).contains(&x) && (a.1..a.1 + a.3).contains(&y)
}

impl Shot {
    pub fn new(png: Vec<u8>) -> Result<Self> {
        let rgb = pixels(&png)?;
        // White lettering first: that is what buttons and titles have, and it is read more reliably on its own.
        let mut lines = read_ink(&png, Ink::White)?;
        add(&mut lines, read_ink(&png, Ink::Any)?);
        Ok(Self { png, rgb, lines, missed: RefCell::default() })
    }

    /// Reads the small areas again in which something was looked for in vain, each on its own: a short word can be lost
    /// among everything else on the screen. Returns whether there were any.
    pub fn look_closer(&mut self) -> Result<bool> {
        let missed = self.missed.take();
        for (x, y, w, h) in &missed {
            // A little more than the area, but still on the picture.
            let (left, top) = ((x - 8).max(0), (y - 8).max(0));
            let part = (left, top, (x + w + 8).min(SIZE.0 as i32) - left, (y + h + 8).min(SIZE.1 as i32) - top);
            for ink in [Ink::White, Ink::Any] {
                let more = read_part(&self.png, ink, Some(part))?;
                add(&mut self.lines, more);
            }
        }
        Ok(!missed.is_empty())
    }

    /// A line that says exactly this (ignoring case, spaces and punctuation).
    pub fn find(&self, text: &str, area: Area) -> Option<&Line> {
        let here = || self.lines.iter().filter(|l| inside(l, area));
        let found = here().find(|l| plain(&l.text) == plain(text)).or_else(|| here().find(|l| same(&l.text, text)));
        const SMALL: i32 = 50_000;
        if found.is_none() && area.2 * area.3 <= SMALL && !self.missed.borrow().contains(&area) {
            self.missed.borrow_mut().push(area);
        }
        found
    }

    /// Where one of several names in a row is, such as those of tabs. Neighbours are often read as one line. Not for
    /// buttons: "Help" is also a part of "Help All".
    pub fn find_name(&self, name: &str, area: Area) -> Option<(i32, i32)> {
        if let Some(l) = self.find(name, area) {
            return Some(l.centre());
        }
        let rows = self.lines.iter().filter(|l| (area.1..area.1 + area.3).contains(&l.centre().1));
        rows.flat_map(|l| (0..l.words.len()).flat_map(move |a| (a + 1..=l.words.len()).map(move |b| (l, &l.words[a..b])))).find_map(|(l, run)| {
            let text: String = run.iter().map(|w| w.0.as_str()).collect();
            let (first, last) = (run.first()?, run.last()?);
            let x = (first.1 + last.1 + last.2) / 2;
            (same(&text, name) && (area.0..area.0 + area.2).contains(&x)).then_some((x, l.centre().1))
        })
    }

    pub fn all(&self, text: &str, area: Area) -> Vec<&Line> {
        let mut found: Vec<&Line> = Vec::new();
        for l in self.lines.iter().filter(|l| inside(l, area) && same(&l.text, text)) {
            if !found.iter().any(|f| (f.x - l.x).abs() < 20 && (f.y - l.y).abs() < 12) {
                found.push(l);
            }
        }
        found
    }

    /// Whether any line contains this text.
    pub fn says(&self, text: &str) -> bool {
        self.says_in(text, ANYWHERE)
    }

    pub fn says_in(&self, text: &str, area: Area) -> bool {
        let want = plain(text);
        self.lines.iter().any(|l| inside(l, area) && plain(&l.text).contains(&want))
    }

    pub fn lines_in(&self, area: Area) -> impl Iterator<Item = &Line> {
        self.lines.iter().filter(move |l| inside(l, area))
    }

    /// "38/42" and the like.
    pub fn fraction(&self, area: Area) -> Option<(i64, i64)> {
        self.lines_in(area).find_map(|l| {
            let (a, b) = l.text.split_once('/')?;
            Some((amount(a.split_whitespace().last()?)?, amount(b.split_whitespace().next()?)?))
        })
    }

    /// A single number.
    pub fn number(&self, area: Area) -> Option<i64> {
        self.lines_in(area).find_map(|l| amount(&l.text))
    }

    /// Centres of the white symbols in this area: open missions on the radar.
    pub fn white_icons(&self, a: Area) -> Vec<(i32, i32)> {
        let white = |x, y| {
            let (r, g, b) = self.colour(x, y);
            r.min(g).min(b) > 185
        };
        let points = |cx: i32, cy: i32| {
            let line = |c: i32| (c - 18..c + 18).step_by(2);
            line(cy).flat_map(|y| line(cx).map(move |x| (x, y))).filter(|&(x, y)| white(x, y)).count()
        };
        let grid = (a.1..a.1 + a.3).step_by(4).flat_map(|y| (a.0..a.0 + a.2).step_by(4).map(move |x| (x, y)));
        let mut all: Vec<_> = grid.map(|(x, y)| (points(x, y), x, y)).filter(|p| p.0 > 62).collect();
        all.sort_by_key(|p| std::cmp::Reverse(p.0));
        let mut found: Vec<(i32, i32)> = Vec::new();
        for (_, x, y) in all {
            if found.iter().all(|f| (f.0 - x).pow(2) + (f.1 - y).pow(2) > 40 * 40) {
                found.push((x, y));
            }
        }
        // A finished one is a chest with a red dot.
        found.retain(|f| !self.is_badge((f.0 + 6, f.1 - 36, 32, 30)));
        found
    }

    /// Centres of the chests on the radar: finished missions, each with a red dot at its top right.
    pub fn radar_chests(&self, a: Area) -> Vec<(i32, i32)> {
        let red = |x, y| {
            let (r, g, b) = self.colour(x, y);
            r > 170 && g < 92 && b < 92
        };
        let dot = |x: i32, y: i32| {
            let near = [(0, 0), (4, 0), (-4, 0), (0, 4), (0, -4), (3, 3), (-3, 3), (3, -3), (-3, -3)];
            near.iter().all(|d| red(x + d.0, y + d.1)) && ![(13, 0), (0, -13), (10, -10)].iter().any(|d| red(x + d.0, y + d.1))
        };
        let mut found: Vec<(i32, i32)> = Vec::new();
        for y in a.1..a.1 + a.3 {
            for x in a.0..a.0 + a.2 {
                let chest = (x - 21, y + 20);
                if dot(x, y) && found.iter().all(|f| (f.0 - chest.0).abs() > 16 || (f.1 - chest.1).abs() > 16) {
                    found.push(chest);
                }
            }
        }
        found
    }

    /// The button with a truck in the column at the left. Its place depends on which others are there: that of the arena
    /// and that of the bounties come and go.
    pub fn truck_button(&self) -> Option<(i32, i32)> {
        // What is white of it, every other pixel. The scenery behind changes, the button does not.
        const ICON: [&str; 9] = [
            ".......#########.",
            "#####.#########..",
            "#...#.#########..",
            "..###.#########..",
            "#####.#########..",
            "#####.#########..",
            ".##.#.###.##.#...",
            "...#.###.#..#....",
            ".###.....####....",
        ];
        let white = |x, y| {
            let (r, g, b) = self.colour(x, y);
            r.min(g).min(b) > 170
        };
        let wrong = |y: i32| -> usize {
            let row = |(j, line): (usize, &&str)| {
                let at = move |i: usize| (30 - 14 + 2 * i as i32, y - 8 + 2 * j as i32);
                line.bytes().enumerate().filter(|&(i, c)| white(at(i).0, at(i).1) != (c == b'#')).count()
            };
            ICON.iter().enumerate().map(row).sum()
        };
        let (off, y) = (420..780).map(|y| (wrong(y), y)).min()?;
        (off <= 20).then_some((30, y))
    }

    /// Centres of the blue square pins with a player's face: allies who ask for help on the radar.
    pub fn ally_pins(&self, a: Area) -> Vec<(i32, i32)> {
        let blue = |x, y| {
            let (r, g, b) = self.colour(x, y);
            r.abs_diff(60) < 10 && g.abs_diff(150) < 10 && b.abs_diff(219) < 10
        };
        let corners = [(-23, -23), (23, -23), (-23, 20), (23, 20)];
        let mut found: Vec<(i32, i32)> = Vec::new();
        for y in a.1..a.1 + a.3 {
            for x in a.0..a.0 + a.2 {
                if corners.iter().all(|c| blue(x + c.0, y + c.1)) && found.iter().all(|f| (f.0 - x).abs() > 20 || (f.1 - y).abs() > 20) {
                    found.push((x, y));
                }
            }
        }
        found
    }

    /// The main button under the pale window that describes something on the map. For when its name can't be read against
    /// the scenery.
    pub fn map_button(&self) -> Option<(i32, i32)> {
        let pale = |y| {
            let (r, g, b) = self.colour(122, y);
            r.abs_diff(242) < 14 && g.abs_diff(238) < 14 && b.abs_diff(227) < 14
        };
        let bottom = (380..640).rev().find(|&y| (0..12).all(|d| pale(y - d)))?;
        Some((270, bottom + 137))
    }

    /// The number in "Owned: 3" and the like.
    pub fn number_after(&self, word: &str, area: Area) -> Option<i64> {
        self.lines.iter().filter(|l| inside(l, area)).find_map(|l| {
            let (label, n) = l.text.split_once(':')?;
            (plain(label) == plain(word)).then(|| amount(n))?
        })
    }

    pub fn title(&self) -> String {
        let l = self.lines.iter().find(|l| l.y < 40 && l.h >= 13 && (190..350).contains(&l.centre().0));
        l.map(|l| l.text.trim().to_string()).unwrap_or_default()
    }

    pub fn place(&self) -> Place {
        const CORNER: Area = (430, 905, 110, 55);
        if self.says("Exit the game") {
            Place::ExitDialog
        } else if self.find("World", CORNER).is_some() {
            Place::City
        } else if self.find("Headquarters", CORNER).is_some() {
            Place::World
        } else {
            Place::Other(self.title())
        }
    }

    pub fn colour(&self, x: i32, y: i32) -> (u8, u8, u8) {
        let i = (y.clamp(0, SIZE.1 as i32 - 1) as usize * SIZE.0 + x.clamp(0, SIZE.0 as i32 - 1) as usize) * 3;
        (self.rgb[i], self.rgb[i + 1], self.rgb[i + 2])
    }

    /// The round red X under the pop-ups the game opens by itself.
    pub fn close_button(&self) -> Option<(i32, i32)> {
        let red = |x, y| {
            let (r, g, b) = self.colour(x, y);
            (90..215).contains(&r) && g < 80 && b < 80
        };
        let white = |x, y| {
            let (r, g, b) = self.colour(x, y);
            r > 195 && g > 185 && b > 180
        };
        for y in 480..935 {
            for x in 261..280 {
                let cross = [(0, 0), (6, 6), (-6, 6), (6, -6), (-6, -6)].iter().all(|(dx, dy)| white(x + dx, y + dy));
                if cross && [(18, 0), (-18, 0), (0, 18), (0, -18)].iter().all(|(dx, dy)| red(x + dx, y + dy)) {
                    return Some((x, y));
                }
            }
        }
        None
    }

    /// The white arrow at the bottom left that leads back.
    pub fn has_arrow(&self) -> bool {
        let white = |x, y| {
            let (r, g, b) = self.colour(x, y);
            r.min(g).min(b) > 205
        };
        let dark = |x, y| {
            let (r, g, b) = self.colour(x, y);
            r.max(g).max(b) < 90
        };
        [30, 38, 46].iter().all(|&x| white(x, 913)) && dark(57, 913)
    }

    /// The green circle with an arrow in a building's round menu. The word under it can't be read on every ground.
    pub fn upgrade_button(&self) -> Option<(i32, i32)> {
        let green = |x, y| {
            let (r, g, b) = self.colour(x, y);
            (70..=130).contains(&r) && (150..=205).contains(&g) && (45..=110).contains(&b) && g - r > 55
        };
        let white = |x, y| {
            let (r, g, b) = self.colour(x, y);
            r.min(g).min(b) > 215
        };
        let circle = |x, y| {
            white(x, y) && green(x, y - 19) && green(x, y + 18) && [-8, 0, 8].iter().all(|d| green(x - 15, y + d) && green(x + 15, y + d))
        };
        (200..860).flat_map(|y| (60..525).map(move |x| (x, y))).find(|&(x, y)| circle(x, y))
    }

    /// How far the ground of the base moved between this picture and a later one, looking around where it should have
    /// gone. `None` if there is nothing on them to recognise it by.
    pub fn moved(&self, after: &Shot, expected: Tiles) -> Option<Tiles> {
        let grey = |s: &Shot, (x, y)| {
            let (r, g, b) = s.colour(x, y);
            r as i32 + g as i32 + b as i32
        };
        // Average difference if it had moved by this much; only where neither picture is covered by buttons.
        let off = |by: Tiles, step: usize| {
            let (mut sum, mut n) = (0i64, 0i64);
            for y in (200..780).step_by(step) {
                for x in (80..455).step_by(step) {
                    let to = base::shifted((x, y), by);
                    if base::uncovered(to) {
                        sum += (grey(self, (x, y)) - grey(after, to)).abs().min(200) as i64;
                        n += 1;
                    }
                }
            }
            if n * (step * step) as i64 >= 12_000 { sum as f64 / n as f64 } else { f64::MAX }
        };
        let around = |(x, y): Tiles, reach: i32, size: f64| {
            (-reach..=reach).flat_map(move |a| (-reach..=reach).map(move |b| (x + a as f64 * size, y + b as f64 * size)))
        };
        let mut rough: Vec<_> = around(expected, 24, 0.12).map(|d| (off(d, 12), d)).collect();
        rough.sort_by(|a, b| a.0.total_cmp(&b.0));
        let usual = rough[rough.len() / 2].0;
        let close = rough.iter().take(8).flat_map(|r| around(r.1, 1, 0.05));
        let (diff, by) = close.map(|d| (off(d, 7), d)).min_by(|a, b| a.0.total_cmp(&b.0))?;
        (diff < usual * 0.75).then_some(by)
    }

    /// Prices written as "needed/available".
    pub fn prices(&self, area: Area) -> Vec<(i64, i64)> {
        let mut found: Vec<(i32, (i64, i64))> = Vec::new();
        for l in self.lines.iter().filter(|l| inside(l, area)) {
            let Some(p) = l.text.split_once('/').and_then(|(n, h)| Some((amount(n)?, amount(h)?))) else { continue };
            if !found.iter().any(|(x, _)| (x - l.x).abs() < 40) {
                found.push((l.x, p));
            }
        }
        found.into_iter().map(|(_, p)| p).collect()
    }

    /// The game paints buttons that cost diamonds (or real money) gold; harmless ones are green or blue.
    pub fn is_gold(&self, button: &Line) -> bool {
        let y = button.centre().1;
        // Just beside the lettering, on the button itself.
        [button.x - 14, button.x + button.w + 14].iter().any(|&x| {
            let (r, g, b) = self.colour(x, y);
            r > 215 && (150..230).contains(&g) && b < 120
        })
    }

    /// The game paints the button for what it advises green, and others that cost nothing special blue.
    pub fn is_green(&self, button: &Line) -> bool {
        let (r, g, b) = self.colour(button.x - 14, button.centre().1);
        !self.is_gold(button) && g > r && g as i32 > b as i32 + 40
    }

    /// The green plus of something that can still be filled.
    pub fn is_plus(&self, at: (i32, i32)) -> bool {
        let (r, g, b) = self.colour(at.0, at.1);
        g > 170 && r < 130 && b < 130
    }

    /// Whether there is a red dot (with or without a number) in this area.
    pub fn is_badge(&self, a: Area) -> bool {
        let red = |x, y| {
            let (r, g, b) = self.colour(x, y);
            r > 170 && g < 92 && b < 92 && r - g.max(b) > 120
        };
        let n = (a.1..a.1 + a.3).flat_map(|y| (a.0..a.0 + a.2).map(move |x| (x, y))).filter(|&(x, y)| red(x, y)).count();
        n > 60
    }

    /// The orange thumbs-up on the tech the alliance leaders recommend.
    pub fn thumbs_up(&self) -> Option<(i32, i32)> {
        let yellow = |x, y| {
            let (r, g, b) = self.colour(x, y);
            r > 245 && g > 215 && (60..115).contains(&b)
        };
        let orange = |x, y| {
            let (r, g, b) = self.colour(x, y);
            (170..215).contains(&r) && (35..100).contains(&g) && b < 40
        };
        for y in 110..870 {
            for x in 20..520 {
                if yellow(x, y)
                    && [-2, 3, 5].iter().all(|d| yellow(x + d, y))
                    && orange(x - 12, y)
                    && orange(x + 12, y)
                    && [-2, 1, 4].iter().all(|d| orange(x + d, y + 12))
                {
                    return Some((x, y));
                }
            }
        }
        None
    }

    /// The diamond count in the city's top right corner.
    pub fn diamonds(&self) -> Option<i64> {
        const COUNTER: Area = (440, 5, 95, 32);
        self.lines.iter().filter(|l| inside(l, COUNTER)).find_map(|l| {
            let t = l.text.trim_end_matches(['+', ' ']);
            // Only a clean number like 16,144 counts; "New" and misreadings don't.
            (t.len() > 2 && t.chars().all(|c| c.is_ascii_digit() || c == ',')).then(|| t.replace(',', "").parse().ok())?
        })
    }
}

fn pixels(png: &[u8]) -> Result<Vec<u8>> {
    let mut r = png::Decoder::new(png).read_info()?;
    let mut data = vec![0; r.output_buffer_size()];
    let info = r.next_frame(&mut data)?;
    if (info.width as usize, info.height as usize) != SIZE {
        bail!("The emulator's screen is {}x{}; it must be {}x{}.", info.width, info.height, SIZE.0, SIZE.1);
    }
    let step = match (info.color_type, info.bit_depth) {
        (png::ColorType::Rgb, png::BitDepth::Eight) => 3,
        (png::ColorType::Rgba, png::BitDepth::Eight) => 4,
        _ => bail!("unexpected screenshot format"),
    };
    Ok(data.chunks_exact(step).flat_map(|p| [p[0], p[1], p[2]]).collect::<Vec<_>>())
        .and_then(|v| (v.len() == SIZE.0 * SIZE.1 * 3).then_some(v).context("incomplete screenshot"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_amounts() {
        assert_eq!(["578.5K", "67.OM", "1,200", "12", "x"].map(amount), [Some(578_500), Some(67_000_000), Some(1200), Some(12), None]);
        let l = |text: &str, y| Line { text: text.into(), x: 150, y, w: 60, h: 14, words: vec![] };
        assert_eq!(not_responding(&[l("Last Z isn't responding", 480), l("Close app", 520), l("Wait", 566)]), Some((180, 573)));
        assert_eq!(not_responding(&[l("Wait", 566)]), None);
        assert!(same("Tiain", "Train") && same("ClåimAlI", "Claim All") && !same("Heat", "Heal") && !same("Trade", "Train"));
    }

    /// Real screenshots stay out of git (they show other players), so this only runs where they exist.
    #[test]
    fn recognises_real_screens() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../research/screens");
        let shot = |n: &str| Some(Shot::new(std::fs::read(dir.join(format!("{n}.png"))).ok()?).unwrap());
        let Some(city) = shot("r_03") else { return };
        assert_eq!((city.place(), city.diamonds(), city.close_button()), (Place::City, Some(16144), None));
        assert_eq!(shot("26_world").unwrap().place(), Place::World);
        for (file, title) in [("36_al_help", "Help"), ("23_alliance", "Alliance"), ("34_al_gifts", "Alliance Gifts"), ("r_11", "Hospital")] {
            assert_eq!(shot(file).unwrap().place(), Place::Other(title.into()));
        }
        assert!(shot("36_al_help").unwrap().find("Help All", (180, 890, 180, 60)).is_some());
        if let Some(tech) = shot("s_tech") {
            let (x, y) = tech.thumbs_up().unwrap();
            assert!((x - 122).abs() < 4 && (y - 570).abs() < 5);
            assert_eq!(city.thumbs_up(), None);
            let donate = shot("s_tech2").unwrap();
            let gold = |x| donate.is_gold(donate.find("Donate", (x, 675, 180, 35)).unwrap());
            assert!(!gold(274));
            assert!(donate.is_gold(donate.lines.iter().find(|l| l.y > 675 && l.x < 160).unwrap()));
        }
        if let Some(train) = shot("u_tr3") {
            assert_eq!(train.prices((60, 590, 420, 50)), [(578_500, 67_900_000), (578_500, 67_000_000)]);
            let green = train.find("Train", (310, 885, 175, 40)).unwrap();
            assert!(!train.is_gold(green) && train.is_gold(train.find("Finish Now", (120, 885, 175, 40)).unwrap()));
        }
        if let Some(mail) = shot("t_mail") {
            let tabs = [135, 226, 315, 46].map(|x| mail.is_badge((x - 10, 52, 50, 26)));
            assert_eq!(tabs, [true; 4]);
            assert_eq!(shot("t_mail_sys").unwrap().is_badge((394, 52, 50, 26)), false, "Recharge has none");
        }
        for popup in ["01_city", "50_live", "r_01", "r_02"] {
            assert!(shot(popup).unwrap().close_button().is_some(), "{popup}");
        }
        // Screens on which a task once got stuck.
        if let Some(mut train) = shot("fail_vm5-train") {
            const TRAIN: Area = (310, 885, 175, 40);
            assert!(train.find("Train", TRAIN).is_some() || train.look_closer().unwrap() && train.find("Train", TRAIN).is_some());
            assert_eq!(shot("fail_vm5-collect").unwrap().place(), Place::City, "crossed swords are no pop-up");
            let best = shot("u_tr3").unwrap();
            assert!(best.is_green(best.find("Train", TRAIN).unwrap()));
            const TABS: Area = (75, 930, 465, 28);
            let events = shot("fail_vm5-furylord").unwrap();
            assert!(events.find_name("The Tyrant", TABS).is_some_and(|(x, _)| (x - 159).abs() < 9) && events.find_name("Furylord", TABS).is_none());
            const TILES: Area = (62, 668, 416, 28);
            let search = shot("fail_vm2-gather").unwrap();
            let x = |name| search.find_name(name, TILES).map(|at| at.0 / 50);
            assert_eq!(["Lumberyard", "Farmland", "Power Plant", "Mining Zone"].map(x), [None, Some(3), Some(5), Some(8)]);
            let duel = shot("fail_vm2-freebies").unwrap();
            assert!(duel.says("Total Score") && !duel.says("Today's Theme"));
            assert_eq!(shot("fail_vm5-rallies").unwrap().place(), Place::Other("Conflict Intel".into()));
            assert!(shot("fail_vm5-research").unwrap().find("Complete", (300, 290, 185, 130)).is_some());
        }
        if let Some(radar) = shot("fail_vm3-radar") {
            let near = |a: (i32, i32), b: (i32, i32)| (a.0 - b.0).abs() < 8 && (a.1 - b.1).abs() < 8;
            let chests = radar.radar_chests((85, 200, 370, 420));
            assert!(chests.len() == 3 && [(369, 360), (322, 497), (396, 519)].iter().all(|c| chests.iter().any(|f| near(*c, *f))), "{chests:?}");
            let trucks = |n: &str| shot(n).unwrap().truck_button().map(|b| b.1);
            assert_eq!([trucks("fail_vm3-arena"), trucks("fail_vm5-collect"), trucks("r_03"), trucks("fail_vm5-gather"), trucks("36_al_help")], [Some(657), Some(597), Some(597), Some(657), None]);
        }
        for none in ["36_al_help", "26_world", "r_08", "r_11", "24_vip", "q_02"] {
            assert_eq!(shot(none).unwrap().close_button(), None, "{none}");
        }
    }
}

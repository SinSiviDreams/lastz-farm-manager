//! For working out new actions: keeps one farm open and takes steps from a file, one at a time.
//! `drive VM DIR`: put a step in DIR/in; the screen's text and the server's messages come back in DIR/out.
//! Steps: `look`, `tap X Y`, `back`, `swipe X Y X Y`, `city`, `show COMMAND [length]`, `wait SECONDS`, `end`.

use anyhow::{Context, Result};
use farm_core::{refresh, screen::Shot, session::Session, settings::Settings, state::FarmState};
use std::fmt::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let vm = args.next().context("VM number")?.parse()?;
    let dir: PathBuf = args.next().context("folder")?.into();
    let cfg = Settings::load()?;
    let opt = refresh::Options { takeover: true, ..Default::default() };
    let mut work = |s: &mut Session, _: &FarmState| {
        s.pause(Duration::from_secs(5))?;
        std::fs::write(dir.join("out"), "ready\n")?;
        loop {
            s.pause(Duration::from_millis(200))?;
            let Ok(step) = std::fs::read_to_string(dir.join("in")) else { continue };
            std::fs::remove_file(dir.join("in"))?;
            if step.trim() == "end" {
                return Ok(false);
            }
            let out = run(s, &step, &dir).unwrap_or_else(|e| format!("error: {e:#}\n"));
            std::fs::write(dir.join("out.new"), out)?;
            std::fs::rename(dir.join("out.new"), dir.join("out"))?;
        }
    };
    refresh::refresh(vm, &cfg, opt, &|t| eprintln!("{t}"), &|| false, &mut work)?;
    Ok(())
}

fn run(s: &mut Session, step: &str, dir: &Path) -> Result<String> {
    let w: Vec<&str> = step.split_whitespace().collect();
    let n = |i: usize| -> Result<i32> { Ok(w.get(i).context("a number is missing")?.parse()?) };
    let mut out = String::new();
    if w[0] == "show" {
        let name = w[1].replace('/', " "); // "hero.event.info.get/60002" is one event
        let max = w.get(2).map_or(Ok(3000), |n| n.parse())?;
        for m in s.inbox().filter(|m| m.cmd == name) {
            writeln!(out, "{}", m.params.to_string().chars().take(max).collect::<String>())?;
        }
        if out.is_empty() {
            writeln!(out, "earlier: {}", s.last(&name).to_string().chars().take(max).collect::<String>())?;
        }
        return Ok(out);
    }
    if w[0] != "look" {
        s.forget()?;
    }
    let before = if w[0] == "swipe" { Some(Shot::new(s.dev.screenshot_png()?)?) } else { None };
    match w[0] {
        "tap" => s.dev.tap(n(1)?, n(2)?)?,
        "back" => s.dev.back()?,
        "swipe" => s.dev.swipe((n(1)?, n(2)?), (n(3)?, n(4)?), n(5).unwrap_or(600) as u32)?,
        "wait" => s.pause(Duration::from_secs(n(1)? as u64))?,
        _ => {}
    }
    s.pause(Duration::from_millis(1800))?;
    let shot = Shot::new(s.dev.screenshot_png()?)?;
    std::fs::write(dir.join("screen.png"), &shot.png)?;
    if let Some(b) = before {
        writeln!(out, "moved {:?}", b.moved(&shot, ((n(3)? - n(1)?) as f64 / 24.1, (n(4)? - n(2)?) as f64 / 16.0)))?;
    }
    writeln!(out, "{:?} close {:?} diamonds {:?}", shot.place(), shot.close_button(), shot.diamonds())?;
    let mut lines: Vec<_> = shot.lines.iter().collect();
    lines.sort_by_key(|l| (l.y / 8, l.x));
    for l in lines {
        write!(out, "[{},{}] {}  ", l.centre().0, l.centre().1, l.text)?;
    }
    writeln!(out)?;
    for m in s.inbox().filter(|m| !m.cmd.contains("chat")) {
        writeln!(out, "  < {} {}", m.cmd, m.params.to_string().chars().take(160).collect::<String>())?;
    }
    Ok(out)
}

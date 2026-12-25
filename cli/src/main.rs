//! Command line for testing and scripting the same code the desktop app uses.

use anyhow::{bail, Context, Result};
use farm_core::{actions, advice::advise, emulator::LdPlayer, now_ms, ocr, refresh, profile::{Mode, Profile}, session::Session, settings::{data_dir, Settings}, sfs::Message, state::*, store::Store, tasks::Task};

const USAGE: &str = "lzfm list                                   LDPlayer instances
lzfm refresh VM [--takeover] [--keep-open]  read one farm and print it
        [--show NAME,NAME]                  also print these fields of the login message
        [--do TASK,TASK [--really]]         rehearse these tasks, or really do them
lzfm snapshot FILE.json                     the same, from a saved lastz_query.py snapshot
lzfm ocr FILE.png [--white]                 the text on a screenshot (only white letters)";

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let flag = |f: &str| args.iter().any(|a| a == f);
    let cfg = Settings::load()?;
    match args.first().map(String::as_str) {
        Some("list") => {
            for i in LdPlayer::new(&cfg.ldconsole).list()? {
                println!("{:>3}  {:<22} root {:<5} {}", i.index, i.name, i.rooted, if i.running { "running" } else { "" });
            }
            Ok(())
        }
        Some("refresh") => {
            let vm = args.get(1).context(USAGE)?;
            let all = LdPlayer::new(&cfg.ldconsole).list()?;
            let inst = all
                .iter()
                .find(|i| i.index.to_string() == *vm || i.name == *vm || i.name.split(" (").next() == Some(vm))
                .with_context(|| format!("no VM called {vm}"))?;
            let opt = refresh::Options { takeover: flag("--takeover"), keep_open: flag("--keep-open"), ..Default::default() };
            let start = std::time::Instant::now();
            let say = |s: &str| eprintln!("{:>4}s  {s}", start.elapsed().as_secs());
            let show = args.iter().skip_while(|a| *a != "--show").nth(1).cloned().unwrap_or_default();
            let act = args.iter().skip_while(|a| *a != "--do").nth(1).cloned();
            let store = Store::open(&data_dir()?.join("farms.db"))?;
            let mut work = |s: &mut Session, state: &FarmState| {
                for name in show.split(',').filter(|n| !n.is_empty()) {
                    println!("{name}: {}", s.seen.login_field(name).unwrap_or(&serde_json::Value::Null));
                }
                let Some(name) = &act else { return Ok(false) };
                let find = |n: &str| serde_json::from_value::<Task>(n.into()).with_context(|| format!("no task called {n}"));
                let tasks = name.split(',').map(find).collect::<Result<Vec<_>>>()?;
                let began = now_ms();
                let mode = if flag("--really") { Mode::Act } else { Mode::Rehearse };
                let changed = actions::run(s, state, inst.index, &Profile { mode, ..cfg.profile(inst.index) }, &tasks, &store, &say, &|| false)?;
                for e in store.actions(inst.index, 50)?.iter().rev().filter(|e| e.at >= began) {
                    println!("{:?} {}: {}", e.outcome, e.task.key(), e.text);
                }
                Ok(changed)
            };
            let read = refresh::refresh(inst.index, &cfg, opt, &say, &|| false, &mut work)?;
            say(if read.new_key.is_some() { "done; the decoder key in the settings is out of date" } else { "done" });
            print(&read.state, &cfg)
        }
        Some("snapshot") => {
            let file = args.get(1).context(USAGE)?;
            let v: serde_json::Value = serde_json::from_slice(&std::fs::read(file)?)?;
            let mut c = Collector::default();
            let mut at = 0;
            for m in v["messages"].as_array().context("not a snapshot")? {
                if m["dir"] == "recv" {
                    at = at.max((m["ts"].as_f64().unwrap_or(0.0) * 1000.0) as i64);
                    c.add(Message { cmd: m["cmd"].as_str().unwrap_or("").into(), params: m["params"].clone() });
                }
            }
            print(&c.state(at).context("no login in this snapshot")?, &cfg)
        }
        Some("ocr") => {
            let start = std::time::Instant::now();
            let ink = if flag("--white") { ocr::Ink::White } else { ocr::Ink::Any };
            for l in ocr::read_ink(&std::fs::read(args.get(1).context(USAGE)?)?, ink)? {
                println!("{:>4},{:<4} {:>3}x{:<3} {}", l.x, l.y, l.w, l.h, l.text);
            }
            eprintln!("{} ms", start.elapsed().as_millis());
            Ok(())
        }
        _ => bail!("usage:\n{USAGE}"),
    }
}

fn print(s: &FarmState, cfg: &Settings) -> Result<()> {
    println!("{}", serde_json::to_string_pretty(s)?);
    let now = now_ms();
    for a in advise(s, cfg, now) {
        let since = a.since.map(|t| format!("  (for {} h)", (now - t) / 3_600_000)).unwrap_or_default();
        println!("[{:?}] {}{since}", a.level, a.text);
    }
    Ok(())
}

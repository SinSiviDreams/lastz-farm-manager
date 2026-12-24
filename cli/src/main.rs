//! Command line for testing and scripting the same code the desktop app uses.

use anyhow::{bail, Context, Result};
use farm_core::{advice::advise, emulator::LdPlayer, now_ms, refresh, settings::Settings, sfs::Message, state::*};

const USAGE: &str = "lzfm list                                   LDPlayer instances
lzfm refresh VM [--takeover] [--keep-open]  read one farm and print it
lzfm snapshot FILE.json                     the same, from a saved lastz_query.py snapshot";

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
            let opt = refresh::Options { takeover: flag("--takeover"), keep_open: flag("--keep-open") };
            let start = std::time::Instant::now();
            let say = |s: &str| eprintln!("{:>4}s  {s}", start.elapsed().as_secs());
            let state = refresh::refresh(inst.index, &cfg, opt, &say, &|| false)?;
            say("done");
            print(&state, &cfg)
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

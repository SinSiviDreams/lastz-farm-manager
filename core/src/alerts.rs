//! One message about everything new that needs attention, sent to Windows and, if a webhook is set, to Discord.

use crate::advice::{Advice, Kind, Level};
use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::time::Duration;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Alerts {
    pub windows: bool,
    /// Empty = off. Anyone who has this address can post to the channel, so it is treated like a password.
    pub discord_webhook: String,
    pub kinds: BTreeSet<Kind>,
}

impl Default for Alerts {
    fn default() -> Self {
        use Kind::*;
        Self { windows: false, discord_webhook: String::new(), kinds: [Troops, Builders, Labs, Marches, Donations, Shield, Failed].into() }
    }
}

impl Alerts {
    pub fn on(&self) -> bool {
        self.windows || !self.discord_webhook.is_empty()
    }
}

/// What one farm needs, in words, with only the chosen kinds.
#[derive(Debug, Clone)]
pub struct Need {
    pub vm: u32,
    pub farm: String,
    pub items: Vec<(Kind, String)>,
}

impl Need {
    pub fn new(vm: u32, farm: &str, advice: &[Advice], failed: Option<&str>, kinds: &BTreeSet<Kind>) -> Self {
        let mut items: Vec<_> = failed.map(|_| (Kind::Failed, "could not be checked".to_string())).into_iter().collect();
        // Notes such as "some donations available" are nothing to report, except when something is about to be lost.
        let worth_it = |a: &&Advice| a.level != Level::Note || matches!(a.kind, Kind::Shield | Kind::Exposed);
        items.extend(advice.iter().filter(worth_it).map(|a| (a.kind, a.text.clone())));
        items.retain(|(k, _)| kinds.contains(k));
        Self { vm, farm: farm.into(), items }
    }
}

/// Title and text for the farms that have something not mentioned before, or `None`. `told` is what the last message for
/// each farm covered; a kind that went away and came back counts as new.
pub fn message(needs: &[Need], told: &BTreeSet<(u32, Kind)>) -> Option<(String, String)> {
    let new = |n: &Need, k: Kind| !told.contains(&(n.vm, k));
    let lines: Vec<String> = needs
        .iter()
        .filter_map(|n| {
            let mut items: Vec<&str> = Vec::new();
            for (k, text) in &n.items {
                if new(n, *k) && !items.contains(&text.as_str()) {
                    items.push(text);
                }
            }
            (!items.is_empty()).then(|| format!("{}: {}", n.farm, items.join("; ")))
        })
        .collect();
    let title = match lines.len() {
        0 => return None,
        1 => "1 farm needs attention".to_string(),
        n => format!("{n} farms need attention"),
    };
    Some((title, lines.join("\n")))
}

pub fn valid_webhook(url: &str) -> bool {
    url.is_empty()
        || ["https://discord.com/api/webhooks/", "https://discordapp.com/api/webhooks/"].iter().any(|p| url.starts_with(p))
}

pub fn send_discord(webhook: &str, title: &str, text: &str) -> Result<()> {
    if webhook.is_empty() || !valid_webhook(webhook) {
        bail!("That is not a Discord webhook address.");
    }
    post(webhook, title, text)
}

fn post(url: &str, title: &str, text: &str) -> Result<()> {
    // Discord refuses more than 2000 characters.
    let mut content = format!("**{title}**\n{text}");
    if content.chars().count() > 1900 {
        content = content.chars().take(1900).collect::<String>() + "…";
    }
    // Farm names come from the game: don't let one ping a whole server.
    let body = serde_json::json!({ "content": content, "allowed_mentions": { "parse": [] } });
    match ureq::post(url).timeout(Duration::from_secs(20)).send_json(body) {
        Ok(_) => Ok(()),
        // The error text of ureq contains the address, which must not end up on screen.
        Err(ureq::Error::Status(code, _)) => bail!("Discord answered with error {code}. Check the webhook address."),
        Err(ureq::Error::Transport(t)) => bail!("Discord could not be reached ({}).", t.kind()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    fn need(vm: u32, items: &[(Kind, &str)]) -> Need {
        Need { vm, farm: format!("F{vm}"), items: items.iter().map(|(k, t)| (*k, t.to_string())).collect() }
    }

    #[test]
    fn one_message_with_only_what_is_new() {
        let needs = [need(1, &[(Kind::Builders, "1 builder idle"), (Kind::Labs, "1 lab idle")]), need(2, &[(Kind::Failed, "could not be checked")]), need(3, &[])];
        let (title, text) = message(&needs, &BTreeSet::from([(1, Kind::Labs)])).unwrap();
        assert_eq!(title, "2 farms need attention");
        assert_eq!(text, "F1: 1 builder idle\nF2: could not be checked");
        let all: BTreeSet<_> = [(1, Kind::Builders), (1, Kind::Labs), (2, Kind::Failed)].into();
        assert_eq!(message(&needs, &all), None);
    }

    #[test]
    fn posts_json_without_pings() {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/x", l.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let (mut c, _) = l.accept().unwrap();
            let mut got = Vec::new();
            let mut buf = [0; 4096];
            while !String::from_utf8_lossy(&got).ends_with('}') {
                let n = c.read(&mut buf).unwrap();
                got.extend_from_slice(&buf[..n]);
            }
            c.write_all(b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n").unwrap();
            String::from_utf8(got).unwrap()
        });
        post(&url, "Hi", "@everyone").unwrap();
        let got = server.join().unwrap();
        assert!(got.contains(r#""content":"**Hi**\n@everyone""#) && got.contains(r#""allowed_mentions":{"parse":[]}"#), "{got}");
        assert!(send_discord("http://example.com/api/webhooks/1", "a", "b").is_err(), "only Discord");
    }
}

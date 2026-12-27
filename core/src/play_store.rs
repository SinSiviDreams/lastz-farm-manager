//! Installs a Last Z update from the Play Store: opens the game's page and presses Update.
//!
//! The page is read as text through Android's accessibility dump, so nothing is pressed unless the page is Last Z's and the
//! button says exactly "Update". Same approach as the user's `update-lastz.ps1`.

use crate::adb::{Device, PACKAGE};
use anyhow::{bail, Result};
use std::time::{Duration, Instant};

const LIMIT: Duration = Duration::from_secs(20 * 60);
const DUMP: &str = "/data/local/tmp/lzfm-ui.xml";

#[derive(Debug, PartialEq)]
enum Page {
    /// Update is offered; where to press.
    Update(i32, i32),
    Busy,
    Current,
    Unknown,
}

/// `Ok(true)` once a newer version is installed, `Ok(false)` if there is none.
pub fn update(dev: &Device, progress: &dyn Fn(&str), cancelled: &dyn Fn() -> bool) -> Result<bool> {
    progress("Looking for an update");
    let before = dev.game_version();
    let open = || dev.shell(&format!("am start -a android.intent.action.VIEW -d market://details?id={PACKAGE}"));
    dev.stop_game()?;
    open()?;
    let deadline = Instant::now() + LIMIT;
    let mut pressed: Option<Instant> = None;
    let mut unknown = 0;
    while Instant::now() < deadline {
        for _ in 0..10 {
            if cancelled() {
                bail!("cancelled");
            }
            std::thread::sleep(Duration::from_millis(500));
        }
        let updated = before.zip(dev.game_version()).is_some_and(|(a, b)| b > a);
        dev.close_ads(); // the page can't be read, or its button pressed, through one
        // The old file must not be read again if a new dump fails.
        let xml = dev.shell(&format!("rm -f {DUMP}; uiautomator dump {DUMP} >/dev/null 2>&1; cat {DUMP}; rm -f {DUMP}"));
        let page = read_page(&xml.unwrap_or_default());
        if page != Page::Unknown {
            unknown = 0;
        }
        match page {
            Page::Update(x, y) => {
                // Pressed again only if the first press clearly did nothing.
                if pressed.is_none_or(|t| t.elapsed() > Duration::from_secs(45)) {
                    dev.tap(x, y)?;
                    pressed = Some(Instant::now());
                    progress("Updating Last Z");
                }
            }
            Page::Busy => {
                pressed.get_or_insert_with(Instant::now); // the Play Store was already updating by itself
                progress("Updating Last Z");
            }
            Page::Current if updated => return Ok(true),
            Page::Current if pressed.is_none() => return Ok(false),
            Page::Current => {} // finishing the installation
            Page::Unknown => {
                unknown += 1;
                if unknown > 18 {
                    bail!("its page could not be read (is this VM signed in to Google Play?).");
                }
                if unknown % 4 == 0 {
                    open()?;
                }
            }
        }
    }
    bail!("it took longer than 20 minutes.")
}

fn read_page(xml: &str) -> Page {
    let labels: Vec<(&str, &str)> = xml
        .split("<node ")
        .skip(1)
        .flat_map(|n| [(attr(n, "text"), n), (attr(n, "content-desc"), n)])
        .filter_map(|(label, n)| Some((label.filter(|l| !l.is_empty())?, n)))
        .collect();
    let has = |f: &dyn Fn(&str) -> bool| labels.iter().any(|(l, _)| f(l));
    if !has(&|l| l.starts_with("Last Z")) {
        return Page::Unknown;
    }
    // Checked first: while downloading, the page shows Cancel next to a greyed-out Open.
    let working = ["Cancel", "Pending", "Installing", "Downloading"];
    if has(&|l| working.iter().any(|w| l.starts_with(w)) || is_percent(l)) {
        return Page::Busy;
    }
    if let Some((x, y)) = labels.iter().find(|(l, _)| *l == "Update").and_then(|(_, n)| centre(attr(n, "bounds")?)) {
        return Page::Update(x, y);
    }
    if has(&|l| l == "Open" || l == "Play") {
        return Page::Current;
    }
    Page::Unknown
}

/// "45%" or "45% of 1.2 GB", but not "50% off".
fn is_percent(l: &str) -> bool {
    l.split_once('%').is_some_and(|(n, rest)| {
        !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) && (rest.is_empty() || rest.trim_start().starts_with("of "))
    })
}

fn attr<'a>(node: &'a str, name: &str) -> Option<&'a str> {
    let start = node.find(&format!("{name}=\""))? + name.len() + 2;
    node[start..].split('"').next()
}

/// Middle of "[x1,y1][x2,y2]".
fn centre(bounds: &str) -> Option<(i32, i32)> {
    let n: Vec<i32> = bounds.split(['[', ']', ',']).filter(|s| !s.is_empty()).map(|s| s.parse().ok()).collect::<Option<_>>()?;
    let [x1, y1, x2, y2] = n[..] else { return None };
    Some(((x1 + x2) / 2, (y1 + y2) / 2))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(labels: &[&str]) -> Page {
        let nodes: String = labels
            .iter()
            .map(|l| format!(r#"<node index="0" text="{l}" class="x" content-desc="" bounds="[20,300][520,340]" />"#))
            .collect();
        read_page(&format!("<hierarchy>{nodes}</hierarchy>"))
    }

    #[test]
    fn reads_the_store_page() {
        let game = "Last Z: Survival Shooter";
        assert_eq!(page(&[game, "Uninstall", "Update"]), Page::Update(270, 320));
        assert_eq!(page(&[game, "Cancel", "Open"]), Page::Busy);
        assert_eq!(page(&[game, "45% of 1.2 GB", "Open"]), Page::Busy);
        assert_eq!(page(&[game, "50% off", "Open"]), Page::Current);
        assert_eq!(page(&[game, "What's new", "Update available"]), Page::Unknown);
        assert_eq!(page(&["Another Game", "Update"]), Page::Unknown, "never press Update for another app");
        assert_eq!(read_page(""), Page::Unknown);
    }
}

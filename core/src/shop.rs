//! The alliance shop, and recruiting heroes with tickets.

use crate::actions::{Game, ARROW};
use crate::events;
use crate::now_ms;
use crate::screen::{Area, Shot};
use anyhow::{bail, Context, Result};
use serde_json::Value;
use std::time::Duration;

struct Ware {
    /// The task's option with the number per week.
    option: &'static str,
    item: &'static str,
    /// Words that are in its name.
    name: &'static [&'static str],
    title: &'static str,
    price: i64,
}

const WARES: [Ware; 5] = [
    Ware { option: "tickets", item: "230100", name: &["Recruitment Ticket"], title: "recruitment tickets", price: 3_500 },
    Ware { option: "shield8", item: "200410", name: &["8h", "Shield"], title: "8-hour shields", price: 6_000 },
    Ware { option: "shield24", item: "200411", name: &["24h", "Shield"], title: "24-hour shields", price: 20_000 },
    Ware { option: "fragments", item: "210315", name: &["Fragment"], title: "hero fragments", price: 1_200 },
    Ware { option: "speedups", item: "242119", name: &["Speedup Choice"], title: "1-hour speed-up chests", price: 2_000 },
];

fn int(v: &Value) -> i64 {
    v.as_i64().unwrap_or(0)
}

/// How many to buy: what is missing this week, as far as the stock and the points allow.
fn number(wanted: i64, goods: &Value, points: i64, price: i64) -> i64 {
    (wanted - int(&goods["userBuyCount"])).min(int(&goods["count"])).min(points / price).max(0)
}

fn open_shop(g: &mut Game) -> Result<Value> {
    let alliance = g.alliance()?;
    g.open_when(&alliance, (194, 693), "the alliance shop", in_shop)?;
    Ok(g.s.last("new.al.shop.show").clone())
}

fn in_shop(s: &Shot) -> bool {
    s.says("Purchase limit refreshes")
}

pub(crate) fn alliance_shop(g: &mut Game) -> Result<()> {
    let wanted = |g: &Game, w: &Ware| g.option(w.option).parse::<i64>().unwrap_or(0);
    if WARES.iter().all(|w| wanted(g, w) == 0) {
        return Ok(());
    }
    let keep: i64 = g.option("keep").parse().unwrap_or(0);
    let stock = open_shop(g)?;
    let mut points = int(&stock["accPoint"]);
    for w in &WARES {
        let Some(goods) = goods(&stock, w) else { continue };
        let n = number(wanted(g, w), goods, points - keep, w.price);
        if n > 0 {
            points = buy(g, w, n, points)?;
        }
    }
    Ok(())
}

/// Buys one shield of so many hours. Returns whether it did.
pub(crate) fn buy_shield(g: &mut Game, hours: i64) -> Result<bool> {
    let w = WARES.iter().find(|w| w.option == format!("shield{hours}")).context("no such shield")?;
    let keep: i64 = g.option("keep").parse().unwrap_or(0);
    let stock = open_shop(g)?;
    let points = int(&stock["accPoint"]);
    let left = goods(&stock, w).map_or(0, |x| int(&x["count"]));
    if left < 1 || points - keep < w.price {
        let why = if left < 1 { "are sold out for this week".to_string() } else { format!("cost {} of the {points} alliance points", w.price) };
        g.remark(format!("No shield bought: {} {why}", w.title));
        return Ok(false);
    }
    Ok(buy(g, w, 1, points)? < points)
}

fn goods<'v>(stock: &'v Value, w: &Ware) -> Option<&'v Value> {
    stock["goods"].as_array()?.iter().find(|x| x["goodsId"] == w.item)
}

/// Buys `n` in the open shop. Returns the points that are left.
fn buy(g: &mut Game, w: &Ware, n: i64, points: i64) -> Result<i64> {
    let Some(dialog) = find(g, w)? else {
        g.remark(format!("The shop does not show {} at the usual price", w.title));
        return Ok(points);
    };
    const COUNT: Area = (348, 597, 76, 28);
    const TOTAL: Area = (330, 530, 100, 28);
    for _ in 1..n {
        g.s.dev.tap(321, 611)?;
        g.s.pause(Duration::from_millis(250))?;
    }
    g.s.pause(Duration::from_millis(600))?;
    let dialog = if n > 1 { g.look()? } else { dialog };
    // The same number can be read twice, once cut short.
    let total = dialog.lines_in(TOTAL).any(|l| crate::screen::amount(&l.text) == Some(n * w.price));
    if !total || dialog.number(COUNT).is_some_and(|c| c != n) {
        bail!("The shop does not show the price expected for {n} {}. Nothing was bought.", w.title);
    }
    // Gold, but it is paid in alliance points: the total was just checked.
    let r = g.press_free(&dialog, "Buy", (185, 690, 170, 30), &["new.al.shop.buy.usr"], &format!("Buy {}: {n} for {} alliance points", w.title, n * w.price))?;
    g.achieved(format!("Bought {}: {n}", w.title));
    g.dismiss_reward()?;
    g.wait_for("the alliance shop", in_shop)?;
    Ok(r.params["accPoint"].as_i64().unwrap_or(points - n * w.price))
}

/// Opens the purchase of this item, wherever it is in the shop.
fn find(g: &mut Game, w: &Ware) -> Result<Option<Shot>> {
    const NAME: Area = (90, 262, 360, 32);
    const PRICES: Area = (60, 400, 420, 465);
    let open = |s: &Shot| s.says("Unit Price");
    // Back to the top first.
    g.s.dev.swipe((270, 430), (270, 850), 500)?;
    g.s.pause(Duration::from_secs(1))?;
    for _ in 0..3 {
        let shot = g.look()?;
        let mut at: Vec<(i32, i32)> = shot.lines_in(PRICES).filter(|l| crate::screen::amount(&l.text) == Some(w.price)).map(|l| l.centre()).collect();
        at.dedup_by(|a, b| (a.0 - b.0).abs() < 30 && (a.1 - b.1).abs() < 15);
        for at in at {
            g.s.dev.tap(at.0, at.1)?;
            let Ok(dialog) = g.wait_at_most(4, "the purchase", open) else { continue };
            if w.name.iter().all(|word| dialog.says_in(word, NAME)) {
                return Ok(Some(dialog));
            }
            g.tap((449, 216))?;
        }
        g.s.dev.swipe((270, 780), (270, 500), 700)?;
        g.s.pause(Duration::from_secs(1))?;
    }
    Ok(None)
}

pub(crate) fn recruit(g: &mut Game) -> Result<()> {
    let number = |g: &Game, key: &str| g.option(key).parse::<i64>().unwrap_or(0);
    // Heroes score twice for four hours a week.
    let best_time = events::plan(now_ms()).save.iter().any(|a| a.what.starts_with("Hero") && a.twice && a.from <= now_ms());
    let mut budget = number(g, "daily") - g.today("daily");
    let mut kind = "daily";
    if best_time && number(g, "saved") > g.today("saved") {
        (budget, kind) = (number(g, "saved") - g.today("saved"), "saved");
    }
    if budget <= 0 {
        return Ok(());
    }
    const ONE: Area = (75, 772, 172, 28);
    const TEN: Area = (292, 772, 172, 28);
    let city = g.to_city()?;
    let heroes = g.open_when(&city, (48, 920), "the heroes", |s| s.find("Recruit", (185, 895, 170, 40)).is_some())?;
    let ready = |s: &Shot| s.find("Hero Recruitment", (30, 655, 330, 45)).is_some() && s.find("Recruit x1", ONE).is_some();
    let mut shot = g.open_when(&heroes, (270, 915), "hero recruitment", ready)?;
    let mut used = 0;
    while budget > 0 {
        // The price is only ever tickets while there are enough; otherwise it would offer a purchase.
        let have = shot.number((470, 14, 55, 28)).context("The number of recruitment tickets could not be read.")?;
        let n = if budget >= 10 && have >= 10 { 10 } else { 1 };
        if have < n {
            break;
        }
        let (label, area) = if n == 10 { ("Recruit x10", TEN) } else { ("Recruit x1", ONE) };
        g.press_free(&shot, label, area, &["lottery.hero.card"], &format!("Recruit with {n} ticket{}", if n == 1 { "" } else { "s" }))?;
        budget -= n;
        used += n;
        g.count(kind, n);
        g.done = vec![format!("Recruited heroes with {used} ticket{}", if used == 1 { "" } else { "s" })];
        // The cards turn over one by one; the arrow leads back.
        g.s.pause(Duration::from_secs(3))?;
        for _ in 0..12 {
            shot = g.look()?;
            if ready(&shot) {
                break;
            }
            g.tap(ARROW)?;
        }
        if !ready(&shot) {
            bail!("The way back from the recruited heroes was not found.");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::number;
    use serde_json::json;

    #[test]
    fn buys_within_all_limits() {
        let goods = |bought: i64, stock: i64| json!({"userBuyCount": bought, "count": stock});
        assert_eq!(number(10, &goods(0, 40), 1_000_000, 3_500), 10);
        assert_eq!(number(10, &goods(4, 40), 1_000_000, 3_500), 6);
        assert_eq!(number(10, &goods(0, 3), 1_000_000, 3_500), 3);
        assert_eq!((number(10, &goods(0, 40), 7_100, 3_500), number(10, &goods(0, 40), -5, 3_500), number(1, &goods(2, 9), 99_999, 10)), (2, 0, 0));
    }
}

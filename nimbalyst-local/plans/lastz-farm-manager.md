---
planStatus:
  planId: plan-lastz-farm-manager
  title: Last Z Farm Manager
  status: in-development
  planType: initiative
  priority: high
  owner: Michael
  stakeholders: []
  tags: [rust, emulator, last-z]
  created: "2026-12-24"
  updated: "2026-12-25T12:46:00.000Z"
  progress: 85
---

# Last Z Farm Manager

A Windows app in Rust that looks after a fleet of Last Z farm accounts on LDPlayer. You set goals per farm; it reads
each farm's real state, does the most valuable safe work, and tells you what needs you.

## The short version

- **Existing bots work blind.** The ones that publish how they work tap on timers and match pictures. None that we found
  plans across accounts, manages resources being looted, or explains what a farm is wasting.
- **We can read exact state.** The game sends it at login, and `lastz-beepboop` already decodes it. Large
  replies are scrambled with a key from the game client, which the app reads from local settings, never from this repository. Use
  packets to *know*, screenshots to *confirm*, and ordinary taps to *act*.
- **First release is read-only**: a dashboard of what every farm is wasting. It is useful on its own and carries no
  risk of spending anything.

> [!WARNING]
> **This breaks the game's rules.** The [terms](https://last-z.com/terms/en/tos.html) (30 April 2026) ban automation
> software and bots, and allow termination without reinstatement. Several farms in one alliance on one IP address are easy to
> link, and that could reach your main. Only use accounts you can afford to lose. This plan includes no features for
> hiding from detection, and can't promise safety.

## What the game showed

Checked on Ern (HQ 27, VIP 8, state 124) on 24 December 2026. Navigation only: nothing was claimed, spent or sent.

| Seen on Ern | Source |
|---|---|
| All 3 troop queues finished on **22 November**; 440 troops appear uncollected | packets |
| 2 of 3 builders and the lab idle; 3 of 3 marches idle | screen |
| 0/4 trucks sent, 0/4 plundered; 0/6 bounty slots used, 9 missions waiting | both agree |
| 7 of 8 radar events finished but unclaimed | both agree |
| 20/20 alliance tech donations stacked, so no more accrue | packets |
| 20,183 fuel unused against a 150 regeneration cap | both agree |
| No shield since 19 December, with about 101M Zent and 77M electricity held (Zent not yet checked against the warehouse screen) | packets |

### Rules that shape the design

| Rule | Consequence |
|---|---|
| **No direct transfer between accounts**; mains loot their farms ([guide](https://lastzguides.com/farm-account.html)) | Being looted well is a feature: see Harvest |
| Reset is 00:00 Apocalypse Time = **21:00 on this PC's clock** (confirmed) | All schedules use game time |
| Full Preparedness has **six 4-hour slots a day** with a published calendar (confirmed; some guides say two) | Speedups can be held for the right slot |
| Alliance Duel has a daily theme, Monday to Saturday (confirmed) | The same action can score in both events |
| Radar chests score when *claimed*, not when finished ([guide](https://lastzguides.com/radar.html)) | Hold for Monday or Friday, unless storage fills |
| Free fuel windows at 08:00 and 20:00; unclaimed fuel expires ([guide](https://lastzguides.com/daily.html)) | Short timed visits, not constant running |
| Furylord appears at 00, 06, 12, 18 (confirmed), for 3 hours | Same |
| Warehouse protects about 9.9M at level 20, 67.5M at level 30 ([guide](https://lastzguides.com/resources.html)) | Drives shield and harvest advice |

## What others offer

All features are as claimed by the seller or author; none were tested.

| Product | Method | Price | Notable |
|---|---|---|---|
| [PlayingAFK](https://playingafk.com/games/last-z-survival-shooter/) | Screen + taps | $30–100/month, 2–12 accounts | Most complete: about 34 tasks. Honest about ban risk |
| [lastzbot.net](https://lastzbot.net/) | Their servers log in as you | Not published | 46 features, treasure and red packet speed. Needs your login code |
| [GLBots / GodLikeBots](https://glbots.com/last-z-survival-shooter-bot/) | Emulator | $24.99/month | About 15 basics. One operator, two sites |
| [MuBots](https://mubots.io/last-z-shooter-survival) | Emulator or cloud | $20–25/month; cloud $6 per farm | Vague feature list; claims to be undetectable |
| [Pretzel34/lastz-bot](https://github.com/Pretzel34/lastz-bot) | Screen + taps | Free, no licence | Gather, rally, trucks, shield; one config per farm |
| [lastz-companion](https://github.com/tremolgraterol/lastz-companion) | Code injected into the PC client | Free, MIT | Reads real state, but one account and modifies the game |

### Where we go further

1. **Waste report.** Idle builders, lab, marches and queues; stacked donations; expiring fuel; per farm, in lost hours.
2. **Goals, not checkboxes.** "HQ 30", "maximum wood for my main", "feed Alliance Duel". The planner picks the work.
3. **Event-aware spending.** Holds speedups, radar chests and tickets for slots where they score twice.
4. **Harvest coordinator.** Shows what is lootable above warehouse protection on each farm, suggests an order, sends the
   farm's troops out gathering, checks the shield is down, and tells you when to attack. You attack; it then measures the result.
5. **Fleet balancing.** Assigns wood, food, electricity and Zent across farms to match what the main is short of.
6. **Proof for every action.** State before, screenshot, tap, state after. A tap that changed nothing counts as a failure.
7. **Hard spending limits**, checked against the balance the server reports.
8. **Dry run.** Shows what it would do for a day before you let it.

## Features

**Method:** *Known* means the state is already visible in captured messages. **Phase** is when it ships.
Others: P = PlayingAFK, C = lastzbot.net, G = GLBots, O = Pretzel34, L = lastz-companion.

### Phase 1: see everything, touch nothing

| Feature | Options | Others |
|---|---|---|
| Find LDPlayer instances; start, stop, hide | Which VMs are farms, max running at once | O |
| Log in, dismiss pop-ups, detect updates and maintenance | Timeout, retries | P O |
| Farm status: resources, queues, marches, fuel, shield, HQ, VIP, items | Refresh interval, stale-after | L (partly) |
| Waste report and suggested actions | What counts as waste | none |
| Trends: resources, power, HQ progress | Keep for N days | L |
| Alerts to Discord or Windows | Events, quiet hours | none documented |

### Phase 2: safe daily loop

Only collects free things or uses idle capacity.

| Feature | Options | Known | Others |
|---|---|---|---|
| Base resources, idle rewards | Interval | partly | P C G O |
| VIP, shop, weekly and daily free claims | Each on/off | yes | P C G O |
| Free fuel windows | Each on/off | partly | P O |
| Alliance help, ask for help | Interval | yes | P C G L |
| Alliance gifts | Interval | yes | P C G L |
| Alliance tech donations | Follow recommended or fixed tech; keep reserve; **never diamonds** | yes | P C G L |
| Radar: claim | Claim now, or hold for duel | yes | P C G O L |
| Collect and train troops | Type, tier, amount, reserve, promote instead of train | yes | C G O |
| Heal | Batch size, alliance help first, speedups on/off | yes | P C G L |
| **Gather** | Type per march or fleet-balanced; level range; max distance; heroes; recall if attacked | yes | P C G O |
| Daily task chests to 150 points | Tiers; which tasks are allowed | yes | P C L |
| Mail rewards | Categories; never delete | not checked | P C O L |

### Phase 3: growth and income

| Feature | Options | Known | Others |
|---|---|---|---|
| Build | Goal building or custom order, builders to use, reserve, speedup limit | yes | P C |
| Research | Goal or branch, reserve | yes | C G O |
| Send trucks | Minimum quality, ticket limit, escort | yes | P C |
| Plunder trucks | Max per day, power margin, skip list (alliances, players, own state) | partly | P O |
| Bounties | Minimum rank, refresh tickets, lock orange, assist allies | yes | P C G |
| Radar missions | Types, fuel budget | yes | P C G |
| Zombies; start or join rallies | Level, fuel budget, march limit, time window | partly | P C G O |
| Furylord, Danger Lurks, Tyrant offline participation | Attacks, slots, formation | partly | P C O |
| Full Preparedness and duel planner | Points target, item budget, stop at chest N | yes | P (partly) |
| Arena | Free attempts only, power margin, time before reset | yes | P C |
| Alliance shop | Shopping list, weekly limit, reserve | yes | O |
| Shield | Before Enemy Buster, when resources exceed a limit, or when scouted; items first | yes | C O |
| Recruit | Free pulls; ticket limit | yes | P C |

### Phase 4: fleet

| Feature | Options | Others |
|---|---|---|
| Harvest coordinator | Main account, farm order, minimum loot, time window | none |
| Fleet resource balancing | Targets per resource | none |
| Goal planner with finish dates | Goal per farm, priority | none |
| Alliance treasures and red packets, at normal speed | Channels | P C |
| Season events as add-on packs | Per season | P |
| Several characters in one VM | Rotation order | not documented |

### Never

- Buying with money, or spending diamonds unless you set a budget above zero (default: zero)
- Sending chat, changing alliance, relocating with paid items, deleting mail
- Attacking anyone on the skip list, your own alliance, or your own state by default
- Sending forged game messages, modifying the game, or injecting code

## Options that apply everywhere

- **Profiles**: *Pure farm*, *Growing farm*, *Duel feeder*, *Watch only*. Farms inherit a profile and override what they need.
- **Per task**: on/off, interval or game-time window, priority, dry run, daily limit.
- **Per resource and item**: keep at least N; spend at most N per day.
- **Fleet**: VMs at once, order, active hours, pause everything.
- **You're playing**: if the game is already open or input is detected, back off until you finish.
- **Stop rules**: an unknown screen, an unexpected balance drop, or repeated failure stops that farm and alerts you.

## Architecture

```mermaid
flowchart LR
  subgraph VM[LDPlayer VM]
    G[Last Z]
  end
  G -- game packets --> S[State reader]
  G -- screenshots --> V[Screen reader]
  S --> F[(Farm state)]
  V --> F
  F --> P[Planner]
  P --> R{Safety rules}
  R -- allowed --> A[Task runner]
  A -- adb taps --> G
  F --> U[Desktop app]
  P --> U
```

All of it is modules of one crate, `core`, used by the desktop app (`app`, `ui`) and a command line (`cli`).

| Part | Job |
|---|---|
| `emulator` | Trait plus LDPlayer driver (`ldconsole`, bundled `adb`); others can follow |
| `net`, `sfs`, `session` | Rust port of the decoder in `lastz-beepboop`; what the server sends, live |
| `screen`, `ocr` | Windows text recognition and a few colours at 540×960; no template pictures |
| `base` | Where each building is on the screen, from the server's grid and a model of the camera |
| `state`, `store` | Typed farm model; SQLite history |
| `actions` | Safety rules: words on the button, server's answer, limits, diamonds, stop after two failures |
| `tasks` and one file per group (`marches`, `missions`, `trucks`, `arena`, `shop`, `growth`, `speed`) | What the app does in the game |
| `manager`, `schedule`, `events` | Which farm when, and the weekly events |
| `app` | Tauri desktop UI |

**Tested on Ern:** a screenshot takes about 0.3 s, and packets stream live from the VM to this PC. A full reading takes about
65 s from a closed VM. So a tap can be checked
against the server's reply instead of guessing from pixels. Replies per action still need mapping, one by one.

**Things to design around**

- Live state needs **root in the VM**. Ern, Voldemort and Luna have it; the other eight don't. Without it, a farm runs on
  screenshots only, with less detail. Root is a setting per VM and a reboot; it may also be something the game can see.
- Login traffic contains the account token. Decode in memory; never write raw captures to disk.
- LDPlayer's `adb` and the one on PATH fight each other. Always use LDPlayer's.
- 11 VMs at 4 GB each is 44 of 64 GB. Start with 3 at once and measure.
- Game updates move buttons and change messages. Templates and message maps are data files with a self-test.

## Progress

- [x] Read a farm from packets, with no taps (checked live on Ern, 24 December 2026)
- [x] Waste report, desktop app, history in SQLite
- [x] Several farms at once (Bellatrix and Ron, 94 s for both)
- [x] Install game updates from the Play Store when the game asks (checked on Bellatrix, about 2 minutes)
- [x] Turn root on automatically for a farm that needs it
- [x] Check the figures against the game screens
- [x] Scheduled checks, alerts, trends, profiles with limits
- [x] Daily loop: collect, heal, train, help, gifts, donations, freebies, tasks, mail
- [x] Income: gathering, radar, bounties, zombies, Furylord, rallies, trucks, arena, recruits, alliance shop
- [x] Growth: buildings towards a headquarters level, recommended research, speed-ups when they score twice
- [x] Shield for Saturday
- [x] Installer
- [x] Buy missing shields with alliance points, raise and replace them (checked on Ron)
- [x] Start rallies on zombies (checked on Ron)
- [ ] Start rallies on the Tyrant (built, needs the next fight to check it)
- [x] Harvest coordinator
- [ ] Measure a real harvest
- [ ] A week unattended on one farm
- [ ] Try it on the remaining farms

## Phases

| Phase | Done when |
|---|---|
| 1. Read-only fleet view | All chosen farms refresh unattended, and Ern's figures match the game screens |
| 2. Safe daily loop | Ern runs 7 days with no diamond spent and every action confirmed; then add farms one by one |
| 3. Growth and income | Each task passes a dry run and a supervised run before it can be switched on |
| 4. Fleet | A harvest is measured end to end, main and farm |

## Not yet checked

- The shield going up by schedule on a real Friday evening
- Rallies on the Tyrant: the screens during the fight have not been seen yet
- A full day without anybody watching; Discord alerts
- A real attack by the main account on a farm that was made ready

Screenshots are in `research/screens` and stay out of git, because they show other players' names.

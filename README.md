# Last Z Farm Manager

A Windows app that looks after your Last Z farm accounts in LDPlayer. For each farm it starts the emulator, restarts the
game, reads what the server sends at login, does the tasks you allowed, and closes the emulator again.

> [!WARNING]
> **Last Z's terms ban automation software, and bans can't be reversed. Only use accounts you can afford to lose.**

- [Requirements](#requirements)
- [Build and run](#build-and-run)
- [First use](#first-use)
- [Using the app](#using-the-app)
- [Feature support](#feature-support)
- [Safety rules](#safety-rules)
- [Command line](#command-line)
- [Data and privacy](#data-and-privacy)
- [Troubleshooting](#troubleshooting)
- [Development](#development)

## Requirements

**To run it**

| What | Details |
|---|---|
| Windows | Developed on Windows 11. Uses the text recognition built into Windows, with English (en-US) installed |
| LDPlayer | Developed on LDPlayer 14, expected at `C:\LDPlayer\LDPlayer14\ldconsole.exe`. The path can be changed in Settings |
| Emulator screen | 540x960 |
| Root | Needed to read the game's data. The app turns it on when it checks a farm whose emulator is closed |
| Last Z | The Google Play version, logged in and set to English. One account per emulator |
| Google Play | Signed in on the emulator, if the app is to install game updates |

**To build it**

- A current stable [Rust](https://rustup.rs) toolchain (last built with 1.101)
- Microsoft's C++ Build Tools
- For the installer only: `cargo install tauri-cli --version "^2" --locked`

There is no JavaScript build step, so Node.js is not needed.

## Build and run

Run these in the project folder:

```powershell
cargo run --release -p farm-manager     # build and start the desktop app
cargo build --release                   # only build: target\release\farm-manager.exe and lzfm.exe
cargo test --workspace                  # tests; no emulator needed
```

To build the installer:

```powershell
cd app
cargo tauri build                       # result in target\release\bundle\nsis
```

The installer is not signed, so Windows warns about it. Its version number comes from `app/tauri.conf.json`.

## First use

1. Start the app. If LDPlayer is not in the usual place, set the path to `ldconsole.exe` in **Settings**.
2. On **Farms**, press **Add** next to each emulator that is a farm.
3. Close those emulators, then press **Check all farms**. A check takes about a minute per farm, and two run at once by default.
   Nothing in the game is pressed yet: new farms use the "Watch only" profile.
4. Select a farm and choose a profile under **What the app does here**. The other profiles start in "Rehearse" mode.
5. Check the farm again and read **Done so far**. It shows what the app would have pressed.
6. When you agree with it, set the farm to **Do it**. Start with one farm, and set resource limits first.
7. To let it run by itself, turn on **Check farms by themselves** in Settings.

## Using the app

| Page | What it is for |
|---|---|
| **Farms** | What each account leaves idle, its resources and speed-ups, and what the app did there |
| **Harvest** | What your main account can take from each farm, and how much it took |
| **Events** | The weekly events, and when saved items score in two of them at once |
| **Trends** | How resources and power develop |
| **Profiles** | What the app may do, with options for each task and limits for each resource |

### Modes and profiles

| Mode | What happens |
|---|---|
| Only watch | The farm is read and never touched |
| Rehearse | The app opens the screens and finds the buttons, but doesn't press those that change something |
| Do it | The app does the tasks that are switched on |

| Profile | Tasks switched on at first |
|---|---|
| Watch only | None. This profile can't be changed |
| Pure farm | All except zombies, Furylord, joining rallies, plundering, arena and recruiting |
| Growing farm | All |
| Duel feeder | All. The same as Growing farm until you change it |

Every task can have an interval, a window in game time, a daily maximum and a priority. For each resource you can set how much
to keep and how much may be spent per day. **Own settings** on a farm's page changes single points for that farm only.

### Automatic checks

- By default, farms are checked every 6 hours and at 00:10 game time, once automatic checks are on. 00:00 game time is the
  daily reset (02:00 UTC).
- An emulator that is already open is left alone, because you may be using it.
- Some tasks wake a farm at the right moment: shields, speed-ups that score twice, and Tyrant rallies.
- Quiet hours hold back checks and alerts. Only a shield that is due still wakes a farm.
- **Pause** stops everything automatic. Checks you start yourself then only read.
- With automatic checks or alerts on, closing the window keeps the app in the tray. Use **Quit** in the tray menu to end it.

Alerts go to Windows notifications, a Discord channel, or both. You choose what they are about in Settings.

### Harvest

The game has no way to send resources to another account, so your main account attacks the farm. You do the attack yourself.

1. On **Harvest**, enter your main account's alliance. Members of the same alliance can't attack each other.
2. Press **Get ready**. The app collects what the base produced and sends the troops out, then leaves the farm alone for up to
   two hours. This needs "Do it" mode; otherwise send the troops out yourself.
3. Attack the farm with your main account.
4. Press **Measure** to see what you took.

## Feature support

✅ works · 🧪 built, but not yet proven in real use · ❌ not supported

### Fleet

| Feature | Status | Notes |
|---|---|---|
| Read a farm without tapping | ✅ | Resources, queues, marches, shield, items and more |
| Several farms at once | ✅ | 1 to 8, default 2 |
| Turn on root, install game updates | ✅ | Both can be switched off in Settings |
| Find a new decoder key after a game update | ✅ | |
| History, trends and action log | ✅ | |
| Automatic checks | 🧪 | Not yet run for a full day without anybody watching |
| Discord alerts | 🧪 | |
| Harvest | 🧪 | No real attack has been measured yet |

### Tasks

| Task | Status | Notes |
|---|---|---|
| Collect from the base | ✅ | Resources, idle reward and free fuel |
| Heal troops | ✅ | Without speed-ups |
| Train troops | ✅ | Highest tier the farm has, without speed-ups |
| Help allies, claim alliance gifts | ✅ | |
| Donate to alliance tech | ✅ | The tech the leaders recommend, paid in resources |
| Claim VIP and shop freebies | ✅ | Also the chests reached in the events |
| Claim finished tasks and mail rewards | ✅ | Claiming mail marks it as read |
| Gather resources | ✅ | What is scarcest, on this farm or on all farms together. The alliance's mine first, if there is one |
| Radar | ✅ | Easy missions for one march. Holds chests for Monday and Friday unless told otherwise |
| Bounty missions | ✅ | |
| Hunt zombies, attack the Furylord | ✅ | Costs fuel. The Furylord also wounds some troops |
| Join rallies | ✅ | Turns on the game's own Auto Team-Up |
| Start rallies on zombies | ✅ | |
| Start rallies on the Tyrant | 🧪 | |
| Send trucks | ✅ | |
| Plunder trucks | ✅ | Other players see who it was and may strike back |
| Fight in the arena | ✅ | Free fights only |
| Recruit heroes | ✅ | Uses tickets |
| Buy in the alliance shop | ✅ | Buys nothing until you set amounts |
| Upgrade buildings | ✅ | Set a headquarters level to get a plan; without one, it only does upgrades that finish at once |
| Research | ✅ | What the game recommends |
| Use speed-ups for the events | ✅ | Uses none until you set hours per day |
| Shield for Saturday | 🧪 | Raising, replacing and buying work; the Friday evening schedule is unproven. Buys missing shields with alliance points by default |

### Not supported

- Emulators other than LDPlayer, and systems other than Windows
- Several characters in one emulator
- Season events, alliance treasures and red packets
- Attacking for the harvest: you do that yourself
- Hiding from detection

## Safety rules

- **No diamonds or money.** Gold buttons are not pressed unless they are free. If diamonds go down anyway, the farm is stopped.
- **Your limits count.** Resource spending stays within the profile's limits.
- **Only the server's answer counts.** An action is logged as done only when the server confirms it.
- **It stops when something is wrong.** After two failed tasks in a row, the app does nothing more on that farm until you press
  **Allow actions again**. It still reads the farm.
- **It never** attacks other players' bases, deletes mail or sends messages. Your alliance does see the rallies it starts.

## Command line

`lzfm` uses the same code and settings as the desktop app. `VM` is the emulator's number or name.

```powershell
cargo run -p lzfm -- list                               # emulators, and whether root is on
cargo run -p lzfm -- refresh 2                          # read one farm and print it
cargo run -p lzfm -- refresh 2 --do collect,help        # rehearse these tasks
cargo run -p lzfm -- refresh 2 --do collect --really    # really do them
cargo run -p lzfm -- ocr screenshot.png                 # text recognised on a screenshot
```

| Option for `refresh` | Effect |
|---|---|
| `--takeover` | Restarts the game even if it is open, which interrupts whoever is playing |
| `--keep-open` | Leaves the emulator open afterwards |
| `--show NAME,NAME` | Also prints these fields of the login message |

> [!CAUTION]
> `--do ... --really` acts even if the farm is set to "Watch only" or its actions are stopped. Resource limits still apply.

Task names: `shield`, `collect`, `heal`, `speedups`, `train`, `build`, `research`, `help`, `gifts`, `donate`, `freebies`,
`quests`, `mail`, `bounties`, `trucks`, `plunder`, `arena`, `recruit`, `shop`, `radar`, `rallies` (join), `lead` (start),
`furylord`, `zombies`, `gather`.

## Data and privacy

Everything is in `%LOCALAPPDATA%\LastZFarmManager` and stays when the app is uninstalled. Set the environment variable
`LZFM_DATA` to use another folder.

| File | Contents |
|---|---|
| `settings.json` | Settings, profiles, the decoder key and the Discord webhook. **Don't share or commit it** |
| `farms.db` | History of farm states and the action log |
| `failures\` | The last screenshot of each kind of failure. These can show other players' names |

Login traffic contains the account token. It is decoded in memory and never written to disk. Farm data leaves your PC only if
you set a Discord webhook: alerts then contain farm names and what they need.

## Troubleshooting

| Message or problem | What to do |
|---|---|
| LDPlayer was not found | Set the path to `ldconsole.exe` in Settings |
| Root is off for this VM and it is open now | Close the emulator and check again |
| Root is on in LDPlayer's settings but not active | Restart the emulator |
| Being played | The game is already open. Close it, or press **Restart the game and check** |
| The game did not log in | Open the emulator and look for a pop-up, or raise the time limit in Settings |
| The Play Store page could not be read | Sign in to Google Play on that emulator. LDPlayer's top-up offers are closed by the app itself |
| The messages could not be read | Clear the decoder key in Settings; the app then reads it from the game again |
| Actions stopped | Read the reason on the farm's page, look at the game, then press **Allow actions again** |
| Emulator connection problems | Another program may be using a different version of `adb`. The app needs LDPlayer's own |

## Development

| Folder | Contents |
|---|---|
| `core` | All the logic: emulator, decoding, screen reading, tasks, schedule and storage |
| `app` | The desktop app (Tauri) |
| `ui` | Its pages, in plain HTML, CSS and JavaScript |
| `cli` | The `lzfm` command, and examples for working out new actions |
| `research/tools` | Scripts from the first research |

A new task is a variant of `Task` in `core/src/tasks.rs`. Its title, description and options are defined there too, and the
Profiles page shows them without further changes. The rules every task follows are enforced in `core/src/actions.rs`.

Two tools help to work out new actions:

```powershell
cargo run -p lzfm --example read -- screenshot.png      # what the app sees on a screenshot
cargo run -p lzfm --example drive -- 2 C:\temp\drive    # step through a live game; its taps are real
```

`drive` restarts the game even if it is open. Its steps are described at the top of `cli/examples/drive.rs`.

Never commit the decoder key, packet captures, databases or screenshots.

The plan, research and open points are in [nimbalyst-local/plans/lastz-farm-manager.md](nimbalyst-local/plans/lastz-farm-manager.md).

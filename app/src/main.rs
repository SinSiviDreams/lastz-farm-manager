#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use farm_core::{
    manager::{Farm, Hooks, Manager},
    profile::TaskOptions,
    settings::Settings,
    store::{Entry, Point},
    tasks::{Choice, Task},
};
use serde::Serialize;
use std::{sync::Arc, time::Duration};
use tauri::menu::{CheckMenuItem, Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager as _, State, WindowEvent, Wry};
use tauri_plugin_autostart::ManagerExt;
use tauri_plugin_notification::NotificationExt;

type App<'a> = State<'a, Arc<Manager>>;
type Reply<T> = Result<T, String>;

/// Passed when Windows starts the app, so it stays in the tray.
const IN_TRAY: &str = "--tray";

fn text(e: anyhow::Error) -> String {
    format!("{e:#}")
}

#[derive(Serialize)]
struct Overview {
    farms: Vec<Farm>,
    paused: bool,
    scheduled: bool,
    alert_error: Option<String>,
}

// `async` runs these off the window's thread: listing VMs starts a program and can take a moment.
#[tauri::command(async)]
fn overview(app: App) -> Reply<Overview> {
    let s = app.settings();
    Ok(Overview {
        farms: app.farms().map_err(text)?,
        paused: s.paused,
        scheduled: s.schedule.on,
        alert_error: app.alert_error(),
    })
}

#[tauri::command(async)]
fn history(app: App, index: u32, from: i64) -> Reply<Vec<Point>> {
    app.history(index, from).map_err(text)
}

#[tauri::command(async)]
fn actions(app: App, index: u32) -> Reply<Vec<Entry>> {
    app.actions(index).map_err(text)
}

#[tauri::command(async)]
fn allow(app: App, index: u32) -> Reply<()> {
    app.allow(index).map_err(text)
}

#[tauri::command]
fn events() -> farm_core::events::Plan {
    farm_core::events::plan(farm_core::now_ms())
}

#[derive(Serialize)]
struct TaskInfo {
    task: Task,
    title: &'static str,
    about: &'static str,
    choices: Vec<Choice>,
    usual: TaskOptions,
}

/// What the app can do in the game, for the profile editor.
#[tauri::command]
fn tasks() -> Vec<TaskInfo> {
    let info = |t: Task| TaskInfo { task: t, title: t.title(), about: t.about(), choices: t.choices(), usual: t.usual() };
    Task::ALL.into_iter().map(info).collect()
}

#[tauri::command]
fn settings(app: App) -> Settings {
    app.settings()
}

#[tauri::command(async)]
fn save_settings(app: App, handle: AppHandle, settings: Settings) -> Reply<()> {
    app.save_settings(settings).map_err(text)?;
    show_paused(&handle);
    Ok(())
}

#[tauri::command(async)]
fn set_paused(app: App, handle: AppHandle, paused: bool) -> Reply<()> {
    app.save_settings(Settings { paused, ..app.settings() }).map_err(text)?;
    show_paused(&handle);
    Ok(())
}

#[tauri::command(async)]
fn test_alert(app: App) -> Reply<()> {
    app.test_alert().map_err(text)
}

#[derive(Serialize)]
struct Harvests {
    farms: Vec<farm_core::harvest::Row>,
    done: Vec<farm_core::harvest::Harvest>,
    options: farm_core::harvest::Options,
}

#[tauri::command(async)]
fn harvest(app: App) -> Reply<Harvests> {
    Ok(Harvests { farms: app.harvest().map_err(text)?, done: app.harvests().map_err(text)?, options: app.settings().harvest })
}

#[tauri::command(async)]
fn harvest_step(app: App, index: u32, step: &str) -> Reply<()> {
    match step {
        "prepare" => app.prepare_harvest(index),
        "measure" => app.measure_harvest(index),
        _ => app.end_harvest(index).map_err(text)?,
    }
    Ok(())
}

#[tauri::command]
fn refresh(app: App, farms: Vec<u32>, takeover: bool) {
    app.refresh(&farms, takeover);
}

#[tauri::command]
fn cancel(app: App, index: u32) {
    app.cancel(index);
}

#[tauri::command(async)]
fn starts_with_windows(handle: AppHandle) -> bool {
    handle.autolaunch().is_enabled().unwrap_or(false)
}

#[tauri::command(async)]
fn set_starts_with_windows(handle: AppHandle, on: bool) -> Reply<()> {
    let auto = handle.autolaunch();
    if on == auto.is_enabled().unwrap_or(false) {
        return Ok(());
    }
    if on { auto.enable() } else { auto.disable() }.map_err(|e| format!("Windows did not accept the change: {e}"))
}

struct PauseItem(CheckMenuItem<Wry>);

fn show_paused(app: &AppHandle) {
    let _ = app.state::<PauseItem>().0.set_checked(app.state::<Arc<Manager>>().settings().paused);
}

fn show_window(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

/// Emulators this app started must not be left running: close them first, then exit.
fn quit(app: &AppHandle) {
    let app = app.clone();
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.hide();
    }
    std::thread::spawn(move || {
        app.state::<Arc<Manager>>().shut_down(Duration::from_secs(60));
        app.exit(0);
    });
}

fn make_tray(app: &AppHandle) -> tauri::Result<()> {
    let open = MenuItem::with_id(app, "open", "Open", true, None::<&str>)?;
    let check = MenuItem::with_id(app, "check", "Check all farms", true, None::<&str>)?;
    let paused = app.state::<Arc<Manager>>().settings().paused;
    let pause = CheckMenuItem::with_id(app, "pause", "Pause everything automatic", true, paused, None::<&str>)?;
    let exit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&open, &check, &pause, &exit])?;
    app.manage(PauseItem(pause));
    TrayIconBuilder::new()
        .icon(app.default_window_icon().expect("the app has an icon").clone())
        .tooltip("Last Z Farm Manager")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| {
            let manager = app.state::<Arc<Manager>>().inner().clone();
            match event.id().as_ref() {
                "open" => show_window(app),
                "check" => manager.refresh(&manager.settings().farms, false),
                "pause" => {
                    let s = manager.settings();
                    let _ = manager.save_settings(Settings { paused: !s.paused, ..s });
                    show_paused(app);
                }
                _ => quit(app),
            }
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
                show_window(tray.app_handle());
            }
        })
        .build(app)?;
    Ok(())
}

fn main() {
    tauri::Builder::default()
        // First, so a second start only brings up the window of the one already running.
        .plugin(tauri_plugin_single_instance::init(|app, _, _| show_window(app)))
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_autostart::init(Default::default(), Some(vec![IN_TRAY])))
        .setup(|app| {
            let (for_change, for_notice) = (app.handle().clone(), app.handle().clone());
            let manager = Manager::new(Hooks {
                changed: Box::new(move || {
                    let _ = for_change.emit("changed", ());
                }),
                notify: Box::new(move |title, text| {
                    let _ = for_notice.notification().builder().title(title).body(text).show();
                }),
            })?;
            app.manage(manager.clone());
            make_tray(app.handle())?;
            manager.start_clock();
            if !std::env::args().any(|a| a == IN_TRAY) {
                show_window(app.handle());
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                let s = window.state::<Arc<Manager>>().settings();
                // With something to do on its own, closing the window only hides it; the tray icon stays.
                if s.schedule.on || s.alerts.on() {
                    let _ = window.hide();
                } else {
                    quit(window.app_handle());
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            overview,
            history,
            actions,
            events,
            harvest,
            harvest_step,
            allow,
            tasks,
            settings,
            save_settings,
            set_paused,
            test_alert,
            refresh,
            cancel,
            starts_with_windows,
            set_starts_with_windows
        ])
        .run(tauri::generate_context!())
        .expect("the app window could not be created");
}

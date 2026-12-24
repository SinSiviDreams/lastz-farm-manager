#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use farm_core::{manager::{Farm, Manager}, settings::Settings, store::Point};
use std::{sync::Arc, time::Duration};
use tauri::{Emitter, Manager as _, State, WindowEvent};

type App<'a> = State<'a, Arc<Manager>>;
type Reply<T> = Result<T, String>;

fn text(e: anyhow::Error) -> String {
    format!("{e:#}")
}

// `async` runs these off the window's thread: listing VMs starts a program and can take a moment.
#[tauri::command(async)]
fn farms(app: App) -> Reply<Vec<Farm>> {
    app.farms().map_err(text)
}

#[tauri::command(async)]
fn history(app: App, index: u32, from: i64) -> Reply<Vec<Point>> {
    app.history(index, from).map_err(text)
}

#[tauri::command]
fn settings(app: App) -> Settings {
    app.settings()
}

#[tauri::command(async)]
fn save_settings(app: App, settings: Settings) -> Reply<()> {
    app.save_settings(settings).map_err(text)
}

#[tauri::command]
fn refresh(app: App, farms: Vec<u32>, takeover: bool) {
    app.refresh(&farms, takeover);
}

#[tauri::command]
fn cancel(app: App, index: u32) {
    app.cancel(index);
}

fn main() {
    tauri::Builder::default()
        .setup(|app| {
            let handle = app.handle().clone();
            let manager = Manager::new(move || {
                let _ = handle.emit("changed", ());
            })?;
            app.manage(manager);
            Ok(())
        })
        .on_window_event(|window, event| {
            // Emulators this app started must not be left running: close them first, then exit.
            if let WindowEvent::CloseRequested { api, .. } = event {
                let manager = window.state::<Arc<Manager>>().inner().clone();
                if manager.busy() {
                    api.prevent_close();
                    let _ = window.hide();
                    let app = window.app_handle().clone();
                    std::thread::spawn(move || {
                        manager.shut_down(Duration::from_secs(60));
                        app.exit(0);
                    });
                }
            }
        })
        .invoke_handler(tauri::generate_handler![farms, history, settings, save_settings, refresh, cancel])
        .run(tauri::generate_context!())
        .expect("the app window could not be created");
}

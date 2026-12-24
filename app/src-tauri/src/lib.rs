//! FreeVoice: hold a hotkey, speak, release, and the text appears in the focused app.
//! Architecture and module contracts: docs/ARCHITECTURE.md.

pub mod audio;
pub mod autostart;
pub mod controller;
pub mod dictation;
pub mod engine;
pub mod history;
pub mod hotkey;
pub mod ipc;
pub mod learn;
pub mod logging;
pub mod output;
pub mod overlay;
pub mod postprocess;
pub mod settings;
pub mod tray;
pub mod vad;
pub mod windows;
pub mod winkeys;

use tauri::{Manager, RunEvent, WindowEvent};

use crate::ipc::AppState;
use crate::settings::Settings;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let data_dir =
        settings::app_data_dir().expect("FreeVoice cannot start: the APPDATA folder was not found");
    let _log_guard = match logging::init(&data_dir.join("logs")) {
        Ok(guard) => Some(guard),
        Err(e) => {
            eprintln!("logging disabled: {e}");
            None
        }
    };
    tracing::info!(version = env!("CARGO_PKG_VERSION"), "FreeVoice starting");
    let settings = Settings::load(&data_dir);

    let app = tauri::Builder::default()
        // Must be the first plugin: a second launch just opens Settings in the running app.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            windows::show(app, windows::SETTINGS);
        }))
        .manage(AppState::new(data_dir, settings))
        .invoke_handler(tauri::generate_handler![
            ipc::get_settings,
            ipc::save_settings,
            ipc::list_mics,
            ipc::list_models,
            ipc::download_model,
            ipc::get_history,
            ipc::repaste,
            ipc::preview_fix,
            ipc::learn_fix,
            ipc::copy_history,
            ipc::delete_history,
            ipc::clear_history,
            ipc::test_mic,
            ipc::show_window,
        ])
        .setup(|app| {
            tray::create(app.handle())?;
            windows::place_overlay(app.handle());
            overlay::init(app.handle());
            match controller::start(app.handle()) {
                Ok(c) => {
                    app.manage(c);
                }
                Err(e) => tracing::error!("dictation unavailable: {e:#}"),
            }
            let settings = app.state::<AppState>().settings();
            sync_autostart(settings.start_with_windows);
            if !autostart::launched_at_login() {
                // Opened from the Start menu or desktop: show something, so it's clear the app is running.
                windows::show(app.handle(), windows::SETTINGS);
            }
            tracing::info!("ready in tray");
            Ok(())
        })
        .on_window_event(|window, event| {
            // The overlay is never closed, only hidden; Settings/History are destroyed to free memory.
            if let WindowEvent::CloseRequested { api, .. } = event {
                if window.label() == windows::OVERLAY {
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
        })
        .build(tauri::generate_context!())
        .expect("FreeVoice cannot start: Tauri failed to initialise");

    app.run(|_app, event| {
        // Closing the last window must not quit: FreeVoice lives in the tray. Only Quit (exit code set) quits.
        if let RunEvent::ExitRequested { api, code, .. } = event {
            if code.is_none() {
                api.prevent_exit();
            } else {
                tracing::info!("FreeVoice quitting");
            }
        }
    });
}

/// Keep the Windows Run entry in line with the setting (release builds only: a dev build must not
/// register target\debug\freevoice.exe to start at sign-in).
pub fn sync_autostart(enabled: bool) {
    if cfg!(debug_assertions) {
        return;
    }
    if let Err(e) = autostart::set(enabled) {
        tracing::warn!("{e:#}");
    }
}

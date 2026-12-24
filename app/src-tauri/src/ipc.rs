//! Tauri commands (UI → Rust) and events (Rust → UI). Names are a contract: docs/ARCHITECTURE.md §5.
//! Commands for later tickets return an error saying which ticket implements them.

use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};

use crate::audio::{self, MicInfo, MicTest};
use crate::controller::DictationState;
use crate::engine::models::{self, ModelInfo};
use crate::history::{History, HistoryEntry, MAX_ROWS};
use crate::learn::{self, Accepted, Correction, Fix, FixKind};
use crate::settings::Settings;

/// How long `repaste` waits for the previous window to get the focus back.
const FOCUS_WAIT: Duration = Duration::from_millis(600);

pub struct AppState {
    pub data_dir: PathBuf,
    pub settings: Mutex<Settings>,
    pub history: History,
}

impl AppState {
    pub fn new(data_dir: PathBuf, settings: Settings) -> Self {
        Self {
            history: History::start(&data_dir),
            data_dir,
            settings: Mutex::new(settings),
        }
    }

    /// Copy of the current settings (never hold the lock across slow work).
    pub fn settings(&self) -> Settings {
        self.settings
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }
}

// ---------------------------------------------------------------- events

pub mod events {
    pub const STATE_CHANGED: &str = "state_changed";
    pub const MIC_LEVEL: &str = "mic_level";
    pub const TRANSCRIPT_PARTIAL: &str = "transcript_partial";
    pub const TRANSCRIPT_READY: &str = "transcript_ready";
    pub const MODEL_DOWNLOAD_PROGRESS: &str = "model_download_progress";
    pub const ERROR: &str = "error";
    /// Rows were added, changed or removed in the history (no payload).
    pub const HISTORY_CHANGED: &str = "history_changed";
    /// The settings were changed by another window than the one showing them (no payload).
    pub const SETTINGS_CHANGED: &str = "settings_changed";
}

#[derive(Debug, Clone, Serialize)]
pub struct StateChanged {
    pub state: DictationState,
}

#[derive(Debug, Clone, Serialize)]
pub struct MicLevel {
    /// dBFS
    pub rms: f32,
}

#[derive(Debug, Clone, Serialize)]
pub struct TranscriptReady {
    pub id: i64,
    pub text: String,
    pub ms_total: u32,
}

#[derive(Debug, Clone, Serialize)]
pub struct ModelDownloadProgress {
    pub id: String,
    pub bytes: u64,
    pub total: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct ErrorEvent {
    pub message: String,
}

// ---------------------------------------------------------------- commands

fn not_yet(ticket: &str) -> String {
    format!("not implemented yet ({ticket})")
}

#[tauri::command]
pub fn get_settings(state: State<'_, AppState>) -> Settings {
    state.settings()
}

#[tauri::command]
pub fn save_settings(
    app: AppHandle,
    state: State<'_, AppState>,
    settings: Settings,
) -> Result<(), String> {
    store_settings(&app, &state, settings)
}

/// Write the settings to disk and make them active; the next dictation uses them.
fn store_settings(app: &AppHandle, state: &AppState, settings: Settings) -> Result<(), String> {
    settings.save(&state.data_dir).map_err(|e| e.to_string())?;
    *state.settings.lock().unwrap_or_else(|p| p.into_inner()) = settings.clone();
    if let Some(c) = app.try_state::<crate::controller::Controller>() {
        c.apply_settings(&settings);
    }
    crate::sync_autostart(settings.start_with_windows);
    tracing::info!("settings saved");
    emit(app, events::SETTINGS_CHANGED);
    Ok(())
}

#[tauri::command]
pub fn list_mics() -> Result<Vec<MicInfo>, String> {
    audio::devices::list_mics().map_err(|e| e.to_string())
}

#[tauri::command]
pub fn list_models() -> Vec<ModelInfo> {
    models::registry()
}

#[tauri::command]
pub fn download_model(id: String) -> Result<(), String> {
    let _ = id;
    Err(not_yet("T06"))
}

// The history commands are `async` so waiting for the disk never freezes the windows.

#[tauri::command(async)]
pub fn get_history(
    state: State<'_, AppState>,
    limit: u32,
    offset: u32,
) -> Result<Vec<HistoryEntry>, String> {
    text_err(state.history.with(|h| h.list(limit, offset)))
}

/// Put a past dictation on the clipboard and paste it into the window that was in use before
/// History. The text stays on the clipboard.
#[tauri::command(async)]
pub fn repaste(app: AppHandle, state: State<'_, AppState>, id: i64) -> Result<(), String> {
    use crate::output::{inserter, target};

    let text = text_err(state.history.with(|h| h.get(id)))?.final_text;
    text_err(inserter::copy_text(&text))?;
    let window = app.get_webview_window(crate::windows::HISTORY);
    if let Some(w) = &window {
        let _ = w.minimize();
    }
    // Windows hands the focus back to the previous window; give that a moment.
    let start = Instant::now();
    while target::foreground_is_ours() && start.elapsed() < FOCUS_WAIT {
        std::thread::sleep(Duration::from_millis(20));
    }
    std::thread::sleep(Duration::from_millis(100));
    if !target::foreground_is_ours() && inserter::paste_clipboard().is_ok() {
        return Ok(());
    }
    if let Some(w) = &window {
        let _ = w.unminimize();
    }
    Err("Copied. Click where you want the text and press Ctrl+V.".into())
}

#[tauri::command(async)]
pub fn copy_history(state: State<'_, AppState>, id: i64) -> Result<(), String> {
    let text = text_err(state.history.with(|h| h.get(id)))?.final_text;
    text_err(crate::output::inserter::copy_text(&text))
}

#[tauri::command(async)]
pub fn delete_history(app: AppHandle, state: State<'_, AppState>, id: i64) -> Result<(), String> {
    text_err(state.history.with(|h| h.delete(id)))?;
    emit(&app, events::HISTORY_CHANGED);
    Ok(())
}

#[tauri::command(async)]
pub fn clear_history(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    text_err(state.history.clear())?;
    tracing::info!("history cleared");
    emit(&app, events::HISTORY_CHANGED);
    Ok(())
}

/// What could be learned from this correction. Saves nothing.
#[tauri::command(async)]
pub fn preview_fix(
    state: State<'_, AppState>,
    id: i64,
    corrected_text: String,
) -> Result<Vec<Fix>, String> {
    text_err(proposals(&state, id, &corrected_text))
}

/// Save the corrected text and remember the fixes the user accepted. They are worked out again
/// here, so only what `preview_fix` proposes can get into the settings.
#[tauri::command(async)]
pub fn learn_fix(
    app: AppHandle,
    state: State<'_, AppState>,
    id: i64,
    corrected_text: String,
    accepted: Vec<Accepted>,
) -> Result<(), String> {
    let text = corrected_text.trim();
    if text.is_empty() {
        return Err("The text is empty. Use Delete to remove a dictation.".into());
    }
    if !accepted.is_empty() {
        let mut settings = state.settings();
        let fixes = text_err(proposals(&state, id, text))?;
        for a in &accepted {
            let fix = fixes
                .iter()
                .find(|f| f.kind != FixKind::Blocked && f.heard == a.heard && f.meant == a.meant)
                .ok_or("Something changed meanwhile. Please check the fixes again.")?;
            learn::apply(&mut settings, fix);
        }
        store_settings(&app, &state, settings)?;
        tracing::info!(count = accepted.len(), "fixes learned");
    }
    text_err(state.history.with(|h| h.set_final_text(id, text)))?;
    emit(&app, events::HISTORY_CHANGED);
    Ok(())
}

fn proposals(state: &AppState, id: i64, corrected: &str) -> anyhow::Result<Vec<Fix>> {
    let rows = state.history.with(|h| h.list(MAX_ROWS, 0))?;
    let entry = rows
        .iter()
        .find(|e| e.id == id)
        .ok_or_else(|| anyhow::anyhow!("this dictation is no longer in History"))?;
    let others: Vec<String> = rows
        .iter()
        .filter(|e| e.id != id)
        .map(|e| e.final_text.clone())
        .collect();
    let correction = Correction {
        raw: &entry.raw_text,
        before: &entry.final_text,
        after: corrected,
    };
    Ok(learn::propose(&correction, &state.settings(), &others))
}

fn text_err<T>(r: anyhow::Result<T>) -> Result<T, String> {
    r.map_err(|e| format!("{e:#}"))
}

/// Tell the windows that something changed; they fetch it themselves.
fn emit(app: &AppHandle, event: &str) {
    if let Err(e) = app.emit(event, ()) {
        tracing::warn!("cannot emit {event}: {e}");
    }
}

/// Open (or focus) another app window from the UI, e.g. History from Settings.
/// Must be async: creating a window from a sync command deadlocks on Windows.
#[tauri::command]
pub async fn show_window(app: tauri::AppHandle, label: String) -> Result<(), String> {
    match label.as_str() {
        crate::windows::SETTINGS | crate::windows::HISTORY => {
            crate::windows::show(&app, &label);
            Ok(())
        }
        other => Err(format!("unknown window '{other}'")),
    }
}

#[tauri::command]
pub fn test_mic() -> Result<MicTest, String> {
    audio::test_mic().map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn state_changed_payload_shape() {
        let json = serde_json::to_value(StateChanged {
            state: DictationState::Recording,
        })
        .unwrap();
        assert_eq!(json, serde_json::json!({"state": "recording"}));
        let json = serde_json::to_value(StateChanged {
            state: DictationState::Error("no mic".into()),
        })
        .unwrap();
        assert_eq!(json, serde_json::json!({"state": {"error": "no mic"}}));
    }
}

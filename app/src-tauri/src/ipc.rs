//! Tauri commands (UI → Rust) and events (Rust → UI). Names are a contract: docs/ARCHITECTURE.md §5.
//! Commands for later tickets return an error saying which ticket implements them.

use std::path::PathBuf;
use std::sync::Mutex;

use serde::Serialize;
use tauri::{Manager, State};

use crate::audio::{self, MicInfo, MicTest};
use crate::controller::DictationState;
use crate::engine::models::{self, ModelInfo};
use crate::history::HistoryEntry;
use crate::settings::Settings;

pub struct AppState {
    pub data_dir: PathBuf,
    pub settings: Mutex<Settings>,
}

impl AppState {
    pub fn new(data_dir: PathBuf, settings: Settings) -> Self {
        Self {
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
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    settings: Settings,
) -> Result<(), String> {
    settings.save(&state.data_dir).map_err(|e| e.to_string())?;
    if let Some(c) = app.try_state::<crate::controller::Controller>() {
        c.apply_settings(&settings);
    }
    crate::sync_autostart(settings.start_with_windows);
    *state.settings.lock().unwrap_or_else(|p| p.into_inner()) = settings;
    tracing::info!("settings saved");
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

#[tauri::command]
pub fn get_history(limit: u32, offset: u32) -> Result<Vec<HistoryEntry>, String> {
    let _ = (limit, offset);
    Ok(Vec::new()) // history storage lands in T08
}

#[tauri::command]
pub fn repaste(id: i64) -> Result<(), String> {
    let _ = id;
    Err(not_yet("T12"))
}

#[tauri::command]
pub fn learn_fix(id: i64, corrected_text: String) -> Result<(), String> {
    let _ = (id, corrected_text);
    Err(not_yet("T12"))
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

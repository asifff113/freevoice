//! Past dictations in SQLite (%APPDATA%\FreeVoice\history.db). Implemented in T08, UI in T12.

use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
pub struct HistoryEntry {
    pub id: i64,
    /// Unix time in milliseconds.
    pub created_at: i64,
    pub raw_text: String,
    pub final_text: String,
    pub engine: String,
    pub audio_ms: u32,
    pub ms_transcribe: u32,
    pub ms_total: u32,
    /// Process name of the window the text went into.
    pub target_app: String,
}

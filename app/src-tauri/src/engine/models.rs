//! Model registry and locations (T06). Models live in %LOCALAPPDATA%\FreeVoice\models\<id>\.
//! The in-app downloader is still to do (T06); until then `scripts/setup-models.ps1` installs them.

use std::path::{Path, PathBuf};

use serde::Serialize;

/// One downloadable speech model.
#[derive(Debug, Clone, Serialize)]
pub struct ModelInfo {
    pub id: &'static str,
    pub name: &'static str,
    pub size_mb: u32,
    pub language: &'static str,
    pub needs_gpu: bool,
    pub installed: bool,
}

pub const DEFAULT_MODEL_ID: &str = "parakeet-tdt-0.6b-v2-int8";
pub const VAD_FILE: &str = "silero_vad.onnx";

/// %LOCALAPPDATA%\FreeVoice\models
pub fn models_dir() -> anyhow::Result<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .or_else(|| crate::settings::app_data_dir().ok())
        .ok_or_else(|| anyhow::anyhow!("cannot find the LOCALAPPDATA folder"))?;
    Ok(base.join("FreeVoice").join("models"))
}

pub fn model_dir(id: &str) -> anyhow::Result<PathBuf> {
    Ok(models_dir()?.join(id))
}

pub fn vad_path() -> anyhow::Result<PathBuf> {
    Ok(models_dir()?.join(VAD_FILE))
}

fn is_installed(dir: &Path) -> bool {
    dir.join("tokens.txt").is_file()
}

/// The models the app knows about.
pub fn registry() -> Vec<ModelInfo> {
    let installed = |id: &str| model_dir(id).map(|d| is_installed(&d)).unwrap_or(false);
    vec![
        ModelInfo {
            id: DEFAULT_MODEL_ID,
            name: "Parakeet TDT 0.6B v2 (English, fast)",
            size_mb: 650,
            language: "en",
            needs_gpu: false,
            installed: installed(DEFAULT_MODEL_ID),
        },
        ModelInfo {
            id: "whisper-large-v3-turbo-int8",
            name: "Whisper large-v3 turbo",
            size_mb: 1000,
            language: "multi",
            needs_gpu: false,
            installed: installed("whisper-large-v3-turbo-int8"),
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_model_is_in_registry() {
        assert!(registry().iter().any(|m| m.id == DEFAULT_MODEL_ID));
    }
}

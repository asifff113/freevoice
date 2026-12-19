//! Microphone capture, resampling to 16 kHz mono, level meter. Implemented in T05.

pub mod capture;
pub mod devices;
pub mod resample;

use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
pub struct MicInfo {
    pub id: String,
    pub name: String,
    pub is_default: bool,
}

/// Result of the `test_mic` command (3 s recording).
#[derive(Debug, Clone, Serialize)]
pub struct MicTest {
    pub peak_dbfs: f32,
    pub speech_rms_dbfs: f32,
    pub clipping: bool,
    pub too_quiet: bool,
}

pub fn test_mic() -> anyhow::Result<MicTest> {
    anyhow::bail!("microphone test is not implemented yet (T05)")
}

//! Silero VAD via sherpa-onnx (T09): cuts the live audio into speech segments at pauses.

use std::path::Path;

use sherpa_onnx::{SileroVadModelConfig, VadModelConfig, VoiceActivityDetector};

/// A finished stretch of speech. `start` is the sample index since the last `reset`.
#[derive(Debug, Clone)]
pub struct Segment {
    pub start: usize,
    pub samples: Vec<f32>,
}

pub struct Segmenter {
    vad: VoiceActivityDetector,
}

/// Silence (seconds) that ends a segment. A thinking pause is usually longer than this, so a
/// short break no longer splits one sentence into two (and no longer triggers the engine's
/// end-of-clip period) (T17).
pub const MIN_SILENCE_S: f32 = 0.60;
/// Segments longer than this are cut, so no single decode gets slow.
pub const MAX_SEGMENT_S: f32 = 20.0;

impl Segmenter {
    pub fn new(model: &Path) -> anyhow::Result<Self> {
        Self::with_min_silence(model, MIN_SILENCE_S)
    }

    /// A detector whose segments end after `min_silence_s` of silence (T21 uses a short one to
    /// see when the voice stops, independent of the segmenter's pause length).
    pub fn with_min_silence(model: &Path, min_silence_s: f32) -> anyhow::Result<Self> {
        anyhow::ensure!(
            model.is_file(),
            "voice detector model missing: {}",
            model.display()
        );
        let config = VadModelConfig {
            silero_vad: SileroVadModelConfig {
                model: Some(model.to_string_lossy().into_owned()),
                threshold: 0.5,
                min_silence_duration: min_silence_s,
                min_speech_duration: 0.2,
                window_size: 512,
                max_speech_duration: MAX_SEGMENT_S,
            },
            sample_rate: 16_000,
            num_threads: 1,
            provider: Some("cpu".into()),
            ..Default::default()
        };
        let vad = VoiceActivityDetector::create(&config, 120.0)
            .ok_or_else(|| anyhow::anyhow!("cannot create the voice detector"))?;
        Ok(Self { vad })
    }

    pub fn accept(&self, samples: &[f32]) {
        self.vad.accept_waveform(samples);
    }

    /// Is someone speaking right now?
    pub fn speaking(&self) -> bool {
        self.vad.detected()
    }

    /// Segments that have finished since the last call.
    pub fn pop_finished(&self) -> Vec<Segment> {
        let mut out = Vec::new();
        while !self.vad.is_empty() {
            if let Some(seg) = self.vad.front() {
                out.push(Segment {
                    start: seg.start().max(0) as usize,
                    samples: seg.samples().to_vec(),
                });
            }
            self.vad.pop();
        }
        out
    }

    /// End of recording: close the open segment, if any.
    pub fn flush(&self) {
        self.vad.flush();
    }

    pub fn reset(&self) {
        self.vad.reset();
    }
}

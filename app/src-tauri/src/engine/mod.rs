//! Speech-to-text engines. Contract: docs/ARCHITECTURE.md §5. Implemented in T06.

pub mod cloud;
pub mod models;
pub mod sherpa;

/// Mono audio at 16 kHz, samples in -1.0..1.0.
#[derive(Debug, Clone, Copy)]
pub struct AudioClip<'a> {
    pub samples: &'a [f32],
    /// Always 16_000.
    pub sample_rate: u32,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct EngineCtx<'a> {
    pub hotwords: &'a [String],
    pub prev_text: Option<&'a str>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Transcript {
    pub text: String,
    pub words: Vec<Word>,
    pub engine: String,
    pub ms: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Word {
    pub text: String,
    pub start_ms: u32,
    pub end_ms: u32,
    pub confidence: Option<f32>,
}

pub trait SttEngine: Send + Sync {
    /// e.g. "parakeet-tdt-0.6b-v2-int8"
    fn id(&self) -> &str;
    /// Idempotent.
    fn load(&mut self) -> anyhow::Result<()>;
    fn unload(&mut self);
    fn is_loaded(&self) -> bool;
    fn transcribe(&self, clip: AudioClip, ctx: &EngineCtx) -> anyhow::Result<Transcript>;
}

/// Placeholder engine for wiring and tests until T06 lands. Always returns "hello world".
#[derive(Debug, Default)]
pub struct FakeEngine {
    loaded: bool,
}

impl SttEngine for FakeEngine {
    fn id(&self) -> &str {
        "fake"
    }

    fn load(&mut self) -> anyhow::Result<()> {
        self.loaded = true;
        Ok(())
    }

    fn unload(&mut self) {
        self.loaded = false;
    }

    fn is_loaded(&self) -> bool {
        self.loaded
    }

    fn transcribe(&self, clip: AudioClip, _ctx: &EngineCtx) -> anyhow::Result<Transcript> {
        anyhow::ensure!(self.loaded, "engine not loaded");
        anyhow::ensure!(
            clip.sample_rate == 16_000,
            "expected 16 kHz audio, got {} Hz",
            clip.sample_rate
        );
        Ok(Transcript {
            text: "hello world".into(),
            words: Vec::new(),
            engine: self.id().into(),
            ms: 0,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fake_engine_needs_load_and_16k() {
        let mut e = FakeEngine::default();
        let samples = [0.0f32; 160];
        let clip = AudioClip {
            samples: &samples,
            sample_rate: 16_000,
        };
        assert!(e.transcribe(clip, &EngineCtx::default()).is_err());
        e.load().unwrap();
        assert_eq!(
            e.transcribe(clip, &EngineCtx::default()).unwrap().text,
            "hello world"
        );
        let wrong = AudioClip {
            samples: &samples,
            sample_rate: 48_000,
        };
        assert!(e.transcribe(wrong, &EngineCtx::default()).is_err());
        e.unload();
        assert!(!e.is_loaded());
    }
}

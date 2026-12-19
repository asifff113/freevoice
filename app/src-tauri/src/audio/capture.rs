//! Microphone capture (T05). The cpal callback only converts samples to f32 and pushes them into a
//! lock-free ring buffer: no allocation, no locks, no I/O. `MicInput::read_16k` (called from the
//! dictation worker) drains the buffer, downmixes to mono and resamples to 16 kHz.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{SampleFormat, Stream};
use ringbuf::traits::{Consumer, Producer, Split};
use ringbuf::{HeapCons, HeapRb};
use sherpa_onnx::LinearResampler;

pub const TARGET_RATE: u32 = 16_000;
/// Ring buffer size in seconds. Must cover the longest pause of the worker (a slow decode).
const RING_SECONDS: usize = 30;

pub struct MicInput {
    _stream: Stream,
    cons: HeapCons<f32>,
    channels: usize,
    pub sample_rate: u32,
    pub device_name: String,
    resampler: Option<LinearResampler>,
    scratch: Vec<f32>,
    mono: Vec<f32>,
    /// Set by the stream's error callback (device unplugged, ...).
    failed: Arc<AtomicBool>,
}

impl MicInput {
    /// Open `device_id` (None = Windows default mic) and start capturing.
    pub fn open(device_id: Option<&str>) -> anyhow::Result<Self> {
        let host = cpal::default_host();
        let device = match device_id {
            Some(id) => host
                .input_devices()?
                .find(|d| d.id().map(|i| i.to_string()).as_deref() == Ok(id))
                .or_else(|| {
                    tracing::warn!("microphone {id} not found, using the default one");
                    host.default_input_device()
                }),
            None => host.default_input_device(),
        }
        .ok_or_else(|| anyhow::anyhow!("no microphone found"))?;
        let device_name = device
            .description()
            .map(|d| d.name().to_string())
            .unwrap_or_else(|_| "microphone".into());

        let config = device.default_input_config()?;
        let channels = config.channels() as usize;
        let sample_rate = config.sample_rate();
        let format = config.sample_format();
        let rb = HeapRb::<f32>::new(sample_rate as usize * channels * RING_SECONDS);
        let (mut prod, cons) = rb.split();
        let failed = Arc::new(AtomicBool::new(false));
        let failed_cb = failed.clone();
        let err_fn = move |e: cpal::Error| {
            // Overruns (common right after the stream starts), reroutes and real-time refusals are
            // harmless: the stream keeps running. Only a lost device or broken stream ends it.
            if is_fatal(e.kind()) {
                tracing::warn!("microphone stream failed: {e}");
                failed_cb.store(true, Ordering::Relaxed);
            } else {
                tracing::debug!("microphone stream notice: {e}");
            }
        };

        let stream_config: cpal::StreamConfig = config.into();
        let stream = match format {
            SampleFormat::F32 => device.build_input_stream(
                stream_config,
                move |data: &[f32], _: &_| {
                    prod.push_slice(data);
                },
                err_fn,
                None,
            )?,
            SampleFormat::I16 => device.build_input_stream(
                stream_config,
                move |data: &[i16], _: &_| {
                    for &s in data {
                        let _ = prod.try_push(s as f32 / 32768.0);
                    }
                },
                err_fn,
                None,
            )?,
            SampleFormat::I32 => device.build_input_stream(
                stream_config,
                move |data: &[i32], _: &_| {
                    for &s in data {
                        let _ = prod.try_push(s as f32 / 2_147_483_648.0);
                    }
                },
                err_fn,
                None,
            )?,
            other => anyhow::bail!("unsupported microphone sample format {other:?}"),
        };
        stream.play()?;

        let resampler = if sample_rate == TARGET_RATE {
            None
        } else {
            Some(
                LinearResampler::create(sample_rate as i32, TARGET_RATE as i32)
                    .ok_or_else(|| anyhow::anyhow!("cannot create resampler"))?,
            )
        };
        tracing::info!(
            "microphone open: {device_name}, {sample_rate} Hz, {channels} ch, {format:?}"
        );
        Ok(Self {
            _stream: stream,
            cons,
            channels,
            sample_rate,
            device_name,
            resampler,
            scratch: vec![0.0; 8192],
            mono: Vec::with_capacity(8192),
            failed,
        })
    }

    pub fn has_failed(&self) -> bool {
        self.failed.load(Ordering::Relaxed)
    }

    /// Everything captured since the last call, as 16 kHz mono. Appends to `out`.
    pub fn read_16k(&mut self, out: &mut Vec<f32>) {
        self.mono.clear();
        loop {
            let n = self.cons.pop_slice(&mut self.scratch);
            if n == 0 {
                break;
            }
            downmix(&self.scratch[..n], self.channels, &mut self.mono);
        }
        if self.mono.is_empty() {
            return;
        }
        match &self.resampler {
            Some(r) => out.extend(r.resample(&self.mono, false)),
            None => out.extend_from_slice(&self.mono),
        }
    }
}

/// Errors after which the stream no longer delivers audio and must be reopened.
pub fn is_fatal(kind: cpal::ErrorKind) -> bool {
    use cpal::ErrorKind as K;
    matches!(
        kind,
        K::DeviceNotAvailable | K::StreamInvalidated | K::HostUnavailable | K::PermissionDenied
    )
}

/// Interleaved frames → mono (average of channels). A partial trailing frame is dropped.
pub fn downmix(interleaved: &[f32], channels: usize, out: &mut Vec<f32>) {
    if channels <= 1 {
        out.extend_from_slice(interleaved);
        return;
    }
    let scale = 1.0 / channels as f32;
    out.extend(
        interleaved
            .chunks_exact(channels)
            .map(|f| f.iter().sum::<f32>() * scale),
    );
}

/// RMS level in dBFS (-100 for silence).
pub fn rms_dbfs(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return -100.0;
    }
    let mean_sq = samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32;
    (20.0 * mean_sq.sqrt().max(1e-5).log10()).max(-100.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn downmix_stereo_and_mono() {
        let mut out = Vec::new();
        downmix(&[1.0, 0.0, 0.5, 0.5, 0.2], 2, &mut out);
        assert_eq!(out, vec![0.5, 0.5]);
        out.clear();
        downmix(&[0.1, 0.2], 1, &mut out);
        assert_eq!(out, vec![0.1, 0.2]);
    }

    #[test]
    fn only_lost_device_errors_are_fatal() {
        assert!(!is_fatal(cpal::ErrorKind::Xrun));
        assert!(!is_fatal(cpal::ErrorKind::DeviceChanged));
        assert!(!is_fatal(cpal::ErrorKind::RealtimeDenied));
        assert!(is_fatal(cpal::ErrorKind::DeviceNotAvailable));
        assert!(is_fatal(cpal::ErrorKind::StreamInvalidated));
    }

    #[test]
    fn rms_levels() {
        assert_eq!(rms_dbfs(&[]), -100.0);
        assert!(rms_dbfs(&[0.0; 100]) <= -99.0);
        let full = rms_dbfs(&[1.0, -1.0, 1.0, -1.0]);
        assert!(full.abs() < 0.01);
        let half = rms_dbfs(&[0.5, -0.5]);
        assert!((half + 6.02).abs() < 0.05);
    }

    #[test]
    fn sherpa_resampler_48k_to_16k_length() {
        let r = LinearResampler::create(48_000, 16_000).unwrap();
        let input: Vec<f32> = (0..48_000).map(|i| (i as f32 * 0.01).sin() * 0.3).collect();
        let mut out = r.resample(&input, false);
        out.extend(r.resample(&[], true));
        assert!((out.len() as i64 - 16_000).abs() <= 16, "got {}", out.len());
    }
}

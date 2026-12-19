//! Resampling to 16 kHz uses sherpa-onnx's `LinearResampler` (a windowed-sinc low-pass resampler, the
//! same one sherpa-onnx uses internally), see `capture.rs`. Chosen over rubato: same quality for speech,
//! one dependency fewer.

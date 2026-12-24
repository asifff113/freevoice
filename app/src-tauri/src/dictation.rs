//! The dictation worker thread (T08/T09): mic → 16 kHz → Silero VAD → Parakeet, with live typing.
//!
//! While recording:
//! - the segment still being spoken is re-decoded about every `PARTIAL_EVERY`. Parakeet is an offline
//!   model, so words are typed with a stable-prefix commit (LocalAgreement-2): a word goes into the
//!   focused window once two decodes in a row agree on it (the newest decode's last word always waits);
//! - when the VAD hears a pause the segment is decoded once more and only the words not typed yet go in.
//!
//! Typed text is never taken back. On stop only the rest of the last segment is left to decode, so
//! release → text stays fast however long you spoke.
//!
//! Delivery modes (T09-v2, `Settings::delivery_mode`): `Live` (default) works as above.
//! `PasteOnStop` types nothing while recording: each VAD segment is decoded once when the pause
//! comes (beam width 4 with hotwords, no 250 ms partials), and on stop the whole transcript goes
//! through post-processing once and is inserted in one go. Esc then leaves nothing behind.

use std::cell::Cell;
use std::ops::Range;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, RecvTimeoutError, Sender};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};

use crate::audio::capture::{rms_dbfs, MicInput, TARGET_RATE};
use crate::controller::DictationState;
use crate::engine::models;
use crate::engine::sherpa::{DecodeOptions, SherpaEngine};
use crate::engine::{AudioClip, EngineCtx, SttEngine, Word};
use crate::history::{Outcome, Record};
use crate::hotkey::ll_hook::USER_KEY_SEQ;
use crate::ipc::{events, AppState, ErrorEvent, MicLevel, StateChanged, TranscriptReady};
use crate::output::inserter::{self, InsertMode};
use crate::output::target;
use crate::postprocess::PostCtx;
use crate::settings::DeliveryMode;
use crate::vad::silero::Segmenter;

/// The window the user is typing in, as a raw handle. 0 when it cannot be read (or off Windows).
#[cfg(windows)]
fn foreground_hwnd() -> usize {
    use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;
    unsafe { GetForegroundWindow().0 as usize }
}

/// Off Windows there is no foreground window, so the reset never triggers.
#[cfg(not(windows))]
fn foreground_hwnd() -> usize {
    0
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkerCmd {
    Start,
    /// Stop and insert; carries when the hotkey was let go (the post-roll counts from then).
    Stop(Instant),
    Cancel,
    /// Settings changed: reload the model next time if the model or threads changed.
    Reconfigure,
}

/// Sent back to the controller when a recording ends without a Stop/Cancel from it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkerNote {
    Ended,
}

/// Payload of `transcript_partial`.
#[derive(Debug, Clone, Serialize, PartialEq, Default)]
pub struct TranscriptPartial {
    /// Committed text not typed into the window yet (e.g. waiting for the hotkey to be let go).
    pub final_text: String,
    /// Words of the segment being spoken that are not committed yet; may still change.
    pub partial_text: String,
}

const TICK: Duration = Duration::from_millis(30);
const PARTIAL_EVERY: Duration = Duration::from_millis(250);
/// One `mic_level` per this many samples of audio (32 ms), so the overlay wave moves smoothly.
const LEVEL_EVERY: usize = 512;
/// Audio kept from before the hotkey press while the mic is warm.
const PRE_ROLL: usize = (TARGET_RATE as usize * 3) / 10;
/// Extra audio around each VAD segment so word edges aren't clipped.
const SEGMENT_PAD: usize = TARGET_RATE as usize / 4;
/// Maximum audio still captured after the key is released on a manual stop (the last syllable may
/// still be in the device buffer). 80 ms clipped trailing words ("Puku" → "Pokemon"), T09-v2.
/// Must be ≥ 250 ms: trailing-audio experiment (110 clips) showed 61 clips lose the last word at
/// 200 ms. In real use the adaptive path picks `POST_ROLL_SHORT` when the VAD is already silent.
const POST_ROLL: Duration = Duration::from_millis(250);
/// Short post-roll when the VAD already reports silence at the release (T21): just the mic's
/// WASAPI buffer latency (~10–40 ms on most Windows devices, capped at 80 ms for safety).
const POST_ROLL_SHORT: Duration = Duration::from_millis(80);
/// If the last speech was at least this long before the release, use the short post-roll (T21).
const SILENCE_FOR_SHORT: Duration = Duration::from_millis(200);
/// Default `LiveTuning::lookback_ms`: the window starts this long before the VAD reports speech.
/// The VAD's own lag is ~0.3–0.6 s; a longer quiet lead-in also decodes better (bench WER 16.0%
/// at 850 ms → 14.7% at 1500 ms, no extra lag).
const LOOKBACK_MS: u32 = 1500;
/// Decode time grows with the window (~45 ms per second of audio), so once the window of partial
/// decodes is longer than this, its start moves up to a committed word (see `reanchor_point`).
const WINDOW_MAX_MS: u32 = 5000;
/// Committed audio kept at the start of the window after a move, so the model keeps some context.
const CONTEXT_MS: u32 = 2000;
/// When words touch, the window starts this much before the word it moves to.
const CUT_MARGIN_MS: u32 = 60;
/// Look this much further back for a pause between words to cut in.
const PAUSE_SEARCH_MS: u32 = 600;
/// A gap between words at least this long counts as a pause.
const PAUSE_MS: u32 = 120;
/// Default `LiveTuning::hold_ms`.
const HOLD_MS: u32 = 0;
/// Default `LiveTuning::first_ms`.
const FIRST_MS: u32 = 0;
/// Don't move the window by less than this.
const MIN_ADVANCE_MS: u32 = 1000;
/// Don't trim the window at stop by less than this (T21): a short trim saves little decode time.
const MIN_TRIM_MS: u32 = 300;
/// At stop, words of the last decode that end at least this long before its end are taken as
/// final, so the decode on the release → text path starts after them (T21).
const STOP_SETTLE_MS: u32 = 300;
/// Context kept before the first word the stop decode has to find (T21). Shorter is faster
/// (~100 ms per second of window) but the bench WER rose below 1500 ms.
const STOP_CONTEXT_MS: u32 = 1000;
/// Paste-on-stop decodes only at pauses, so a long stretch without one would all be decoded on
/// stop (14 s took 1.5 s). Once the open window is this long it gets partial decodes too (typed
/// nothing), which commit words and move the window, so the decode on stop stays short.
const PASTE_WINDOW_MS: u32 = 6000;
/// While speaking, new words go to the history at most this often.
const SAVE_EVERY: Duration = Duration::from_secs(1);
/// The longest the insertion waits for the history to confirm that the text is stored (normally
/// well under a millisecond). The text is queued for the history either way.
const SAVE_WAIT: Duration = Duration::from_millis(50);
/// The same after the insertion, where nobody waits for it.
const SAVE_WAIT_AFTER: Duration = Duration::from_millis(500);
const MAX_RECORDING: Duration = Duration::from_secs(10 * 60);
/// Keep the mic open this long after a dictation so the next one starts instantly.
const MIC_WARM_FOR: Duration = Duration::from_secs(60);

pub fn spawn(app: AppHandle, rx: Receiver<WorkerCmd>, notes: Sender<WorkerNote>) {
    let res = std::thread::Builder::new()
        .name("dictation".into())
        .spawn(move || Worker::new(app, notes).run(rx));
    if let Err(e) = res {
        tracing::error!("cannot start dictation thread: {e}");
    }
}

struct Session {
    audio: Vec<f32>,
    /// Decoding and commit state; `live.text` is everything committed so far.
    live: Live,
    /// Bytes of `live.text` already typed into the user's window.
    typed: usize,
    /// The post-processed text typed into the window so far in this sentence (Live mode): the
    /// `prev_text` for the next chunk's post-processing. Cleared when the user types or moves.
    typed_out: String,
    /// Delivery mode, fixed for the whole recording.
    mode: DeliveryMode,
    last_partial: Instant,
    last_speech: Instant,
    started: Instant,
    peak_db: f32,
    /// Last seen user key-press counter (T17): a change means the user typed something.
    last_key_seq: u64,
    /// Last seen foreground window handle (T17): a change means the user moved to another field.
    last_hwnd: usize,
    /// Unix time in milliseconds; also this dictation's key in the history.
    created_at: i64,
    /// Everything typed into the user's window in this dictation.
    out: String,
    /// Program of the window the text goes into.
    target_app: String,
    /// The window refused text while speaking: the rest waits until the end.
    blocked: bool,
    /// Bytes of `live.text` already handed to the history, and when.
    saved: usize,
    saved_at: Instant,
}

struct Worker {
    app: AppHandle,
    notes: Sender<WorkerNote>,
    engine: Option<SherpaEngine>,
    /// (model, threads, beam width): 0 = greedy (no hotwords), see `beam_width`.
    engine_key: (String, u32, i32),
    /// "My words" for the engine, snapshot when a dictation starts.
    hotwords: Vec<String>,
    vad: Option<Segmenter>,
    mic: Option<MicInput>,
    mic_close_at: Option<Instant>,
    pre_roll: Vec<f32>,
    session: Option<Session>,
    /// Audio not yet turned into a `mic_level` (fewer than `LEVEL_EVERY` samples).
    level_buf: Vec<f32>,
    last_used: Instant,
    buf: Vec<f32>,
    /// Decode time per second of window, from the last decode of more than 1 s (T21).
    ms_per_s: Cell<u32>,
}

impl Worker {
    fn new(app: AppHandle, notes: Sender<WorkerNote>) -> Self {
        Self {
            app,
            notes,
            engine: None,
            engine_key: (String::new(), 0, 0),
            hotwords: Vec::new(),
            vad: None,
            mic: None,
            mic_close_at: None,
            pre_roll: Vec::with_capacity(PRE_ROLL * 2),
            session: None,
            level_buf: Vec::with_capacity(LEVEL_EVERY * 2),
            last_used: Instant::now(),
            buf: Vec::with_capacity(16_000),
            ms_per_s: Cell::new(100),
        }
    }

    fn run(mut self, rx: Receiver<WorkerCmd>) {
        // Load the model in the background at startup, so the first dictation is fast.
        if let Err(e) = self.ensure_engine() {
            tracing::warn!("speech model not loaded at startup: {e:#}");
        }
        loop {
            let busy = self.session.is_some() || self.mic.is_some();
            let timeout = if busy { TICK } else { Duration::from_secs(5) };
            match rx.recv_timeout(timeout) {
                Ok(WorkerCmd::Start) => self.start(),
                Ok(WorkerCmd::Stop(released)) => self.finish_with(true, false, released),
                Ok(WorkerCmd::Cancel) => self.finish_with(false, false, Instant::now()),
                Ok(WorkerCmd::Reconfigure) => {
                    if self.session.is_none() {
                        self.mic = None;
                        if self.wanted_engine_key() != self.engine_key {
                            // Reload now (e.g. the delivery mode changed the beam width), so the
                            // next dictation doesn't wait for it. An unloaded model stays unloaded.
                            let was_loaded = self.engine.is_some();
                            self.engine = None;
                            if was_loaded {
                                if let Err(e) = self.ensure_engine() {
                                    tracing::warn!("speech model not reloaded: {e:#}");
                                }
                            }
                        }
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
            self.tick();
        }
    }

    fn settings(&self) -> crate::settings::Settings {
        self.app.state::<AppState>().settings()
    }

    fn wanted_engine_key(&self) -> (String, u32, i32) {
        let s = self.settings();
        let width = beam_width(s.delivery_mode, !s.hotwords().is_empty());
        (s.model_id, s.threads, width)
    }

    fn ensure_engine(&mut self) -> anyhow::Result<()> {
        let key = self.wanted_engine_key();
        if self.engine.as_ref().is_some_and(|e| e.is_loaded()) && key == self.engine_key {
            return Ok(());
        }
        self.engine = None;
        let mut engine = SherpaEngine::with_options(
            &key.0,
            models::model_dir(&key.0)?,
            key.1,
            decode_options(key.2),
        );
        engine.load()?;
        self.engine = Some(engine);
        self.engine_key = key;
        if self.vad.is_none() {
            self.vad = Some(Segmenter::new(&models::vad_path()?)?);
        }
        Ok(())
    }

    fn emit<S: Serialize + Clone>(&self, event: &str, payload: S) {
        if let Err(e) = self.app.emit(event, payload) {
            tracing::warn!("cannot emit {event}: {e}");
        }
    }

    fn set_state(&self, state: DictationState) {
        crate::hotkey::ll_hook::RECORDING.store(
            state == DictationState::Recording,
            std::sync::atomic::Ordering::Relaxed,
        );
        self.emit(events::STATE_CHANGED, StateChanged { state });
    }

    fn fail(&mut self, msg: String) {
        tracing::error!("dictation failed: {msg}");
        let msg = match self.keep_words(Outcome::Interrupted) {
            Some(place) => format!("{msg}. {place}"),
            None => msg,
        };
        crate::overlay::show(&self.app);
        self.set_state(DictationState::Error(msg.clone()));
        self.emit(events::ERROR, ErrorEvent { message: msg });
        let _ = self.notes.send(WorkerNote::Ended);
        // Leave the error on screen for a moment.
        let app = self.app.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(4));
            crate::overlay::hide(&app);
        });
    }

    fn start(&mut self) {
        if self.session.is_some() {
            return;
        }
        crate::overlay::show(&self.app);
        self.set_state(DictationState::Recording);
        self.emit(events::TRANSCRIPT_PARTIAL, TranscriptPartial::default());

        let settings = self.settings();
        self.hotwords = settings.hotwords();
        if self.mic.as_ref().is_some_and(|m| m.has_failed()) {
            self.mic = None;
        }
        if self.mic.is_none() {
            self.pre_roll.clear();
            match MicInput::open(settings.mic_id.as_deref()) {
                Ok(m) => self.mic = Some(m),
                Err(e) => return self.fail(format!("Microphone: {e:#}")),
            }
        }
        self.mic_close_at = None;
        let mut audio = Vec::with_capacity(TARGET_RATE as usize * 60);
        audio.extend_from_slice(&self.pre_roll);
        self.pre_roll.clear();
        self.level_buf.clear();
        self.session = Some(Session {
            audio,
            live: Live::default(),
            typed: 0,
            typed_out: String::new(),
            mode: settings.delivery_mode,
            last_partial: Instant::now(),
            last_speech: Instant::now(),
            started: Instant::now(),
            peak_db: -100.0,
            last_key_seq: USER_KEY_SEQ.load(Ordering::Relaxed),
            last_hwnd: foreground_hwnd(),
            created_at: unix_ms(),
            out: String::new(),
            target_app: target::foreground_app(),
            blocked: false,
            saved: 0,
            saved_at: Instant::now(),
        });
        // Loading can take a second the first time; audio keeps buffering in the mic ring meanwhile.
        if let Err(e) = self.ensure_engine() {
            return self.fail(format!("{e:#}"));
        }
        if let (Some(vad), Some(s)) = (&self.vad, &self.session) {
            vad.reset();
            vad.accept(&s.audio);
        }
        tracing::info!(mode = ?settings.delivery_mode, "recording started");
    }

    fn tick(&mut self) {
        let Some(mic) = self.mic.as_mut() else {
            self.maybe_unload();
            return;
        };
        self.buf.clear();
        mic.read_16k(&mut self.buf);
        let mic_failed = mic.has_failed();

        if self.session.is_none() {
            // Warm mic between dictations: keep only the pre-roll.
            self.pre_roll.extend_from_slice(&self.buf);
            if self.pre_roll.len() > PRE_ROLL {
                let cut = self.pre_roll.len() - PRE_ROLL;
                self.pre_roll.drain(..cut);
            }
            if mic_failed || self.mic_close_at.is_some_and(|t| Instant::now() >= t) {
                self.mic = None;
                self.pre_roll.clear();
                tracing::debug!("microphone closed");
            }
            return;
        }
        if mic_failed {
            return self.fail("The microphone stopped (unplugged?)".into());
        }

        let level = rms_dbfs(&self.buf);
        if let (Some(vad), Some(s)) = (&self.vad, self.session.as_mut()) {
            s.audio.extend_from_slice(&self.buf);
            s.peak_db = s.peak_db.max(level);
            vad.accept(&self.buf);
        }
        // Levels are cut by audio time, not wall time: after a slow decode several come at once and
        // the overlay queues them, so the wave keeps an even pace.
        self.level_buf.extend_from_slice(&self.buf);
        let (blocks, _) = self.level_buf.as_chunks::<LEVEL_EVERY>();
        let rms: Vec<f32> = blocks.iter().map(|b| rms_dbfs(b)).collect();
        self.level_buf.drain(..rms.len() * LEVEL_EVERY);
        for rms in rms {
            self.emit(events::MIC_LEVEL, MicLevel { rms });
        }

        let mut changed = self.decode_finished_segments();
        let speaking = self.vad.as_ref().is_some_and(|v| v.speaking());
        if speaking || changed {
            if let Some(s) = self.session.as_mut() {
                s.last_speech = Instant::now();
                if speaking {
                    s.live.speech(s.audio.len());
                }
            }
        }
        // Paste-on-stop decodes only at pauses (and in long stretches without one) and types
        // nothing until the recording ends.
        let live = self
            .session
            .as_ref()
            .is_some_and(|s| s.mode == DeliveryMode::Live);
        let due = self.session.as_ref().is_some_and(|s| {
            s.last_partial.elapsed() >= PARTIAL_EVERY
                && wants_partial(s.mode, s.live.window_ms(s.audio.len()))
        });
        if due && speaking {
            changed |= self.decode_partial();
        }
        // Live typing: committed words go into the focused window as soon as no keys are held
        // (hands-free mode). While the hotkey is held they wait, and go in when it's released.
        if live
            && self
                .session
                .as_ref()
                .is_some_and(|s| !s.blocked && s.typed < s.live.text.len())
        {
            match self.type_pending() {
                Ok(true) => changed = true,
                Ok(false) => {}
                Err(e) => {
                    // Keep listening: at the end the rest goes in, or onto the clipboard.
                    tracing::warn!("cannot type into the window, holding the text: {e:#}");
                    if let Some(s) = self.session.as_mut() {
                        s.blocked = true;
                    }
                }
            }
        }
        if changed {
            self.emit_partial();
        }
        self.save_progress();
        if self
            .session
            .as_ref()
            .is_some_and(|s| s.started.elapsed() >= MAX_RECORDING)
        {
            tracing::info!("recording hit the 10 minute limit");
            let _ = self.notes.send(WorkerNote::Ended);
            self.finish_with(true, false, Instant::now());
        } else if let Some(silent_for) = self.session.as_ref().map(|s| s.last_speech.elapsed()) {
            let limit_secs = self.settings().auto_stop_silence_secs;
            if silence_timed_out(silent_for, limit_secs) {
                tracing::info!(
                    silent_secs = silent_for.as_secs(),
                    "recording auto-stopped after silence"
                );
                let _ = self.notes.send(WorkerNote::Ended);
                self.finish_with(true, true, Instant::now());
            }
        }
    }

    /// Decode segments the VAD has closed and commit their words not typed yet. Returns true if
    /// anything changed.
    fn decode_finished_segments(&mut self) -> bool {
        let Some(vad) = &self.vad else { return false };
        let segments = vad.pop_finished();
        if segments.is_empty() {
            return false;
        }
        let (engine, hotwords, rate) = (&self.engine, &self.hotwords, &self.ms_per_s);
        if let Some(s) = self.session.as_mut() {
            for seg in segments {
                s.live
                    .segment_end(&s.audio, seg.start, seg.samples.len(), |w| {
                        decode_with(engine, hotwords, rate, w)
                    });
            }
        }
        true
    }

    /// Re-decode the speech so far and commit the words that became stable.
    fn decode_partial(&mut self) -> bool {
        let (engine, hotwords, rate) = (&self.engine, &self.hotwords, &self.ms_per_s);
        let Some(s) = self.session.as_mut() else {
            return false;
        };
        // Partials start every PARTIAL_EVERY (not PARTIAL_EVERY after the last one ended); the
        // worker still waits a tick between decodes, so commands and the mic keep being served.
        s.last_partial = Instant::now();
        s.live
            .partial(&s.audio, |w| decode_with(engine, hotwords, rate, w))
    }

    fn emit_partial(&self) {
        if let Some(s) = &self.session {
            self.emit(
                events::TRANSCRIPT_PARTIAL,
                TranscriptPartial {
                    final_text: s.live.text[s.typed..].trim().to_string(),
                    partial_text: s.live.preview(),
                },
            );
        }
    }

    /// End the recording. `released`: when the hotkey was let go (the Stop may have waited for a
    /// decode); release → text is counted from then.
    fn finish_with(&mut self, insert: bool, silence_timeout: bool, released: Instant) {
        if self.session.is_none() {
            return;
        }
        let wait_ms = released.elapsed().as_millis() as u32;
        if !insert {
            self.end_session_ui();
            tracing::info!("recording cancelled");
            self.keep_words(Outcome::Cancelled);
            return;
        }
        self.set_state(DictationState::Finishing);
        if !silence_timeout {
            self.post_roll(released);
        }
        if let (Some(mic), Some(vad), Some(s)) =
            (self.mic.as_mut(), &self.vad, self.session.as_mut())
        {
            self.buf.clear();
            mic.read_16k(&mut self.buf);
            s.audio.extend_from_slice(&self.buf);
            vad.accept(&self.buf);
            vad.flush();
        }
        self.decode_rest();
        let (engine, hotwords, rate) = (&self.engine, &self.hotwords, &self.ms_per_s);
        if let Some(s) = self.session.as_mut() {
            // Speech the VAD never confirmed (very short words): decode what's left if it wasn't
            // silence and is brief enough that it isn't a long stretch of room noise.
            let done = s.live.done_until();
            let rest = s.audio.len().saturating_sub(done);
            if !silence_timeout
                && s.live.text.is_empty()
                && s.peak_db > -45.0
                && rest > TARGET_RATE as usize / 4
                && rest <= TARGET_RATE as usize * 3
            {
                s.live.segment_end(&s.audio, done, rest, |w| {
                    decode_with(engine, hotwords, rate, w)
                });
            }
            s.live.end();
        }
        crate::overlay::hide(&self.app);
        let decode_ms = released.elapsed().as_millis() as u32;
        // The user typed, pressed Enter or moved to another window: see `type_pending`.
        self.reset_sentence_if_user_moved();
        let (chunk, mode) = self.last_chunk();
        let Some(mut s) = self.session.take() else {
            return;
        };
        if let Some(v) = &self.vad {
            v.reset();
        }
        // Stored before it is inserted, so a crash or a lost window can't lose it (T12).
        let mut save_ms = 0;
        if !chunk.is_empty() {
            s.target_app = target::foreground_app();
            if let Some(r) = self.record(&s, &chunk, Outcome::Recording) {
                let t = Instant::now();
                let state = self.app.state::<AppState>();
                state.history.save_and_wait(r, SAVE_WAIT);
                save_ms = t.elapsed().as_millis() as u32;
            }
        }
        let inserted = inserter::insert_text(&chunk, mode);
        tracing::debug!(text = %chunk, ok = inserted.is_ok(), "inserted");
        let total_ms = released.elapsed().as_millis() as u32;
        tracing::info!(
            mode = ?s.mode,
            audio_s = s.audio.len() as f32 / TARGET_RATE as f32,
            chars = s.out.len() + chunk.len(),
            wait_ms,
            decode_ms,
            save_ms,
            total_ms,
            post_roll_ms = decode_ms.saturating_sub(wait_ms).min(POST_ROLL.as_millis() as u32),
            "dictation done"
        );
        // Only a trailing space missing is nothing to bother the user with.
        let mut blocked = false;
        let mut copied = false;
        if let Err(e) = inserted {
            tracing::warn!("text not inserted: {e:#}");
            blocked = !chunk.trim().is_empty();
            copied = blocked && inserter::copy_text(chunk.trim()).is_ok();
        }
        let outcome = if blocked {
            Outcome::Clipboard
        } else {
            Outcome::Inserted
        };
        let id = self
            .record(&s, &chunk, outcome)
            .and_then(|r| {
                let r = Record {
                    ms_transcribe: decode_ms,
                    ms_total: total_ms,
                    ..r
                };
                let state = self.app.state::<AppState>();
                state.history.save_and_wait(r, SAVE_WAIT_AFTER)
            })
            .unwrap_or(0);
        self.emit(
            events::TRANSCRIPT_READY,
            TranscriptReady {
                id,
                text: format!("{}{chunk}", s.out).trim().to_string(),
                ms_total: total_ms,
            },
        );
        self.emit(events::HISTORY_CHANGED, ());
        self.end_session_ui();
        if blocked {
            let partly = !s.out.trim().is_empty();
            self.fail(blocked_message(copied, partly, id > 0).into());
        }
    }

    /// Decode the speech that is left after the recording ended.
    fn decode_rest(&mut self) {
        if let Some(s) = self.session.as_mut() {
            s.live.settle_for_stop(STOP_SETTLE_MS, STOP_CONTEXT_MS);
        }
        self.decode_finished_segments();
    }

    /// The history row for this dictation when `chunk` comes after what is already typed. None
    /// when there is nothing to store or the history is off.
    fn record(&self, s: &Session, chunk: &str, outcome: Outcome) -> Option<Record> {
        if !self.settings().history_on {
            return None;
        }
        let text = format!("{}{chunk}", s.out);
        let final_text = match text.trim() {
            // Clean-up left nothing ("um"): keep a row that already exists as it was heard.
            "" if s.saved > 0 => s.live.text.trim(),
            "" => return None,
            t => t,
        };
        Some(Record {
            key: s.created_at as u64,
            created_at: s.created_at,
            raw_text: s.live.text.trim().to_string(),
            final_text: final_text.to_string(),
            engine: self.engine_key.0.clone(),
            audio_ms: (s.audio.len() / SAMPLES_PER_MS) as u32,
            target_app: s.target_app.clone(),
            outcome,
            ..Record::default()
        })
    }

    /// Hand new words to the history while the user is still speaking. Only queues them.
    fn save_progress(&mut self) {
        let due = self
            .session
            .as_ref()
            .filter(|s| s.live.text.len() > s.saved && s.saved_at.elapsed() >= SAVE_EVERY);
        let Some(s) = due else { return };
        // Not cleaned up yet, that happens when the words are typed.
        let Some(r) = self.record(s, &s.live.text[s.typed..], Outcome::Recording) else {
            return;
        };
        self.app.state::<AppState>().history.save(r);
        if let Some(s) = self.session.as_mut() {
            s.saved = s.live.text.len();
            s.saved_at = Instant::now();
        }
    }

    /// The recording ended without inserting its text (cancelled, microphone unplugged): decode
    /// what is left and keep the words in the history. When something broke and the history is
    /// off, words that were not typed go to the clipboard. Returns where the words are, for the
    /// error message.
    fn keep_words(&mut self, outcome: Outcome) -> Option<&'static str> {
        self.session.as_ref()?;
        let history_on = self.settings().history_on;
        if history_on || outcome != Outcome::Cancelled {
            if let Some(v) = &self.vad {
                v.flush();
            }
            self.decode_rest();
            if let Some(s) = self.session.as_mut() {
                s.live.end();
            }
        }
        let (chunk, _) = self.last_chunk();
        let s = self.session.take()?;
        if let Some(v) = &self.vad {
            v.reset();
        }
        if let Some(r) = self.record(&s, &chunk, outcome) {
            let state = self.app.state::<AppState>();
            let stored = state.history.save_and_wait(r, SAVE_WAIT_AFTER);
            self.emit(events::HISTORY_CHANGED, ());
            if stored.is_some() {
                return Some("Your words are in History");
            }
        }
        let rest = chunk.trim();
        (outcome != Outcome::Cancelled && !rest.is_empty() && inserter::copy_text(rest).is_ok())
            .then_some("Your words are on the clipboard: press Ctrl+V")
    }

    /// The post-roll after a manual stop (T21): audio keeps coming until `released + post_dur`,
    /// counted from the release, so a decode the Stop waited for already counts toward it.
    /// Words the last decode settled are committed and the window trimmed; if a decode of what
    /// is left fits in the time remaining, it runs now ("head decode").
    ///
    /// **Adaptive:** when the VAD already reports silence at release (the user finished speaking
    /// before letting go), the post-roll is just `POST_ROLL_SHORT` (mic buffer lag); the full
    /// `POST_ROLL` is used only when the user may still be speaking.
    fn post_roll(&mut self, released: Instant) {
        let post_dur = self
            .session
            .as_ref()
            .map(|s| {
                if released.saturating_duration_since(s.last_speech) >= SILENCE_FOR_SHORT {
                    POST_ROLL_SHORT
                } else {
                    POST_ROLL
                }
            })
            .unwrap_or(POST_ROLL);
        let end = released + post_dur;
        let (engine, hotwords, rate) = (&self.engine, &self.hotwords, &self.ms_per_s);
        if let (Some(mic), Some(vad), Some(s)) =
            (self.mic.as_mut(), &self.vad, self.session.as_mut())
        {
            self.buf.clear();
            mic.read_16k(&mut self.buf);
            s.audio.extend_from_slice(&self.buf);
            vad.accept(&self.buf);
            s.live.settle_for_stop(STOP_SETTLE_MS, STOP_CONTEXT_MS);
            let window_ms = s.live.window_ms(s.audio.len());
            let left = end.saturating_duration_since(Instant::now());
            if window_ms > 0
                && Duration::from_millis(head_estimate_ms(window_ms, rate.get()).into()) <= left
            {
                s.live
                    .partial(&s.audio, |w| decode_with(engine, hotwords, rate, w));
            }
        }
        let left = end.saturating_duration_since(Instant::now());
        if !left.is_zero() {
            std::thread::sleep(left);
        }
    }

    /// Drops the held-back punctuation when the user typed something or moved to another window
    /// since the last typed chunk, so the next sentence never starts with a "." (T17).
    fn reset_sentence_if_user_moved(&mut self) {
        let Some(s) = self.session.as_mut() else {
            return;
        };
        let key_seq = USER_KEY_SEQ.load(Ordering::Relaxed);
        let hwnd = foreground_hwnd();
        let moved = key_seq != s.last_key_seq || (hwnd != 0 && hwnd != s.last_hwnd);
        s.last_key_seq = key_seq;
        s.last_hwnd = hwnd;
        if moved && s.typed > 0 {
            s.live.discard_pending_punct();
            // What was typed before no longer leads into the next words.
            s.typed_out.clear();
        }
    }

    /// The text that is still missing in the user's window when the recording ends, and how to
    /// insert it. Paste-on-stop: the whole transcript, post-processed once.
    fn last_chunk(&self) -> (String, InsertMode) {
        let settings = self.settings();
        let Some(s) = self.session.as_ref() else {
            return (String::new(), settings.insert_mode);
        };
        if s.mode == DeliveryMode::PasteOnStop {
            let ctx = settings.post_ctx();
            let text = paste_text(&s.live.text, ctx, settings.add_trailing_space);
            return (text, settings.insert_mode);
        }
        let ctx = chunk_ctx(settings.post_ctx(), &s.typed_out, true);
        let text = crate::postprocess::run_pipeline(&s.live.text[s.typed..], &ctx);
        let chunk = live_chunk(&text, s.typed > 0, settings.add_trailing_space);
        // Once words went in as key events, the rest goes the same way: a Ctrl+V paste after
        // typed keys was seen landing at the start of the line in Notepad.
        let mode = if s.typed > 0 {
            InsertMode::Type
        } else {
            settings.insert_mode
        };
        (chunk, mode)
    }

    /// Live, while speaking: type committed words that aren't in the window yet. Returns Ok(true)
    /// if something was typed. What is left when the recording ends is `last_chunk`.
    fn type_pending(&mut self) -> anyhow::Result<bool> {
        let settings = self.settings();
        // The user typed, pressed Enter or moved to another window: the next words start a new
        // sentence, so a held-back "." must not land in front of them (T17).
        self.reset_sentence_if_user_moved();
        let Some(s) = self.session.as_ref() else {
            return Ok(false);
        };
        // Post-processing runs per typed chunk, which is often mid-sentence (see T10 Questions).
        // Typed text is never taken back, so while talking, trailing words that may start a
        // longer dictionary entry (" Chat" when "GPT" may come next) wait for the next words.
        // Only the end of the utterance decides about the trailing period (T17); the text typed
        // before is the context for casing and context rules (T09-v2).
        let ctx = chunk_ctx(settings.post_ctx(), &s.typed_out, false);
        let pending = &s.live.text[s.typed..];
        let cut = crate::postprocess::dictionary::open_tail(pending, &held_entries(&ctx));
        let text = crate::postprocess::run_pipeline(&pending[..cut], &ctx);
        let chunk = live_chunk(&text, s.typed > 0, false);
        if chunk.is_empty() || crate::winkeys::keys_held() {
            return Ok(false);
        }
        // Live chunks are a few words every few hundred ms: type them as key events. Paste
        // would swap the clipboard each time and wait 250 ms for the app to read it.
        inserter::insert_now(&chunk, InsertMode::Type)?;
        tracing::debug!(text = %chunk, "typed");
        if let Some(s) = self.session.as_mut() {
            s.typed += cut;
            s.typed_out.push_str(&chunk);
            s.out.push_str(&chunk);
        }
        Ok(true)
    }

    fn end_session_ui(&mut self) {
        crate::overlay::hide(&self.app);
        self.set_state(DictationState::Idle);
        self.last_used = Instant::now();
        let warm = self.settings().keep_mic_warm;
        if warm {
            self.mic_close_at = Some(Instant::now() + MIC_WARM_FOR);
        } else {
            self.mic = None;
        }
    }

    fn maybe_unload(&mut self) {
        let minutes = self.settings().unload_after_minutes;
        if minutes == 0 || self.engine.is_none() {
            return;
        }
        if self.last_used.elapsed() >= Duration::from_secs(minutes as u64 * 60) {
            if let Some(mut e) = self.engine.take() {
                e.unload();
            }
        }
    }
}

fn unix_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

/// What to tell the user when the window did not take the text. `partly`: some of it was typed
/// before, so only the rest is on the clipboard.
fn blocked_message(copied: bool, partly: bool, in_history: bool) -> &'static str {
    match (copied, partly, in_history) {
        (true, false, _) => {
            "Text copied to clipboard — press Ctrl+V (target window blocked typing)"
        }
        (true, true, _) => {
            "The rest is on the clipboard — press Ctrl+V (target window blocked typing)"
        }
        (false, _, true) => "The window blocked typing. Your words are in History",
        (false, _, false) => "The window blocked typing, and the clipboard is not available",
    }
}

/// Beam width for the recognizer: 0 = greedy (no hotwords to boost); with hotwords 2 for Live
/// (decodes 4×/s, so it must stay cheap) and 4 for paste-on-stop (one decode per pause, so the
/// wider beam costs little and keeps rare hotwords from being pruned early).
pub fn beam_width(mode: DeliveryMode, has_hotwords: bool) -> i32 {
    match (has_hotwords, mode) {
        (false, _) => 0,
        (true, DeliveryMode::Live) => 2,
        (true, DeliveryMode::PasteOnStop) => 4,
    }
}

/// Whether the segment being spoken gets partial decodes: always in Live; in paste-on-stop only
/// once the window is `PASTE_WINDOW_MS` long, to keep the decode on stop short.
pub fn wants_partial(mode: DeliveryMode, window_ms: u32) -> bool {
    mode == DeliveryMode::Live || window_ms >= PASTE_WINDOW_MS
}

/// Expected decode time of a `window_ms` window when the last decodes took `ms_per_s` per second
/// of window (T21): decode time is about linear in the window, plus a fixed part.
pub fn head_estimate_ms(window_ms: u32, ms_per_s: u32) -> u32 {
    30 + window_ms * ms_per_s / 1000
}

/// Decoder options for a beam width from `beam_width`.
pub fn decode_options(width: i32) -> DecodeOptions {
    let mut o = DecodeOptions::for_hotwords(width > 0);
    if width > 0 {
        o.max_active_paths = width;
    }
    o
}

/// Entries a live chunk must not split: the dictionary, plus the always-on sound-alike rules
/// that open with a single letter ("g file"), which would otherwise be typed before the next word.
fn held_entries(ctx: &PostCtx) -> Vec<(String, String)> {
    let single_letter = ctx.context_rules.iter().filter(|r| {
        r.require_nearby.is_empty()
            && r.from
                .split_whitespace()
                .next()
                .is_some_and(|w| w.chars().count() == 1)
    });
    ctx.dictionary
        .iter()
        .cloned()
        .chain(single_letter.map(|r| (r.from.clone(), r.to.clone())))
        .collect()
}

/// Post-processing settings for a live chunk: `typed_out` (what this sentence already typed) is
/// the `prev_text`, so a chunk that starts mid-sentence keeps its period, gets no false capital,
/// and context rules see the words before it.
pub fn chunk_ctx(mut ctx: PostCtx, typed_out: &str, at_end: bool) -> PostCtx {
    ctx.at_end = at_end;
    ctx.prev_text = (!typed_out.is_empty()).then(|| typed_out.to_string());
    ctx
}

/// Paste-on-stop output: the whole raw transcript post-processed once as one utterance, plus the
/// trailing space when that setting is on. Empty when there is nothing to insert.
pub fn paste_text(raw: &str, mut ctx: PostCtx, trailing_space: bool) -> String {
    ctx.at_end = true;
    ctx.prev_text = None;
    let mut out = crate::postprocess::run_pipeline(raw, &ctx)
        .trim()
        .to_string();
    if out.is_empty() {
        return out;
    }
    if trailing_space {
        out.push(' ');
    }
    out
}

/// True when silence auto-stop is enabled (`limit_secs > 0`) and at least `limit_secs` have
/// passed without speech.
pub fn silence_timed_out(silent_for: Duration, limit_secs: u32) -> bool {
    limit_secs > 0 && silent_for >= Duration::from_secs(u64::from(limit_secs))
}

/// The audio range to decode for a VAD segment: padded on both sides, never overlapping audio that
/// was already decoded, never past the end.
pub fn segment_range(
    start: usize,
    len: usize,
    done_until: usize,
    audio_len: usize,
    pad: usize,
) -> Range<usize> {
    let from = start.saturating_sub(pad).max(done_until).min(audio_len);
    let to = (start + len + pad).min(audio_len).max(from);
    from..to
}

/// What to type for the next live chunk: `pending` is the untyped end of the committed text (it
/// already has its leading space), plus a trailing space at the end of the dictation when that
/// setting is on and anything was typed.
pub fn live_chunk(pending: &str, typed_before: bool, trailing_space: bool) -> String {
    let mut out = if pending.trim().is_empty() {
        String::new()
    } else {
        pending.to_string()
    };
    if trailing_space && (typed_before || !out.is_empty()) {
        out.push(' ');
    }
    out
}

/// Append words to the committed text, single spaces between them.
pub fn append_words(text: &mut String, words: &[String]) {
    for w in words.iter().map(|w| w.trim()).filter(|w| !w.is_empty()) {
        if !text.is_empty() {
            text.push(' ');
        }
        text.push_str(w);
    }
}

/// A word reduced for comparing decodes: lowercase, punctuation stripped.
fn norm_word(w: &str) -> String {
    w.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// Sentence punctuation at the end of a word ("GPT." → ".").
fn trailing_punct(w: &str) -> &str {
    let t = w.trim_end_matches(['.', ',', '?', '!', ';', ':']);
    &w[t.len()..]
}

/// Where the already-committed words end in a new decode: `words[..j]` lines up with
/// `committed`, compared letter by letter (lowercase, no punctuation, no spaces), so "chat GPT"
/// lines up with "ChatGPT". When the committed text ends inside word `j - 1` (typed "trade", the
/// decode now says "trade-offs."), the rest of that word is returned too ("-offs."). Ties prefer
/// word boundaries, then the cut nearest the committed length. Plain word counting would type a
/// word twice, or lose one, when a decode gains, drops or merges words.
pub fn align(committed: &[String], words: &[&str]) -> (usize, String) {
    if committed.is_empty() {
        return (0, String::new());
    }
    let c: Vec<char> = committed.iter().flat_map(|w| key_word(w)).collect();
    let mut wc: Vec<char> = Vec::new();
    let mut bounds = vec![0];
    for w in words {
        wc.extend(key_word(w));
        bounds.push(wc.len());
    }
    // row[x] = edit distance between c[..i] and wc[..x], row by row over i.
    let mut row: Vec<usize> = (0..=wc.len()).collect();
    for (i, ci) in c.iter().enumerate() {
        let mut next = Vec::with_capacity(wc.len() + 1);
        next.push(i + 1);
        for (x, wx) in wc.iter().enumerate() {
            let sub = row[x] + usize::from(ci != wx);
            next.push(sub.min(row[x + 1] + 1).min(next[x] + 1));
        }
        row = next;
    }
    let inside = |x: usize| !bounds.contains(&x);
    // A cut inside a word only counts when the last committed word is exactly how that word
    // starts ("chat" → "ChatGPT"); otherwise a different word would get a made-up ending
    // ("two" → "today's" must not give "twoday's").
    let last: Vec<char> = committed.last().map(|w| key_word(w)).unwrap_or_default();
    let grows = |x: usize| {
        let t = bounds.partition_point(|&b| b < x) - 1;
        let start = bounds[t];
        !last.is_empty() && x - start == last.len() && wc[start..x] == last[..]
    };
    let x = (0..=wc.len())
        .filter(|&x| !inside(x) || grows(x))
        .min_by_key(|&x| (row[x], inside(x), x.abs_diff(c.len())))
        .unwrap_or(0);
    if inside(x) {
        let t = bounds.partition_point(|&b| b < x) - 1;
        return (t + 1, after_letters(words[t], x - bounds[t]).to_string());
    }
    let j = (0..bounds.len())
        .filter(|&j| bounds[j] == x)
        .min_by_key(|&j| j.abs_diff(committed.len()))
        .unwrap_or(0);
    (j, String::new())
}

/// Where the already-committed words end in a new decode (see `align`).
pub fn committed_end(committed: &[String], words: &[&str]) -> usize {
    align(committed, words).0
}

/// The part of `word` after its first `letters` letters/digits ("trade-offs.", 5 → "-offs.").
fn after_letters(word: &str, letters: usize) -> &str {
    if letters == 0 {
        return word;
    }
    key_letters(word)
        .get(letters - 1)
        .map_or("", |&(end, _)| &word[end..])
}

/// The letters `align` compares, each with the byte offset where its source char ends:
/// lowercase letters and digits spelled out, with a decimal point as "point", so "5.5" and
/// "five point five" line up (the model writes numbers either way, even in two decodes of the
/// same audio).
fn key_letters(w: &str) -> Vec<(usize, char)> {
    const DIGITS: [&str; 10] = [
        "zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine",
    ];
    let chars: Vec<(usize, char)> = w.char_indices().collect();
    let mut out = Vec::new();
    for (k, &(i, ch)) in chars.iter().enumerate() {
        let end = i + ch.len_utf8();
        if let Some(d) = ch.to_digit(10) {
            out.extend(DIGITS[d as usize].chars().map(|c| (end, c)));
        } else if ch.is_alphanumeric() {
            out.extend(ch.to_lowercase().map(|c| (end, c)));
        } else if ch == '.'
            && k > 0
            && chars[k - 1].1.is_ascii_digit()
            && chars.get(k + 1).is_some_and(|c| c.1.is_ascii_digit())
        {
            out.extend("point".chars().map(|c| (end, c)));
        }
    }
    out
}

fn key_word(w: &str) -> Vec<char> {
    key_letters(w).into_iter().map(|(_, c)| c).collect()
}

/// Words that just became stable.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Stable {
    /// The rest of the last committed word, when the decodes now spell it longer ("GPT" after a
    /// typed "chat" that became "ChatGPT"). Typed without a space.
    pub suffix: String,
    pub words: Vec<String>,
}

/// LocalAgreement-2: the words of `newest` that are now stable and not committed yet. A word is
/// stable when the last two decodes agree on it (compared lowercase without punctuation) as part
/// of their common prefix after the committed words; the newest decode's last word is always held
/// back, it is often cut off. The spelling and punctuation come from `newest`.
pub fn stable_new_words(prev: &str, newest: &str, committed: &[String]) -> Stable {
    let p: Vec<&str> = prev.split_whitespace().collect();
    let n: Vec<&str> = newest.split_whitespace().collect();
    let ((pf, _), (nf, suffix)) = (align(committed, &p), align(committed, &n));
    stable_after(&p, pf, &n, nf, suffix)
}

/// `stable_new_words` once the committed words are known to end at `pf` in the previous decode
/// `p` and at `nf` (plus `suffix`) in the newest `n`.
fn stable_after(p: &[&str], pf: usize, n: &[&str], nf: usize, suffix: String) -> Stable {
    if !suffix.is_empty() {
        // The last committed word grew: both decodes must agree on the longer word, and it must
        // not be the newest decode's last word.
        let agreed = pf > 0 && norm_word(p[pf - 1]) == norm_word(n[nf - 1]);
        if !agreed || nf >= n.len() {
            return Stable::default();
        }
    }
    let common = p[pf..]
        .iter()
        .zip(&n[nf..])
        .take(n.len().saturating_sub(nf + 1))
        .take_while(|(a, b)| norm_word(a) == norm_word(b))
        .count();
    Stable {
        suffix,
        words: n[nf..nf + common].iter().map(|w| w.to_string()).collect(),
    }
}

/// Where context should start so that words `k..count` give at least `context_ms` before the end
/// of word `count - 1`: `(k, cut_ms)`, cutting in a pause between words when there is one nearby.
/// `(0, 0)` (everything) when the words are shorter than that.
fn context_start(words: &[Word], count: usize, context_ms: u32) -> (usize, u32) {
    let Some(last) = count.checked_sub(1).and_then(|i| words.get(i)) else {
        return (0, 0);
    };
    let target = last.end_ms.saturating_sub(context_ms);
    let Some(first) = (1..count).rev().find(|&k| words[k].start_ms <= target) else {
        return (0, 0);
    };
    let gap = |k: usize| words[k].start_ms.saturating_sub(words[k - 1].end_ms);
    let k = (1..=first)
        .rev()
        .take_while(|&k| words[k].start_ms + PAUSE_SEARCH_MS >= words[first].start_ms)
        .find(|&k| gap(k) >= PAUSE_MS)
        .unwrap_or(first);
    let (start, prev_end) = (words[k].start_ms, words[k - 1].end_ms);
    let cut_ms = if prev_end < start {
        prev_end + (start - prev_end) / 2
    } else {
        start.saturating_sub(CUT_MARGIN_MS)
    };
    (k, cut_ms)
}

/// Where to move the start of a long partial window: `Some((k, cut_ms))` means restart it
/// `cut_ms` into the current window, just before word `k`, keeping committed words `k..` as about
/// `CONTEXT_MS` of context (see `context_start`). `words` are the newest decode's words with
/// times, the first `committed` of them already committed. None if the window is short or can't
/// move far enough.
pub fn reanchor_point(words: &[Word], committed: usize, window_ms: u32) -> Option<(usize, u32)> {
    if window_ms <= WINDOW_MAX_MS || committed < 2 {
        return None;
    }
    let (k, cut_ms) = context_start(words, committed.min(words.len()), CONTEXT_MS);
    (cut_ms >= MIN_ADVANCE_MS).then_some((k, cut_ms))
}

/// Words that just became committed.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Commit {
    /// Typed right after the last committed word, without a space (see `Stable::suffix`).
    pub suffix: String,
    pub words: Vec<String>,
    /// How the newest and the previous decode spell the already-committed word just before the
    /// new words: they say whether held-back punctuation after that word belongs there.
    pub before: Option<String>,
    pub before_prev: Option<String>,
}

/// Commit state of the decode window: which of its words are committed, and the last decode.
#[derive(Debug, Default, Clone)]
pub struct SegmentCommitter {
    /// The last partial decode, and its word times (empty when it had none).
    newest: String,
    newest_words: Vec<Word>,
    /// How long the window of the last partial decode was.
    newest_ms: u32,
    /// Words of the window already committed (typed, waiting to be typed, or context).
    committed: Vec<String>,
    /// Where in the window the last committed word ends, when the decodes had word times.
    committed_ms: Option<u32>,
}

/// Letter alignment is trusted when its cut agrees this closely with where the committed text
/// ends in time. Word times move ~0.1–0.3 s between decodes (the last word before a pause can
/// stretch more, so start times are compared); one repeated phrase is 1.5 s or more.
const CUT_TOLERANCE_MS: u32 = 500;

/// Whether cutting before word `j` fits committed text that ends at `ms`: the last committed
/// word starts before then, and the next word does not start well before then.
fn cut_fits(words: &[Word], j: usize, ms: u32) -> bool {
    let last_ok = j == 0 || words[j - 1].start_ms < ms + CUT_TOLERANCE_MS;
    let next_ok = words
        .get(j)
        .is_none_or(|w| w.start_ms + CUT_TOLERANCE_MS > ms);
    last_ok && next_ok
}

/// The cut after the last few committed words, found by letters anywhere in the decode, and
/// among equally good matches the one nearest `ms` in time. Used when the plain alignment does
/// not fit the time: the model dropped or garbled the context at the start of the window, so
/// only the end of the committed text can be matched, and in repeated phrases time tells which
/// repeat is the right one.
fn tail_cut(committed: &[String], words: &[Word], ms: u32) -> Option<usize> {
    // The longest tail that matches well: a decode that dropped the context may hold only the
    // last committed word.
    (1..=TAIL_WORDS)
        .rev()
        .find_map(|k| tail_cut_k(committed, k, words, ms))
}

fn tail_cut_k(committed: &[String], k: usize, words: &[Word], ms: u32) -> Option<usize> {
    let tail: Vec<char> = committed
        .iter()
        .skip(committed.len().saturating_sub(k))
        .flat_map(|w| key_word(w))
        .collect();
    let mut wc: Vec<char> = Vec::new();
    let mut bounds = vec![0];
    for w in words {
        wc.extend(key_word(&w.text));
        bounds.push(wc.len());
    }
    // row[x] = edit distance between tail[..i] and the best wc[s..x] (free start s).
    let mut row: Vec<usize> = vec![0; wc.len() + 1];
    for (i, ci) in tail.iter().enumerate() {
        let mut next = Vec::with_capacity(wc.len() + 1);
        next.push(i + 1);
        for (x, wx) in wc.iter().enumerate() {
            let sub = row[x] + usize::from(ci != wx);
            next.push(sub.min(row[x + 1] + 1).min(next[x] + 1));
        }
        row = next;
    }
    let at = |j: usize| j.checked_sub(1).map_or(0, |i| words[i].end_ms);
    // Within a second of where the committed text ended: the same phrase said again later is
    // a perfect letter match too.
    let j = (0..=words.len())
        .filter(|&j| at(j).abs_diff(ms) <= 1000)
        .min_by_key(|&j| row[bounds[j]] * 4 + (at(j).abs_diff(ms) / 250) as usize)?;
    // A poor match means the committed words are not in this decode at all.
    (row[bounds[j]] * 4 <= tail.len()).then_some(j)
}

/// The cut by time alone: words whose middle is before the committed text ended are committed.
fn time_cut(words: &[Word], ms: u32) -> usize {
    words
        .iter()
        .take_while(|w| (w.start_ms + w.end_ms) / 2 < ms)
        .count()
}

/// How many committed words `tail_cut` matches.
const TAIL_WORDS: usize = 3;

/// A word that can be part of a spoken number ("5.5", "five", "point", "twenty").
fn is_number_word(w: &str) -> bool {
    const WORDS: [&str; 32] = [
        "zero",
        "one",
        "two",
        "three",
        "four",
        "five",
        "six",
        "seven",
        "eight",
        "nine",
        "ten",
        "eleven",
        "twelve",
        "thirteen",
        "fourteen",
        "fifteen",
        "sixteen",
        "seventeen",
        "eighteen",
        "nineteen",
        "twenty",
        "thirty",
        "forty",
        "fifty",
        "sixty",
        "seventy",
        "eighty",
        "ninety",
        "hundred",
        "thousand",
        "million",
        "point",
    ];
    let n = norm_word(w);
    !n.is_empty() && (n.chars().any(|c| c.is_ascii_digit()) || WORDS.contains(&n.as_str()))
}

/// Stable words, less a trailing run of number words: a number still being said changes
/// spelling between decodes ("five point" → "5.5") and is only formatted ("five point five"
/// → "5.5") when it reaches the formatter whole. It is committed once a word follows it.
fn without_open_number(words: &mut Vec<String>, newest: &[&str], end: usize) {
    if newest.get(end).is_some_and(|w| !is_number_word(w)) {
        return;
    }
    while words
        .last()
        .is_some_and(|w| is_number_word(w) && trailing_punct(w).is_empty())
    {
        words.pop();
    }
}

impl SegmentCommitter {
    /// Where the committed words end in the decode `n` (see `align`). With word times, the cut
    /// must also agree (within `CUT_TOLERANCE_MS`) with the time the committed text ends: the model
    /// sometimes drops or garbles the context words at the start of a window, and in repeated
    /// phrases ("I said Opus 5.5. I said Opus 5.5.") letters alone can then line up a whole
    /// phrase off, typing it twice or losing it.
    fn cut(&self, n: &[&str], words: &[Word]) -> (usize, String) {
        let (j, suffix) = align(&self.committed, n);
        match self.committed_ms {
            Some(ms) if !self.committed.is_empty() && words.len() == n.len() => {
                if cut_fits(words, j, ms) {
                    return (j, suffix);
                }
                let jt =
                    tail_cut(&self.committed, words, ms).unwrap_or_else(|| time_cut(words, ms));
                tracing::debug!(letters = j, time = jt, "commit cut by time");
                #[cfg(test)]
                if std::env::var("FV_TRACE").is_ok() {
                    println!(
                        "        cut by time: letters {j}, now {jt} ({ms} ms) tail {:?} in {:?}",
                        tail_cut(&self.committed, words, ms),
                        words
                            .iter()
                            .map(|w| (w.text.as_str(), w.start_ms, w.end_ms))
                            .collect::<Vec<_>>()
                    );
                }
                (jt, String::new())
            }
            _ => (j, suffix),
        }
    }

    /// A new partial decode of the window (`window_ms` long; `words` with times, may be empty).
    /// Returns the words that just became stable and, when the window got too long, how far into
    /// it the next window should start (the commit state is moved there too).
    pub fn partial(
        &mut self,
        newest: &str,
        words: &[Word],
        window_ms: u32,
        hold_ms: u32,
    ) -> (Commit, Option<u32>) {
        let n: Vec<&str> = newest.split_whitespace().collect();
        let p: Vec<&str> = self.newest.split_whitespace().collect();
        let timed = words.len() == n.len();
        let mut commit = self.before_words(&n, words);
        let (nf, suffix) = self.cut(&n, words);
        let (pf, _) = self.cut(&p, &self.newest_words);
        let mut stable = stable_after(&p, pf, &n, nf, suffix);
        if timed {
            // Only words the model has heard at least `hold_ms` of audio after: early decodes of
            // a word that is still being said (or of the very first words) are often wrong.
            let heard = |i: usize| words[i].end_ms + hold_ms <= window_ms;
            if !stable.suffix.is_empty() && !heard(nf - 1) {
                stable = Stable::default();
            }
            let ok = (0..stable.words.len())
                .take_while(|&i| heard(nf + i))
                .count();
            stable.words.truncate(ok);
        }
        let stable_end = nf + stable.words.len();
        without_open_number(&mut stable.words, &n, stable_end);
        if !stable.suffix.is_empty() {
            if let Some(last) = self.committed.last_mut() {
                *last = n[nf - 1].to_string();
            }
        }
        let end = nf + stable.words.len();
        if !stable.suffix.is_empty() || !stable.words.is_empty() {
            self.committed_ms = timed.then(|| words[end - 1].end_ms);
        }
        self.committed.extend(stable.words.iter().cloned());
        self.newest = newest.to_string();
        self.newest_words = if timed { words.to_vec() } else { Vec::new() };
        self.newest_ms = window_ms;
        commit.suffix = stable.suffix;
        commit.words = stable.words;
        if !timed {
            return (commit, None);
        }
        let Some((k, cut_ms)) = reanchor_point(words, end, window_ms) else {
            return (commit, None);
        };
        // From now on only the context words count as committed, and the last decode is seen
        // from the new start, so the next decode compares like with like.
        self.keep_from(&n[k..end], &n[k..], &words[k..], cut_ms);
        (commit, Some(cut_ms))
    }

    /// The window's final decode (the VAD heard a pause). Returns the words not committed yet
    /// (never takes any back) and where in the window the context for the next speech starts
    /// (None: keep no context, e.g. no word times).
    pub fn finish(&mut self, final_text: &str, words: &[Word]) -> (Commit, Option<u32>) {
        let n: Vec<&str> = final_text.split_whitespace().collect();
        let mut commit = self.before_words(&n, words);
        let (from, suffix) = self.cut(&n, words);
        commit.suffix = suffix;
        commit.words = n[from..].iter().map(|w| w.to_string()).collect();
        if n.is_empty() || words.len() != n.len() {
            *self = Self::default();
            return (commit, None);
        }
        let (k, cut_ms) = context_start(words, n.len(), CONTEXT_MS);
        self.keep_from(&n[k..], &n[k..], &words[k..], cut_ms);
        (commit, Some(cut_ms))
    }

    /// How `n` and the previous decode spell the last committed word.
    fn before_words(&self, n: &[&str], words: &[Word]) -> Commit {
        let p: Vec<&str> = self.newest.split_whitespace().collect();
        #[cfg(test)]
        if std::env::var("FV_DEBUG_COMMIT").is_ok() {
            eprintln!(
                "DBG bw n={:?} p={:?} cut_n={} cut_p={}",
                n,
                p,
                self.cut(n, words).0,
                self.cut(&p, &self.newest_words).0
            );
        }
        let at = |ws: &[&str], times: &[Word]| {
            self.cut(ws, times)
                .0
                .checked_sub(1)
                .map(|i| ws[i].to_string())
        };
        Commit {
            before: at(n, words),
            before_prev: at(&p, &self.newest_words),
            ..Commit::default()
        }
    }

    /// The window now starts `cut_ms` later: `committed` (the context words) and `newest` are
    /// what is left of the window's words, `times` their times before the cut.
    fn keep_from(&mut self, committed: &[&str], newest: &[&str], times: &[Word], cut_ms: u32) {
        self.committed = committed.iter().map(|w| w.to_string()).collect();
        self.newest = newest.join(" ");
        self.newest_words = times
            .iter()
            .map(|w| Word {
                start_ms: w.start_ms.saturating_sub(cut_ms),
                end_ms: w.end_ms.saturating_sub(cut_ms),
                ..w.clone()
            })
            .collect();
        self.committed_ms = committed
            .len()
            .checked_sub(1)
            .and_then(|i| self.newest_words.get(i))
            .map(|w| w.end_ms);
    }

    /// A decode of the window that commits nothing (paste-on-stop, T21): it only becomes the
    /// newest decode, whose word times `settle` and `trim` use at stop.
    pub fn observe(&mut self, newest: &str, words: &[Word], window_ms: u32) {
        let timed = words.len() == newest.split_whitespace().count();
        self.newest = newest.to_string();
        self.newest_words = if timed { words.to_vec() } else { Vec::new() };
        self.newest_ms = window_ms;
    }

    /// At stop (T21): commit the last partial decode's words that end at least `settle_ms` before
    /// the end of its window. An offline decode rarely changes a word once that much audio
    /// follows it, so the decode after the post-roll only needs the words after them (see `trim`).
    pub fn settle(&mut self, settle_ms: u32) -> Commit {
        let newest = self.newest.clone();
        let n: Vec<&str> = newest.split_whitespace().collect();
        if n.is_empty() || self.newest_words.len() != n.len() {
            return Commit::default();
        }
        let mut commit = self.before_words(&n, &self.newest_words);
        let (nf, suffix) = self.cut(&n, &self.newest_words);
        let settled = |i: usize| self.newest_words[i].end_ms + settle_ms <= self.newest_ms;
        if !suffix.is_empty() && !settled(nf - 1) {
            return Commit::default();
        }
        let k = (nf..n.len()).take_while(|&i| settled(i)).count();
        if suffix.is_empty() && k == 0 {
            return Commit::default();
        }
        if !suffix.is_empty() {
            if let Some(last) = self.committed.last_mut() {
                *last = n[nf - 1].to_string();
            }
        }
        let words: Vec<String> = n[nf..nf + k].iter().map(|w| w.to_string()).collect();
        self.committed.extend(words.iter().cloned());
        self.committed_ms = Some(self.newest_words[nf + k - 1].end_ms);
        commit.suffix = suffix;
        commit.words = words;
        commit
    }

    /// Move the window start for the final decode at stop (T21): keep about `context_ms` of
    /// committed words before the first word that is not committed yet, using the last partial
    /// decode's word times. Returns how far into the window the new start is; None when there is
    /// no timed decode, fewer than 2 committed words, or the move would be under `MIN_TRIM_MS`.
    pub fn trim(&mut self, context_ms: u32) -> Option<u32> {
        let newest = self.newest.clone();
        let n: Vec<&str> = newest.split_whitespace().collect();
        if n.is_empty() || self.newest_words.len() != n.len() {
            return None;
        }
        let (end, _) = self.cut(&n, &self.newest_words);
        if end < 2 {
            return None;
        }
        let (k, cut_ms) = context_start(&self.newest_words, end, context_ms);
        if cut_ms < MIN_TRIM_MS {
            return None;
        }
        let times = self.newest_words[k..].to_vec();
        self.keep_from(&n[k..end], &n[k..], &times, cut_ms);
        Some(cut_ms)
    }

    /// The newest decode's words that are not committed yet.
    pub fn preview(&self) -> String {
        let words: Vec<&str> = self.newest.split_whitespace().collect();
        let from = self.cut(&words, &self.newest_words).0;
        words.get(from..).map(|ws| ws.join(" ")).unwrap_or_default()
    }
}

const SAMPLES_PER_MS: usize = TARGET_RATE as usize / 1000;

/// Knobs of the live commit, measured on the bench set (see T09 Done notes).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LiveTuning {
    /// A word is typed only once the window has at least this much audio after its end.
    pub hold_ms: u32,
    /// Nothing is typed until the window holds this much audio when there is no context yet
    /// (the start of a dictation): decodes of the first second agree on wrong guesses too often
    /// ("Write a regular expression" → "Right, a regular speech on").
    pub first_ms: u32,
    /// The window starts this long before the moment the VAD reports speech.
    pub lookback_ms: u32,
}

impl Default for LiveTuning {
    fn default() -> Self {
        Self {
            hold_ms: HOLD_MS,
            first_ms: FIRST_MS,
            lookback_ms: LOOKBACK_MS,
        }
    }
}

/// Turns a growing recording into committed text, given a decoder. Everything except the mic,
/// the VAD and typing; the worker and the real-audio test both drive it.
///
/// The decode window is `ctx` (the last ~2 s of the speech before, kept across pauses so the
/// model knows how the sentence started) followed by the speech since `live_from`. Without that
/// context every pause looked like the end of a sentence: a full stop, a capital letter, and
/// names spoken across a pause split up.
#[derive(Debug, Default, Clone)]
pub struct Live {
    pub tuning: LiveTuning,
    /// Every committed word so far, single spaces between them. Only ever grows.
    pub text: String,
    /// Punctuation the last window ended with, held back until the next words show whether the
    /// sentence really ended there (a pause is often just a breath).
    pending_punct: String,
    /// Audio decoded before the live part as context.
    ctx: Vec<f32>,
    /// Where the live part of the window starts in the recording; None until speech is heard.
    live_from: Option<usize>,
    /// The recording before this index belongs to segments the VAD has closed.
    done_until: usize,
    seg: SegmentCommitter,
}

impl Live {
    pub fn done_until(&self) -> usize {
        self.done_until
    }

    /// Drops the held-back punctuation after the user typed, pressed Enter or moved to another
    /// window: the next spoken words start a new sentence and must not begin with a "." (T17).
    pub fn discard_pending_punct(&mut self) {
        self.pending_punct.clear();
    }

    /// Words being decoded that are not committed yet.
    pub fn preview(&self) -> String {
        self.seg.preview()
    }

    /// How long the decode window would be if it ended at `audio_len` (0 before speech).
    pub fn window_ms(&self, audio_len: usize) -> u32 {
        self.live_from.map_or(0, |from| {
            ((self.ctx.len() + audio_len.saturating_sub(from)) / SAMPLES_PER_MS) as u32
        })
    }

    /// The VAD hears speech; the recording is `audio_len` long.
    pub fn speech(&mut self, audio_len: usize) {
        if self.live_from.is_none() {
            let from = audio_len.saturating_sub(self.tuning.lookback_ms as usize * SAMPLES_PER_MS);
            self.live_from = Some(from.max(self.done_until));
        }
    }

    fn window(&self, audio: &[f32], from: usize, to: usize) -> Vec<f32> {
        let mut w = Vec::with_capacity(self.ctx.len() + to.saturating_sub(from));
        w.extend_from_slice(&self.ctx);
        w.extend_from_slice(&audio[from.min(to)..to]);
        w
    }

    /// Re-decode the window and commit the words that became stable. Returns true if the text or
    /// the preview changed.
    pub fn partial(
        &mut self,
        audio: &[f32],
        decode: impl FnOnce(&[f32]) -> (String, Vec<Word>),
    ) -> bool {
        let Some(from) = self.live_from else {
            return false;
        };
        if audio.len() <= from + TARGET_RATE as usize / 4 {
            return false;
        }
        let win = self.window(audio, from, audio.len());
        let (text, words) = decode(&win);
        // An opening breath or click decoded as lone punctuation (e.g. "." or ". ?") is not
        // speech; ignore it so it never seeds commit state or context.
        // An opening breath or click decoded as lone punctuation (e.g. "." or ". ?") is not
        // speech; ignore it so it never seeds commit state or context. This holds mid-session
        // too (T17): a breath between two sentences must not type " ." into the text.
        if !text.chars().any(char::is_alphanumeric) {
            return false;
        }
        let before = self.seg.preview();
        let window_ms = (win.len() / SAMPLES_PER_MS) as u32;
        let hold_ms = if self.ctx.is_empty() && window_ms < self.tuning.first_ms {
            u32::MAX / 2 // decode for the preview and the next comparison, type nothing yet
        } else {
            self.tuning.hold_ms
        };
        let (commit, cut) = self.seg.partial(&text, &words, window_ms, hold_ms);
        if let Some(cut_ms) = cut {
            let cut = cut_ms as usize * SAMPLES_PER_MS;
            if cut <= self.ctx.len() {
                self.ctx.drain(..cut);
            } else {
                self.live_from = Some(from + cut - self.ctx.len());
                self.ctx.clear();
            }
        }
        let changed = !commit.words.is_empty() || self.seg.preview() != before;
        self.apply(commit, false);
        changed
    }

    /// The VAD closed a segment (`start`, `len` in the recording): decode it once more with its
    /// context, commit the words not typed yet, and keep the end of it as context.
    pub fn segment_end(
        &mut self,
        audio: &[f32],
        start: usize,
        len: usize,
        decode: impl FnOnce(&[f32]) -> (String, Vec<Word>),
    ) {
        let range = segment_range(start, len, self.done_until, audio.len(), SEGMENT_PAD);
        let from = self
            .live_from
            .take()
            .unwrap_or(range.start)
            .max(self.done_until)
            .min(range.end);
        if from >= range.end {
            return;
        }
        let win = self.window(audio, from, range.end);
        let (text, words) = decode(&win);
        // A segment that decoded to lone punctuation (a breath, a click) is not speech. Skip it
        // even mid-session (T17), so a pause never types " ." into the text.
        if !text.chars().any(char::is_alphanumeric) {
            self.done_until = self.done_until.max(range.end);
            return;
        }
        let (commit, ctx_from) = self.seg.finish(&text, &words);
        self.apply(commit, true);
        self.ctx = ctx_from
            .map(|ms| win[(ms as usize * SAMPLES_PER_MS).min(win.len())..].to_vec())
            .unwrap_or_default();
        self.done_until = self.done_until.max(range.end);
    }

    /// Decode the window without committing anything (paste-on-stop, T21): the result is kept so
    /// that at stop only the words after it need a decode (`settle_for_stop`). Returns true if it
    /// decoded.
    pub fn speculate(
        &mut self,
        audio: &[f32],
        decode: impl FnOnce(&[f32]) -> (String, Vec<Word>),
    ) -> bool {
        let Some(from) = self.live_from else {
            return false;
        };
        let win = self.window(audio, from, audio.len());
        let (text, words) = decode(&win);
        if text.chars().any(char::is_alphanumeric) {
            self.seg
                .observe(&text, &words, (win.len() / SAMPLES_PER_MS) as u32);
        }
        true
    }

    /// At stop (T21), before the post-roll ends: commit the words of the last partial decode that
    /// end at least `settle_ms` before its end (`SegmentCommitter::settle`), then start the window
    /// `context_ms` before the first word left (`trim_for_stop`). Returns true if the window moved.
    pub fn settle_for_stop(&mut self, settle_ms: u32, context_ms: u32) -> bool {
        if self.live_from.is_none() {
            return false;
        }
        let commit = self.seg.settle(settle_ms);
        self.apply(commit, false);
        self.trim_for_stop(context_ms)
    }

    /// Before the final decode at stop (T21): start the window `context_ms` before the first word
    /// not committed yet, so the decode on the release → text path covers only that and a little
    /// context (decode time grows ~100 ms per second of window). Returns true if it moved.
    pub fn trim_for_stop(&mut self, context_ms: u32) -> bool {
        let Some(from) = self.live_from else {
            return false;
        };
        let Some(cut_ms) = self.seg.trim(context_ms) else {
            return false;
        };
        let cut = cut_ms as usize * SAMPLES_PER_MS;
        if cut <= self.ctx.len() {
            self.ctx.drain(..cut);
        } else {
            self.live_from = Some(from + cut - self.ctx.len());
            self.ctx.clear();
        }
        true
    }

    /// The recording is over: held-back punctuation goes in after all.
    pub fn end(&mut self) {
        let p = std::mem::take(&mut self.pending_punct);
        if !self.text.is_empty() {
            self.text.push_str(&p);
        }
    }

    fn apply(&mut self, commit: Commit, window_end: bool) {
        let Commit {
            mut suffix,
            mut words,
            before,
            before_prev,
        } = commit;
        // A decode of a breath or a click can be just "." – never type that as a word, at any
        // point in the session (T17). A lone "." would otherwise land as " ." mid-sentence.
        if suffix.is_empty() {
            words.retain(|w| w.chars().any(char::is_alphanumeric));
        }
        // Settle the held-back punctuation first, even when this decode adds no new words: the
        // decode still knows whether the last committed word ended a sentence ("left." vs "left").
        // Waiting for the next decode would judge an older mark against a newer spelling and put
        // a false full stop in the middle of a sentence (T17).
        let held = std::mem::take(&mut self.pending_punct);
        if !held.is_empty() && suffix.is_empty() {
            let p = match before.as_deref() {
                // The newest decode of the last committed word decides: it heard the words that
                // came after the pause. A period there is real; no period means the sentence went
                // on ("so my model is." → "so my model is FreeVoice").
                Some(b) => trailing_punct(b),
                // No overlap with this decode: fall back to the older view.
                None => before_prev.as_deref().map(trailing_punct).unwrap_or(""),
            };
            if !self.text.is_empty() {
                self.text.push_str(p);
            }
        }
        if suffix.is_empty() && words.is_empty() {
            return;
        }
        // A new sentence starts with a capital, whichever decode the full stop came from.
        if suffix.is_empty() && self.text.ends_with(['.', '?', '!']) {
            if let Some(first) = words.first_mut() {
                *first = capitalize(first);
            }
        }
        if window_end {
            let last = match words.last_mut() {
                Some(w) => w,
                None => &mut suffix,
            };
            let keep = last.len() - trailing_punct(last).len();
            self.pending_punct = last.split_off(keep);
        }
        self.text.push_str(&suffix);
        append_words(&mut self.text, &words);
    }
}

/// "wait" → "Wait".
fn capitalize(w: &str) -> String {
    let mut chars = w.chars();
    match chars.next() {
        Some(c) => c.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// Decode with the loaded engine; `rate` learns the decode time per second of window.
fn decode_with(
    engine: &Option<SherpaEngine>,
    hotwords: &[String],
    rate: &Cell<u32>,
    samples: &[f32],
) -> (String, Vec<Word>) {
    let Some(engine) = engine else {
        return Default::default();
    };
    let clip = AudioClip {
        samples,
        sample_rate: TARGET_RATE,
    };
    let ctx = EngineCtx {
        hotwords,
        prev_text: None,
    };
    match engine.transcribe(clip, &ctx) {
        Ok(t) => {
            tracing::debug!(ms = t.ms, secs = samples.len() as f32 / 16000.0, text = %t.text, "decoded");
            if samples.len() > TARGET_RATE as usize {
                rate.set(t.ms * 1000 / (samples.len() / SAMPLES_PER_MS) as u32);
            }
            (t.text, t.words)
        }
        Err(e) => {
            tracing::warn!("decode failed: {e:#}");
            Default::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn segment_range_pads_and_clamps() {
        // plain padding
        assert_eq!(segment_range(1000, 500, 0, 10_000, 100), 900..1600);
        // never re-decode audio before done_until
        assert_eq!(segment_range(1000, 500, 950, 10_000, 100), 950..1600);
        // clamp at the start and the end
        assert_eq!(segment_range(50, 500, 0, 520, 100), 0..520);
        // segment entirely before done_until → empty
        assert!(segment_range(100, 100, 5000, 10_000, 10).is_empty());
    }

    #[test]
    fn live_chunk_spacing() {
        // (pending, typed_before, trailing_space, expected)
        let cases = [
            ("Hello there", false, false, "Hello there"),
            ("Hello there.", false, true, "Hello there. "),
            (" how are", true, false, " how are"),
            (". How are you?", true, true, ". How are you? "),
            ("", true, true, " "),
            ("", false, true, ""),
            ("", true, false, ""),
            (" ", true, false, ""),
        ];
        for (text, before, trailing, want) in cases {
            assert_eq!(
                live_chunk(text, before, trailing),
                want,
                "{text:?} {before} {trailing}"
            );
        }
    }

    #[test]
    fn pipeline_keeps_chunk_spacing() {
        let ctx = crate::postprocess::PostCtx {
            dictionary: vec![("ChatGPT".into(), "ChatGPT".into())],
            ..Default::default()
        };
        let run = |t: &str| crate::postprocess::run_pipeline(t, &ctx);
        assert_eq!(run(" chat GPT is"), " ChatGPT is");
        // A stray leading period from a pause is dropped (T17).
        assert_eq!(run(". Then we"), "Then we");
        assert_eq!(run(" left"), " left");
        // numbers reach the formatter whole (see `without_open_number`)
        let fmt = crate::postprocess::run_pipeline(" opus five point five I", &Default::default());
        assert_eq!(fmt, " opus 5.5 I");
    }

    #[test]
    fn append_words_spaces() {
        let mut text = String::new();
        append_words(&mut text, &[]);
        assert_eq!(text, "");
        append_words(&mut text, &w(&["Hello", " there."]));
        assert_eq!(text, "Hello there.");
        append_words(&mut text, &w(&["", "How", "are"]));
        assert_eq!(text, "Hello there. How are");
    }

    fn w(words: &[&str]) -> Vec<String> {
        words.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn stable_new_words_table() {
        // (prev decode, newest decode, already committed, expected new words)
        let cases: &[(&str, &str, &[&str], &[&str])] = &[
            // identical decodes: all but the last word
            ("I think that", "I think that", &[], &["I", "think"]),
            // the newest decode grew: the common prefix, minus its own last word
            ("I think", "I think that we", &[], &["I", "think"]),
            // changed last word: held back anyway
            (
                "I went to the store",
                "I went to the stores",
                &[],
                &["I", "went", "to", "the"],
            ),
            // a changed word in the middle stops the prefix there
            (
                "I want to go home now",
                "I went to go home now",
                &[],
                &["I"],
            ),
            ("want to go home", "went to go home", &[], &[]),
            ("so I want to go", "so I went to go", &[], &["so", "I"]),
            // punctuation and case differences still agree; spelling comes from the newest
            (
                "hello world. how are",
                "Hello, world how are you",
                &[],
                &["Hello,", "world", "how", "are"],
            ),
            ("it's fine ok", "its fine, OK", &[], &["its", "fine,"]),
            // the newest decode is shorter than the previous one
            (
                "one two three four five",
                "one two three",
                &[],
                &["one", "two"],
            ),
            // part already committed: only the rest
            (
                "I think that we should",
                "I think that we should go",
                &["I", "think"],
                &["that", "we", "should"],
            ),
            // already committed beyond the stable prefix: nothing
            ("a b c d", "a b c", &["a", "b", "c", "d"], &[]),
            ("a b c d", "a b c d", &["a", "b", "c"], &[]),
            // a committed word decoded differently now: carry on after it, nothing taken back
            ("a b c d", "a b x d e", &["a", "b", "c"], &["d"]),
            // the newest decode gained a word at the front: no double typing
            (
                "so I think that we",
                "So, I think that we",
                &["I", "think"],
                &["that"],
            ),
            // empty inputs
            ("", "", &[], &[]),
            ("", "hello there", &[], &[]),
            ("hello there", "", &[], &[]),
            ("hello", "hello", &[], &[]),
        ];
        for (prev, newest, committed, want) in cases {
            let got = stable_new_words(prev, newest, &w(committed));
            assert_eq!(got.suffix, "", "{prev:?} → {newest:?}");
            assert_eq!(
                got.words,
                w(want),
                "{prev:?} → {newest:?} after {committed:?}"
            );
        }
    }

    #[test]
    fn stable_new_words_grown_word() {
        // (prev, newest, committed, expected suffix, expected words)
        type Case<'a> = (&'a str, &'a str, &'a [&'a str], &'a str, &'a [&'a str]);
        let cases: &[Case] = &[
            // typed "chat", both decodes now say "ChatGPT": type "GPT", then the agreed words
            (
                "I asked ChatGPT Astra",
                "I asked ChatGPT Astra is",
                &["I", "asked", "chat"],
                "GPT",
                &["Astra"],
            ),
            // only the newest says so: wait
            (
                "I asked chat GPT",
                "I asked ChatGPT Astra",
                &["I", "asked", "chat"],
                "",
                &[],
            ),
            // the grown word is the newest's last word: wait
            (
                "I asked ChatGPT",
                "I asked ChatGPT",
                &["I", "asked", "chat"],
                "",
                &[],
            ),
        ];
        for (prev, newest, committed, suffix, words) in cases {
            let got = stable_new_words(prev, newest, &w(committed));
            assert_eq!(
                (got.suffix.as_str(), got.words),
                (*suffix, w(words)),
                "{prev:?} → {newest:?}"
            );
        }
    }

    #[test]
    fn align_table() {
        // (committed, decode, expected cut, expected rest of a grown word)
        let cases: &[(&[&str], &str, usize, &str)] = &[
            (
                &["explain", "the", "trade"],
                "explain the trade-offs.",
                3,
                "-offs.",
            ),
            (&["asked", "chat"], "asked ChatGPT Astra", 2, "GPT"),
            (&["I", "want"], "I wanted to go", 2, "ed"),
            (&["I", "went"], "I want to go", 2, ""),
            (&["chat", "GPT."], "ChatGPT Astra", 1, ""),
            (&[], "a b", 0, ""),
            // numbers written as digits in one decode and as words in the next
            (
                &["I", "say", "it,", "opus", "5.5,", "I", "say"],
                "I say it, opus five point five, I say it, opus",
                9,
                "",
            ),
            (&["opus", "five", "point", "five"], "opus 5.5 I said", 2, ""),
            (&["version", "5"], "version 5.5 is", 2, ".5"),
            (&["it", "costs", "1.5"], "it costs 1.50 now", 3, "0"),
            (&["1", "2"], "1, 2, 3", 2, ""),
        ];
        for (committed, decode, j, rest) in cases {
            let words: Vec<&str> = decode.split_whitespace().collect();
            assert_eq!(
                align(&w(committed), &words),
                (*j, rest.to_string()),
                "{committed:?} in {decode:?}"
            );
        }
    }

    #[test]
    fn key_letters_spell_numbers() {
        let k = |w: &str| key_word(w).into_iter().collect::<String>();
        assert_eq!(k("5.5,"), "fivepointfive");
        assert_eq!(k("Opus"), "opus");
        assert_eq!(k("end."), "end");
        assert_eq!(k("3."), "three");
        assert_eq!(k("v2"), "vtwo");
        assert_eq!(after_letters("5.5,", 4), ".5,");
        assert_eq!(after_letters("5.5,", 13), ",");
        assert_eq!(after_letters("GPT.", 3), ".");
    }

    #[test]
    fn committed_end_aligns() {
        // (committed, new decode, expected cut)
        let cases: &[(&[&str], &str, usize)] = &[
            (&[], "a b c", 0),
            (&["a", "b"], "a b c", 2),
            (&["a", "b"], "", 0),
            (&["I", "think"], "So I think that", 3),
            (&["So", "I", "think"], "I think that is", 2),
            (&["I", "went"], "I want to go", 2),
            (&["a", "b", "c", "d"], "a b", 2),
            // merged and split words line up by letters
            (
                &["I", "asked", "chat", "GPT."],
                "I asked ChatGPT Astra is",
                3,
            ),
            (&["I", "asked", "ChatGPT"], "I asked chat GPT, Astra", 4),
        ];
        for (committed, decode, want) in cases {
            let words: Vec<&str> = decode.split_whitespace().collect();
            assert_eq!(
                committed_end(&w(committed), &words),
                *want,
                "{committed:?} in {decode:?}"
            );
        }
    }

    #[test]
    fn segment_committer_flow() {
        let part = |seg: &mut SegmentCommitter, t: &str| seg.partial(t, &[], 99_000, 0).0.words;
        let mut seg = SegmentCommitter::default();
        assert!(part(&mut seg, "Hello").is_empty());
        assert_eq!(seg.preview(), "Hello");
        assert_eq!(part(&mut seg, "Hello there how"), w(&["Hello"]));
        let (c, _) = seg.partial("Hello there, how are", &[], 0, 0);
        assert_eq!(c.words, w(&["there,", "how"]));
        assert_eq!(c.before.as_deref(), Some("Hello"));
        assert_eq!(seg.preview(), "are");
        // the final decode types only the rest, even if it disagrees with typed words; no word
        // times → no context kept
        let (c, ctx) = seg.finish("Hello there. How are you today?", &[]);
        assert_eq!(c.words, w(&["are", "you", "today?"]));
        assert_eq!(c.before.as_deref(), Some("How"));
        assert_eq!(ctx, None);
        assert_eq!(seg.preview(), "");
        assert_eq!(seg.finish("Next one.", &[]).0.words, w(&["Next", "one."]));
        // final decode shorter than what was typed: nothing more, nothing taken back
        let mut seg = SegmentCommitter::default();
        part(&mut seg, "a b c d e");
        part(&mut seg, "a b c d e");
        assert!(seg.finish("a b", &[]).0.words.is_empty());
    }

    #[test]
    fn segment_committer_keeps_context_after_pause() {
        let mut seg = SegmentCommitter::default();
        let ws = timed(&[
            ("I", 0, 200),
            ("asked", 300, 700),
            ("chat", 800, 1100),
            ("GPT.", 1200, 1600),
        ]);
        // all words are within 2 s of the end → the whole window is context
        let (c, ctx) = seg.finish("I asked chat GPT.", &ws);
        assert_eq!(c.words, w(&["I", "asked", "chat", "GPT."]));
        assert_eq!(ctx, Some(0));
        // next window = context + new speech; the context words are not typed again
        let part = |seg: &mut SegmentCommitter, t: &str| seg.partial(t, &[], 3000, 0).0;
        assert!(part(&mut seg, "I asked ChatGPT Astra is").words.is_empty());
        let c = part(&mut seg, "I asked ChatGPT Astra is great");
        assert_eq!(c.words, w(&["Astra", "is"]));
        assert_eq!(c.before.as_deref(), Some("ChatGPT"));
    }

    #[test]
    fn partial_payload_shape() {
        let json = serde_json::to_value(TranscriptPartial {
            final_text: "a".into(),
            partial_text: "b".into(),
        })
        .unwrap();
        assert_eq!(
            json,
            serde_json::json!({"final_text": "a", "partial_text": "b"})
        );
    }

    /// Words with times: (text, start_ms, end_ms).
    fn timed(words: &[(&str, u32, u32)]) -> Vec<Word> {
        words
            .iter()
            .map(|&(t, a, b)| Word {
                text: t.into(),
                start_ms: a,
                end_ms: b,
                confidence: None,
            })
            .collect()
    }

    #[test]
    fn reanchor_point_table() {
        let ws = timed(&[
            ("one", 200, 500),
            ("two", 600, 900),
            ("three", 1500, 1600),
            ("four", 1640, 2000),
            ("five", 2040, 2400),
            ("six", 2440, 3000),
            ("seven", 3100, 3600),
            ("eight", 3700, 4400),
            ("nine", 5500, 6000),
        ]);
        // (committed words, window ms, expected)
        type Case = (usize, u32, Option<(usize, u32)>);
        let cases: &[Case] = &[
            // short window: leave it
            (8, 5000, None),
            // too little committed: can't move
            (0, 6000, None),
            (1, 6000, None),
            // last committed "eight" ends at 4400 → context from ≤ 2400: "five" starts 2040, but
            // "three" (within 600 ms before it) has a pause before it → cut mid-pause
            (8, 6000, Some((2, 1200))),
            // all nine: context from ≤ 4000 → "eight" at 3700; pause before it (100 ms) is too
            // short, "seven" at 3100 has a 100 ms gap too → cut in the gap before "eight" anyway
            (9, 6000, Some((7, 3650))),
            // committed only up to "four": no word starts 2 s before its end → don't move
            (4, 6000, None),
            // the cut would be less than MIN_ADVANCE_MS into the window → don't move
            (6, 6000, None),
        ];
        for &(committed, window, want) in cases {
            assert_eq!(
                reanchor_point(&ws, committed, window),
                want,
                "{committed} {window}"
            );
        }
        let touching = timed(&[
            ("a", 0, 1000),
            ("b", 1000, 1500),
            ("c", 1500, 2000),
            ("d", 2000, 4000),
        ]);
        // words touching and no pause nearby: cut CUT_MARGIN_MS before the word
        assert_eq!(reanchor_point(&touching, 4, 6000), Some((3, 1940)));
    }

    #[test]
    fn segment_committer_moves_long_window() {
        let mut seg = SegmentCommitter::default();
        let text = "alpha bravo charlie delta echo fox";
        let ws = timed(&[
            ("alpha", 200, 500),
            ("bravo", 600, 900),
            ("charlie", 1300, 1600),
            ("delta", 2100, 2500),
            ("echo", 2600, 3500),
            ("fox", 4800, 5200),
        ]);
        let (c, cut) = seg.partial(text, &ws, 5500, 0);
        assert_eq!((c.words, cut), (vec![], None));
        // second agreeing decode commits alpha..echo and moves the window into the pause before "charlie"
        let (c, cut) = seg.partial(text, &ws, 5800, 0);
        assert_eq!(c.words, w(&["alpha", "bravo", "charlie", "delta", "echo"]));
        assert_eq!(cut, Some(1100));
        assert_eq!(seg.preview(), "fox");
        // the next decode starts at "charlie"; only the words after the context are new
        let (c, cut) = seg.partial("charlie delta echo fox golf hotel", &[], 3000, 0);
        assert_eq!((c.words, cut), (w(&["fox"]), None));
        // the final decode of the window types only the rest
        assert_eq!(
            seg.finish("Charlie, delta, echo, fox, golf, hotel.", &[])
                .0
                .words,
            w(&["golf,", "hotel."])
        );
    }

    fn five_words() -> Vec<Word> {
        timed(&[
            ("alpha", 200, 500),
            ("bravo", 600, 900),
            ("charlie", 1300, 1600),
            ("delta", 2100, 2500),
            ("echo", 2600, 2900),
        ])
    }

    /// T21: at stop, words that end at least `settle_ms` before the end of the last decode are
    /// committed, and the window then starts about `context_ms` before the first word left.
    #[test]
    fn settle_and_trim_at_stop() {
        let ws = five_words();
        let mut seg = SegmentCommitter::default();
        seg.partial("alpha bravo charlie", &ws[..3], 1800, 0);
        let (c, cut) = seg.partial("alpha bravo charlie delta echo", &ws, 3000, 0);
        assert_eq!((c.words, cut), (w(&["alpha", "bravo", "charlie"]), None));
        // delta ends 500 ms before the 3 s window ends, echo only 100 ms before
        assert_eq!(seg.settle(300).words, w(&["delta"]));
        assert_eq!(seg.preview(), "echo");
        // settling again finds nothing new
        assert_eq!(seg.settle(300), Commit::default());
        // 1 s of context before "echo": cut in the pause between bravo and charlie
        assert_eq!(seg.trim(1000), Some(1100));
        assert_eq!(seg.preview(), "echo");
        // the decode after the post-roll starts at "charlie" and only adds the rest
        let fin = seg.finish("Charlie delta echo fox.", &[]).0;
        assert_eq!(fin.words, w(&["echo", "fox."]));
    }

    #[test]
    fn settle_and_trim_need_timed_words() {
        let mut seg = SegmentCommitter::default();
        assert_eq!(seg.settle(300), Commit::default());
        assert_eq!(seg.trim(1000), None);
        // untimed decodes: nothing to settle or trim by
        seg.partial("alpha bravo charlie", &[], 1800, 0);
        seg.partial("alpha bravo charlie delta", &[], 3000, 0);
        assert_eq!(seg.settle(300), Commit::default());
        assert_eq!(seg.trim(1000), None);
        // fewer than 2 committed words: no trim
        let mut seg = SegmentCommitter::default();
        seg.observe("alpha bravo", &five_words()[..2], 1000);
        assert_eq!(seg.trim(200), None);
        // a trim under MIN_TRIM_MS is not worth it
        let mut seg = SegmentCommitter::default();
        seg.observe("alpha bravo charlie delta echo", &five_words(), 3000);
        seg.settle(300);
        assert_eq!(seg.trim(2600), None);
    }

    /// Paste-on-stop's speculative decode commits nothing until the stop settles it.
    #[test]
    fn observe_commits_nothing() {
        let mut seg = SegmentCommitter::default();
        seg.observe("alpha bravo charlie delta echo", &five_words(), 3000);
        assert_eq!(seg.preview(), "alpha bravo charlie delta echo");
        assert_eq!(
            seg.settle(300).words,
            w(&["alpha", "bravo", "charlie", "delta"])
        );
        assert_eq!(seg.preview(), "echo");
    }

    /// `Live::settle_for_stop` commits the settled words and shortens the window for the decode
    /// after the post-roll.
    #[test]
    fn live_settle_for_stop_shortens_window() {
        let mut live = Live::default();
        let audio = vec![0.0f32; 3 * TARGET_RATE as usize];
        live.speech(0);
        let decode = |_: &[f32]| ("alpha bravo charlie delta echo".to_string(), five_words());
        live.speculate(&audio, decode);
        assert_eq!(live.window_ms(audio.len()), 3000);
        assert!(live.settle_for_stop(300, 1000));
        assert_eq!(live.text, "alpha bravo charlie delta");
        assert_eq!(live.window_ms(audio.len()), 1900);
        // no speech yet: nothing to do
        assert!(!Live::default().settle_for_stop(300, 1000));
    }

    #[test]
    fn head_estimate_table() {
        for (window_ms, rate, want) in [
            (0, 100, 30),
            (1000, 100, 130),
            (2500, 100, 280),
            (2000, 50, 130),
        ] {
            assert_eq!(
                head_estimate_ms(window_ms, rate),
                want,
                "{window_ms} ms at {rate}"
            );
        }
    }

    /// The user's report: "I said Opus 5.5" said again and again came out with phrases typed
    /// twice ("I say it I say it say it …"). Decodes of a window that starts with context drop
    /// or garble those context words, and repeated phrases make letters line up a phrase off.
    #[test]
    fn repeated_phrases_are_typed_once() {
        // After a pause: the context "I said opus 5.5." is committed and ends at 1500 ms.
        let mut seg = SegmentCommitter::default();
        let ctx = timed(&[
            ("I", 100, 200),
            ("said", 200, 400),
            ("opus", 500, 800),
            ("5.5.", 900, 1500),
        ]);
        seg.finish("I said opus 5.5.", &ctx);
        // 1) the model drops the context: every word is new speech, none was typed yet
        let rep = timed(&[
            ("I", 2300, 2400),
            ("said", 2400, 2600),
            ("opus", 2700, 3000),
            ("5.5", 3100, 3600),
        ]);
        let mut typed = Vec::new();
        for _ in 0..2 {
            let (c, _) = seg.partial("I said opus 5.5", &rep, 4000, 0);
            typed.extend(c.words);
        }
        assert_eq!(typed, w(&["I", "said", "opus"]));
        // 2) the next decode has the context again, spelling the number as words
        let both = timed(&[
            ("I", 100, 200),
            ("said", 200, 400),
            ("opus", 500, 800),
            ("five", 900, 1100),
            ("point", 1100, 1300),
            ("five.", 1300, 1500),
            ("I", 2300, 2400),
            ("said", 2400, 2600),
            ("opus", 2700, 3000),
            ("five", 3100, 3300),
            ("point", 3300, 3500),
            ("five", 3500, 3600),
            ("I", 4300, 4400),
        ]);
        let text = "I said opus five point five. I said opus five point five I";
        let mut typed = Vec::new();
        for _ in 0..2 {
            let (c, _) = seg.partial(text, &both, 4600, 0);
            typed.extend(c.words);
        }
        assert_eq!(typed, w(&["five", "point", "five"]));
        // 3) a decode that drops the context and garbles the start: time keeps the place
        let garbled = timed(&[
            ("Point", 1100, 1300),
            ("five.", 1300, 1500),
            ("I", 2300, 2400),
            ("said", 2400, 2600),
            ("opus", 2700, 3000),
            ("five", 3100, 3300),
            ("point", 3300, 3500),
            ("five", 3500, 3600),
            ("I", 4300, 4400),
            ("said", 4400, 4600),
            ("opus", 4700, 4900),
        ]);
        let text = "Point five. I said opus five point five I said opus";
        let mut typed = Vec::new();
        for _ in 0..2 {
            let (c, _) = seg.partial(text, &garbled, 5000, 0);
            typed.extend(c.words);
        }
        assert_eq!(typed, w(&["I", "said"]));
    }

    #[test]
    fn numbers_commit_once_a_word_follows() {
        let mut seg = SegmentCommitter::default();
        // (decode, words committed by it)
        let steps: &[(&str, &[&str])] = &[
            ("I said opus five point", &[]),
            ("I said opus five point five", &["I", "said", "opus"]),
            // the newest decode has a word after the number: the number is complete
            ("I said opus five point five I", &["five", "point", "five"]),
            ("I said opus five point five I said", &["I"]),
        ];
        for (decode, want) in steps {
            let (c, _) = seg.partial(decode, &[], 0, 0);
            assert_eq!(c.words, w(want), "{decode}");
        }
        assert!(is_number_word("5.5,"));
        assert!(is_number_word("Twenty"));
        assert!(!is_number_word("Opus"));
        // a number ending a sentence is closed by its full stop
        let mut seg = SegmentCommitter::default();
        seg.partial("it costs 5.", &[], 0, 0);
        let (c, _) = seg.partial("it costs 5. Then", &[], 0, 0);
        assert_eq!(c.words, w(&["it", "costs", "5."]));
    }

    /// A scripted decoder: returns `text` with evenly spaced word times over the window.
    fn fake(text: &str) -> impl FnOnce(&[f32]) -> (String, Vec<Word>) + '_ {
        move |win: &[f32]| {
            let n = text.split_whitespace().count().max(1) as u32;
            let ms = (win.len() / SAMPLES_PER_MS) as u32;
            let words = text
                .split_whitespace()
                .enumerate()
                .map(|(i, t)| Word {
                    text: t.into(),
                    start_ms: ms * i as u32 / n,
                    end_ms: ms * (i as u32 + 1) / n - 20,
                    confidence: None,
                })
                .collect();
            (text.to_string(), words)
        }
    }

    #[test]
    fn live_never_types_lone_punctuation() {
        let sec = TARGET_RATE as usize;
        let audio = vec![0.0f32; sec * 6];
        let mut live = Live::default();
        // a click decoded as "." on its own, then real words
        live.segment_end(&audio[..sec * 2], sec / 2, sec, fake("."));
        assert_eq!(live.text, "");
        live.segment_end(&audio[..sec * 4], sec * 2, sec, fake("Chat GPT Astra."));
        assert_eq!(live.text, "Chat GPT Astra");
        live.end();
        assert_eq!(live.text, "Chat GPT Astra.");
        // nothing but punctuation in the whole recording: nothing at all
        let mut live = Live::default();
        live.segment_end(&audio[..sec * 2], sec / 2, sec, fake(". ?"));
        live.end();
        assert_eq!(live.text, "");
    }

    #[test]
    fn live_holds_back_punctuation_at_pauses() {
        // Like `fake`, but places the first `ctx_words` words inside the leading `ctx_ms` context
        // audio (just as a real decoder does) so time-checked alignment matches where the previous
        // segment ended.
        fn fake_ctx(
            text: &str,
            ctx_words: usize,
            ctx_ms: u32,
        ) -> impl FnOnce(&[f32]) -> (String, Vec<Word>) + '_ {
            move |win: &[f32]| {
                let ws: Vec<&str> = text.split_whitespace().collect();
                let ms = (win.len() / SAMPLES_PER_MS) as u32;
                let rest = ws.len().saturating_sub(ctx_words).max(1) as u32;
                let rest_ms = ms.saturating_sub(ctx_ms);
                let words = ws
                    .into_iter()
                    .enumerate()
                    .map(|(i, t)| {
                        let (start_ms, end_ms) = if i < ctx_words && ctx_words > 0 {
                            let c = ctx_words as u32;
                            (
                                ctx_ms * i as u32 / c,
                                (ctx_ms * (i as u32 + 1) / c).saturating_sub(20),
                            )
                        } else {
                            let j = (i - ctx_words) as u32;
                            (
                                ctx_ms + rest_ms * j / rest,
                                (ctx_ms + rest_ms * (j + 1) / rest).saturating_sub(20),
                            )
                        };
                        Word {
                            text: t.into(),
                            start_ms,
                            end_ms,
                            confidence: None,
                        }
                    })
                    .collect();
                (text.to_string(), words)
            }
        }

        let sec = TARGET_RATE as usize;
        let audio = vec![0.0f32; sec * 10];
        let mut live = Live {
            tuning: LiveTuning {
                hold_ms: 0,
                first_ms: 0,
                lookback_ms: 850,
            },
            ..Live::default()
        };
        live.speech(sec);
        assert!(live.partial(&audio[..sec * 2], fake("I asked chat")));
        live.partial(&audio[..sec * 2 + 4000], fake("I asked chat GPT"));
        assert_eq!(live.text, "I asked chat");
        // a short pause: the VAD closes the segment, the decode ends with a full stop
        live.segment_end(
            &audio[..sec * 3],
            sec,
            sec + 4000,
            fake("I asked chat GPT."),
        );
        assert_eq!(live.text, "I asked chat GPT");
        // the sentence goes on: decoded with context, there is no full stop after all
        live.speech(sec * 4);
        let ctx_ms = (live.ctx.len() / SAMPLES_PER_MS) as u32;
        live.partial(
            &audio[..sec * 4],
            fake_ctx("I asked ChatGPT Astra is", 3, ctx_ms),
        );
        live.partial(
            &audio[..sec * 4 + 4000],
            fake_ctx("I asked ChatGPT Astra is great", 3, ctx_ms),
        );
        assert_eq!(live.text, "I asked chat GPT Astra is");
        live.segment_end(
            &audio[..sec * 5],
            sec * 3,
            sec + 4000,
            fake_ctx("I asked ChatGPT Astra is great.", 3, ctx_ms),
        );
        assert_eq!(live.text, "I asked chat GPT Astra is great");
        // a new sentence after a pause: the full stop is kept
        live.speech(sec * 6);
        let ctx_ms = (live.ctx.len() / SAMPLES_PER_MS) as u32;
        live.partial(
            &audio[..sec * 7],
            fake_ctx("Astra is great. Then we", 3, ctx_ms),
        );
        live.partial(
            &audio[..sec * 7 + 4000],
            fake_ctx("Astra is great. Then we left", 3, ctx_ms),
        );
        assert_eq!(live.text, "I asked chat GPT Astra is great. Then we");
        // the decodes disagree about the full stop after "left": it stays, and the next word
        // gets a capital
        live.segment_end(
            &audio[..sec * 8],
            sec * 6,
            sec + 4000,
            fake_ctx("Astra is great. Then we left.", 3, ctx_ms),
        );
        live.speech(sec * 9);
        let ctx_ms = (live.ctx.len() / SAMPLES_PER_MS) as u32;
        live.partial(
            &audio[..sec * 9],
            fake_ctx("Then we left. Wait for", 3, ctx_ms),
        );
        live.partial(
            &audio[..sec * 9 + 4000],
            fake_ctx("then we left wait for my", 3, ctx_ms),
        );
        assert_eq!(
            live.text,
            "I asked chat GPT Astra is great. Then we left. Wait for"
        );
        // stop: the rest, then the last held-back punctuation goes in
        let done_ms = live.seg.committed_ms.unwrap_or(ctx_ms);
        live.segment_end(
            &audio[..sec * 10],
            sec * 8,
            sec + 4000,
            fake_ctx("left. Wait for my approval?", 3, done_ms),
        );
        assert_eq!(
            live.text,
            "I asked chat GPT Astra is great. Then we left. Wait for my approval"
        );
        live.end();
        assert_eq!(
            live.text,
            "I asked chat GPT Astra is great. Then we left. Wait for my approval?"
        );
    }

    fn read_wav(name: &str) -> Vec<f32> {
        let wav = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .and_then(|p| p.parent())
            .unwrap()
            .join("bench")
            .join("recordings")
            .join(name);
        read_wav_path(&wav)
    }

    fn read_wav_path(wav: &std::path::Path) -> Vec<f32> {
        let bytes = std::fs::read(wav).unwrap();
        let pos = bytes.windows(4).position(|w| w == b"data").unwrap() + 8;
        bytes[pos..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|b| i16::from_le_bytes(*b) as f32 / 32768.0)
            .collect()
    }

    /// Runs `Live` on a recording in 30 ms chunks, like the worker (partials every
    /// `PARTIAL_EVERY` of audio while the VAD hears speech). Prints the timeline of typed text
    /// and the decode times; returns the full text.
    struct SimOut {
        text: String,
        /// Seconds from a word's first appearance in a partial to it being typed (Live only).
        lags: Vec<f32>,
        /// Decode time of the segments still open when the recording ended: the decode part of
        /// release → text.
        stop_ms: u32,
    }

    /// One stop-path setup for `simulate_release` (T21).
    #[derive(Debug, Clone, Copy)]
    struct StopOpts {
        /// Live (partials every `PARTIAL_EVERY`), else paste-on-stop.
        live: bool,
        /// Wall time from the release until the stop decode may start.
        post_roll_ms: u32,
        /// Delay from the mic to the worker (WASAPI buffer + resampler chunk): assumed, not
        /// measured in the app.
        lag_ms: u32,
        /// Trim the window to this much context before the final decode (`Live::trim_for_stop`).
        stop_ctx_ms: Option<u32>,
        /// With `stop_ctx_ms`: first commit the last partial's words this far before its end
        /// (`Live::settle_for_stop`).
        settle_ms: Option<u32>,
        /// v0.1.3: the post-roll sleep starts only once the decode in progress has finished.
        legacy: bool,
        /// The Stop does not wait for the partial decode in progress (it is dropped).
        no_wait: bool,
        /// Paste-on-stop: partial decodes once the window is this long (`PASTE_WINDOW_MS`).
        paste_window_ms: u32,
        /// Paste-on-stop: a decode that commits nothing each time this much audio was added
        /// (window at least 2.5 s); 0 = off.
        spec_every_ms: u32,
        /// Decode once more during the post-roll when the trimmed window fits in it.
        head: bool,
        /// Adaptive post-roll (T21): use `POST_ROLL_SHORT` when the last speech was ≥ 200 ms
        /// before the release (the user finished speaking before releasing).
        adaptive: bool,
    }

    struct RelOut {
        text: String,
        /// First seen → typed, seconds, with decodes taking their real time (Live only).
        lags: Vec<f32>,
        /// How long the Stop waited for the decode that was running at the release.
        wait_ms: u32,
        /// Decode time on the stop path.
        stop_ms: u32,
        /// Release → final text ready (before post-processing and the insert).
        r2t_ms: u32,
    }

    /// The worker in wall-clock terms (T21), for release → text. Time is counted in samples of
    /// "worker time" u = wall − lag: at u the worker can read the recording up to u. Decodes take
    /// their measured time and the worker does one thing at a time, as in the app: partials start
    /// `PARTIAL_EVERY` apart but never while a decode runs, and the Stop waits for the decode in
    /// progress. The user lets go while the mic records `len − 300 ms` (record.py keeps 300 ms
    /// after Enter), so the clip holds the real audio after the release.
    fn simulate_release(
        engine: &SherpaEngine,
        vad: &Segmenter,
        audio: &[f32],
        o: StopOpts,
        hotwords: &[String],
    ) -> RelOut {
        use std::cell::Cell;
        let ms = |m: u32| m as usize * SAMPLES_PER_MS;
        let to_ms = |s: usize| (s / SAMPLES_PER_MS) as u32;
        let every = ms(PARTIAL_EVERY.as_millis() as u32);
        let release = audio.len().saturating_sub(ms(300 + o.lag_ms));
        let spent = Cell::new(0u32);
        // decode ms per second of window, from the last decode over 1 s
        let rate = Cell::new(100u32);
        let decode = |samples: &[f32]| {
            let t = engine
                .transcribe(
                    AudioClip {
                        samples,
                        sample_rate: TARGET_RATE,
                    },
                    &EngineCtx {
                        hotwords,
                        prev_text: None,
                    },
                )
                .unwrap();
            spent.set(spent.get() + t.ms);
            if samples.len() > TARGET_RATE as usize {
                rate.set(t.ms * 1000 / (samples.len() / SAMPLES_PER_MS) as u32);
            }
            (t.text, t.words)
        };
        let mode = if o.live {
            DeliveryMode::Live
        } else {
            DeliveryMode::PasteOnStop
        };
        vad.reset();
        let mut live = Live::default();
        let (mut pos, mut free_at, mut last_partial) = (0usize, 0usize, 0usize);
        // Last sample index where the VAD detected speech (for adaptive post-roll).
        let mut last_speech_at: usize = 0;
        // Live before the last partial, to drop a partial still running at the release.
        let mut snapshot: Option<Live> = None;
        let mut first_seen: Vec<f32> = Vec::new();
        let mut lags = Vec::new();
        let words_in = |t: &str| t.split_whitespace().count();
        while pos < release {
            let end = (pos + 480).min(release);
            vad.accept(&audio[pos..end]);
            if vad.speaking() {
                last_speech_at = end;
            }
            pos = end;
            if pos < free_at {
                continue;
            }
            spent.set(0);
            for sg in vad.pop_finished() {
                live.segment_end(&audio[..pos], sg.start, sg.samples.len(), decode);
            }
            if spent.get() > 0 {
                free_at = pos + ms(spent.get());
                snapshot = None;
                continue;
            }
            if !vad.speaking() {
                continue;
            }
            live.speech(pos);
            let wants = mode == DeliveryMode::Live || live.window_ms(pos) >= o.paste_window_ms;
            if !wants
                && o.spec_every_ms > 0
                && live.window_ms(pos) >= 2500
                && pos - last_partial >= ms(o.spec_every_ms)
            {
                last_partial = pos;
                live.speculate(&audio[..pos], decode);
                free_at = pos + ms(spent.get());
                snapshot = None;
                continue;
            }
            if !(wants && pos - last_partial >= every) {
                continue;
            }
            last_partial = pos;
            let (before, n_before) = (live.text.len(), words_in(&live.text));
            snapshot = Some(live.clone());
            let changed = live.partial(&audio[..pos], decode);
            free_at = pos + ms(spent.get());
            if !changed || !o.live {
                continue;
            }
            let now = pos as f32 / TARGET_RATE as f32;
            let seen = words_in(&live.text) + words_in(&live.preview());
            while first_seen.len() < seen {
                first_seen.push(now);
            }
            if live.text.len() > before {
                let typed_at = free_at as f32 / TARGET_RATE as f32;
                for k in n_before..words_in(&live.text) {
                    lags.push(typed_at - first_seen.get(k).copied().unwrap_or(now));
                }
            }
        }
        let mut wait_ms = to_ms(free_at.saturating_sub(release));
        if o.no_wait && free_at > release {
            if let Some(before) = snapshot.take() {
                live = before;
                free_at = release;
                wait_ms = 0;
            }
        }
        // Adaptive post-roll (T21): if the user finished speaking ≥ 200 ms before releasing,
        // the short post-roll is enough (just mic buffer delay).
        let eff_post_roll = if o.adaptive
            && release.saturating_sub(last_speech_at) >= ms(SILENCE_FOR_SHORT.as_millis() as u32)
        {
            ms(POST_ROLL_SHORT.as_millis() as u32)
        } else {
            ms(o.post_roll_ms)
        };
        if o.head && !o.legacy {
            if let (Some(c), Some(st)) = (o.stop_ctx_ms, o.settle_ms) {
                let now = free_at.max(release);
                live.settle_for_stop(st, c);
                let est = head_estimate_ms(live.window_ms(now), rate.get());
                if now + ms(est) <= release + eff_post_roll && now <= audio.len() {
                    vad.accept(&audio[pos..now]);
                    pos = now;
                    spent.set(0);
                    live.partial(&audio[..now], decode);
                    free_at = now + ms(spent.get());
                }
            }
        }
        // The post-roll may run past the end of the clip: that audio is taken as silence.
        let start_at = if o.legacy {
            free_at.max(release) + eff_post_roll
        } else {
            free_at.max(release + eff_post_roll)
        };
        let start = start_at.min(audio.len());
        vad.accept(&audio[pos..start]);
        vad.flush();
        match (o.stop_ctx_ms, o.settle_ms) {
            (Some(c), Some(st)) => {
                live.settle_for_stop(st, c);
            }
            (Some(c), None) => {
                live.trim_for_stop(c);
            }
            _ => {}
        }
        spent.set(0);
        for sg in vad.pop_finished() {
            live.segment_end(&audio[..start], sg.start, sg.samples.len(), decode);
        }
        let done = live.done_until();
        let rest = start.saturating_sub(done);
        if live.text.is_empty() && rest > ms(250) && rest <= ms(3000) {
            live.segment_end(&audio[..start], done, rest, decode);
        }
        live.end();
        let stop_ms = spent.get();
        RelOut {
            text: live.text,
            lags,
            wait_ms,
            stop_ms,
            r2t_ms: to_ms(start_at - release) + stop_ms,
        }
    }

    /// T21 release → text on the bench: FV_STOP="live:250:-:-:legacy,live:250:1000:300:-" lists
    /// setups as mode:post_roll_ms:stop_context_ms:settle_ms:flags ("-" = none; flags "legacy" =
    /// v0.1.3 post-roll after the running decode, "nowait" = drop the running partial). FV_STEP=5 every 5th clip,
    /// FV_LAG=40 the assumed capture delay. Decodes like the app with the default settings
    /// (built-in hotwords, beam 2 live / 4 paste).
    /// FV_STEP=5 cargo test --release --lib release_latency_on_bench -- --ignored --nocapture
    #[test]
    #[ignore = "needs the downloaded model and bench recordings"]
    fn release_latency_on_bench() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .and_then(|p| p.parent())
            .unwrap()
            .join("bench")
            .join("recordings");
        let env_num = |k: &str, d: usize| {
            std::env::var(k)
                .ok()
                .and_then(|s| s.parse().ok())
                .unwrap_or(d)
        };
        let (step, lag) = (env_num("FV_STEP", 1), env_num("FV_LAG", 40) as u32);
        let setups: Vec<StopOpts> = std::env::var("FV_STOP")
            .unwrap_or_else(|_| {
                "live:200:1500:300:head+adapt,paste:200:1500:300:head+adapt+spec500:6000".into()
            })
            .split(',')
            .map(|s| {
                let v: Vec<&str> = s.trim().split(':').collect();
                StopOpts {
                    live: v[0] == "live",
                    post_roll_ms: v[1].parse().unwrap(),
                    lag_ms: lag,
                    stop_ctx_ms: v.get(2).and_then(|x| x.parse().ok()),
                    settle_ms: v.get(3).and_then(|x| x.parse().ok()),
                    legacy: v.get(4).is_some_and(|f| f.contains("legacy")),
                    no_wait: v.get(4).is_some_and(|f| f.contains("nowait")),
                    paste_window_ms: v
                        .get(5)
                        .and_then(|x| x.parse().ok())
                        .unwrap_or(PASTE_WINDOW_MS),
                    spec_every_ms: v
                        .get(4)
                        .and_then(|f| f.split('+').find_map(|x| x.strip_prefix("spec")))
                        .and_then(|x| x.parse().ok())
                        .unwrap_or(0),
                    head: v.get(4).is_some_and(|f| f.contains("head")),
                    adaptive: v.get(4).is_some_and(|f| f.contains("adapt")),
                }
            })
            .collect();
        let mut names: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .filter_map(|e| e.ok()?.file_name().into_string().ok())
            .filter(|n| n.ends_with(".wav"))
            .collect();
        names.sort();
        let settings = crate::settings::Settings::default();
        let hotwords = settings.hotwords();
        let post = settings.post_ctx();
        let threads = env_num("FV_THREADS", 4) as u32;
        let load = |mode: DeliveryMode| {
            let mut e = SherpaEngine::with_options(
                models::DEFAULT_MODEL_ID,
                models::model_dir(models::DEFAULT_MODEL_ID).unwrap(),
                threads,
                decode_options(beam_width(mode, true)),
            );
            e.load().unwrap();
            e
        };
        let live_engine = load(DeliveryMode::Live);
        let paste_engine = load(DeliveryMode::PasteOnStop);
        let vad = Segmenter::new(&models::vad_path().unwrap()).unwrap();
        // per setup: raw errors, post errors, words, lags, waits, stop decodes, r2t
        type Acc = (usize, usize, usize, Vec<f32>, Vec<u32>, Vec<u32>, Vec<u32>);
        let mut acc: Vec<Acc> = vec![Default::default(); setups.len()];
        for name in names.iter().step_by(step) {
            let Ok(reference) = std::fs::read_to_string(dir.join(name.replace(".wav", ".txt")))
            else {
                continue;
            };
            let audio = read_wav(name);
            for (o, a) in setups.iter().zip(acc.iter_mut()) {
                let engine = if o.live { &live_engine } else { &paste_engine };
                let r = simulate_release(engine, &vad, &audio, *o, &hotwords);
                let (e, n) = wer(&reference, &r.text);
                a.0 += e;
                a.1 += wer(&reference, &paste_text(&r.text, post.clone(), false)).0;
                a.2 += n;
                a.3.extend(r.lags);
                a.4.push(r.wait_ms);
                a.5.push(r.stop_ms);
                a.6.push(r.r2t_ms);
                if std::env::var("FV_VERBOSE").is_ok() {
                    println!(
                        "{name} {o:?}: wait {} stop {} r2t {} | {}",
                        r.wait_ms, r.stop_ms, r.r2t_ms, r.text
                    );
                }
            }
        }
        fn q<T: Copy + Default + PartialOrd>(v: &mut [T], p: usize) -> T {
            v.sort_by(|a, b| a.partial_cmp(b).unwrap());
            v.get(v.len() * p / 100).copied().unwrap_or_default()
        }
        for (o, a) in setups.iter().zip(acc.iter_mut()) {
            println!(
                "{} post-roll {} ms, context {:?} settle {:?} legacy {} nowait {} paste window {} spec {} head {} adaptive {}: raw WER {:.2}%, post WER {:.2}% ({} words) | \
                 release→decoded median {} p90 {} ms | wait median {} p90 {} | stop decode median {} \
                 p90 {} | lag median {:.2} s p90 {:.2} s",
                if o.live { "live" } else { "paste" },
                o.post_roll_ms,
                o.stop_ctx_ms,
                o.settle_ms,
                o.legacy,
                o.no_wait,
                o.paste_window_ms,
                o.spec_every_ms,
                o.head,
                o.adaptive,
                100.0 * a.0 as f32 / a.2 as f32,
                100.0 * a.1 as f32 / a.2 as f32,
                a.2,
                q(&mut a.6, 50),
                q(&mut a.6, 90),
                q(&mut a.4, 50),
                q(&mut a.4, 90),
                q(&mut a.5, 50),
                q(&mut a.5, 90),
                q(&mut a.3, 50),
                q(&mut a.3, 90),
            );
        }
    }

    /// FV_HOTWORDS="Opus,ChatGPT": decode with these hotwords (the engine must use beam search).
    fn env_hotwords() -> Vec<String> {
        std::env::var("FV_HOTWORDS")
            .map(|h| h.split(',').map(|w| w.trim().to_string()).collect())
            .unwrap_or_default()
    }

    /// `partials`: false simulates paste-on-stop (decode only when the VAD closes a segment).
    fn simulate_live(
        engine: &SherpaEngine,
        vad: &Segmenter,
        audio: &[f32],
        tuning: LiveTuning,
        verbose: bool,
        partials: bool,
        hotwords: &[String],
    ) -> SimOut {
        use std::cell::RefCell;
        let rate = TARGET_RATE as f32;
        let every = (PARTIAL_EVERY.as_millis() as usize * TARGET_RATE as usize) / 1000;
        // (decode ms, window seconds), and whether word times matched the text
        let last = RefCell::new((0u32, 0f32));
        let mut stop_ms = 0u32;
        let decode = |samples: &[f32]| {
            let t = engine
                .transcribe(
                    AudioClip {
                        samples,
                        sample_rate: TARGET_RATE,
                    },
                    &EngineCtx {
                        hotwords,
                        prev_text: None,
                    },
                )
                .unwrap();
            *last.borrow_mut() = (t.ms, samples.len() as f32 / rate);
            if std::env::var("FV_TRACE").is_ok() {
                println!(
                    "      decode {:.1}s: {}",
                    samples.len() as f32 / rate,
                    t.text
                );
            }
            (t.text, t.words)
        };
        vad.reset();
        let mut live = Live {
            tuning,
            ..Live::default()
        };
        let (mut partial_ms, mut final_ms) = (Vec::new(), Vec::new());
        // When each word (by index in the whole text) first showed up in a partial.
        let mut first_seen: Vec<f32> = Vec::new();
        let mut lags = Vec::new();
        let (mut live_words, mut end_words) = (0usize, 0usize);
        let (mut pos, mut last_partial, mut finished) = (0usize, 0usize, false);
        let words_in = |t: &str| t.split_whitespace().count();
        while !finished {
            let end = (pos + 480).min(audio.len());
            vad.accept(&audio[pos..end]);
            pos = end;
            if pos == audio.len() {
                vad.flush();
                finished = true;
            }
            let now = pos as f32 / rate;
            for sg in vad.pop_finished() {
                if std::env::var("FV_LAG").is_ok() {
                    println!(
                        "VADLAG segment starts {:.2}s, window started {:.2}s",
                        sg.start as f32 / rate,
                        live.live_from.map_or(-1.0, |f| f as f32 / rate)
                    );
                }
                let before = live.text.len();
                live.segment_end(&audio[..pos], sg.start, sg.samples.len(), decode);
                let (ms, win) = *last.borrow();
                final_ms.push(ms);
                if finished {
                    stop_ms += ms;
                }
                let added = live.text[before..].to_string();
                end_words += words_in(&added);
                if verbose {
                    println!(
                        "  {:6.2}s  pause ({win:.1} s, {ms} ms) +{added:?}",
                        now + ms as f32 / 1000.0
                    );
                }
            }
            if !finished && vad.speaking() {
                live.speech(pos);
                let mode = if partials {
                    DeliveryMode::Live
                } else {
                    DeliveryMode::PasteOnStop
                };
                if wants_partial(mode, live.window_ms(pos)) && pos - last_partial >= every {
                    last_partial = pos;
                    let before = live.text.len();
                    let n_before = words_in(&live.text);
                    *last.borrow_mut() = (0, 0.0);
                    let changed = live.partial(&audio[..pos], decode);
                    let (ms, win) = *last.borrow();
                    if win > 0.0 {
                        partial_ms.push((ms, win));
                    }
                    if !changed {
                        continue;
                    }
                    let seen = words_in(&live.text) + words_in(&live.preview());
                    while first_seen.len() < seen {
                        first_seen.push(now);
                    }
                    let added = live.text[before..].to_string();
                    if !added.is_empty() {
                        let typed_at = now + ms as f32 / 1000.0;
                        for k in n_before..words_in(&live.text) {
                            lags.push(typed_at - first_seen.get(k).copied().unwrap_or(now));
                        }
                        live_words += words_in(&added);
                        if verbose {
                            println!("  {typed_at:6.2}s  live ({win:.1} s, {ms} ms) +{added:?}");
                        }
                    }
                }
            }
        }
        live.end();
        let stats = |mut v: Vec<f32>| {
            v.sort_by(f32::total_cmp);
            if v.is_empty() {
                return (0.0, 0.0);
            }
            (v[v.len() / 2], v[(v.len() * 9) / 10])
        };
        let all_lags = lags.clone();
        let (lag_med, lag_p90) = stats(lags);
        let (pm_med, pm_p90) = stats(partial_ms.iter().map(|(ms, _)| *ms as f32).collect());
        let worst = partial_ms
            .iter()
            .max_by_key(|(ms, _)| *ms)
            .copied()
            .unwrap_or_default();
        if !verbose {
            return SimOut {
                text: live.text,
                lags: all_lags,
                stop_ms,
            };
        }
        println!(
            "  audio {:.1} s | words typed live {live_words}, at pauses {end_words} | \
             partial decode median {pm_med} ms, p90 {pm_p90} ms, worst {} ms on {:.1} s | \
             pause decodes {final_ms:?} ms (at stop {stop_ms} ms) | first seen → typed: median \
             {lag_med:.2} s, p90 {lag_p90:.2} s",
            audio.len() as f32 / rate,
            worst.0,
            worst.1,
        );
        SimOut {
            text: live.text,
            lags: all_lags,
            stop_ms,
        }
    }

    /// Real model + VAD on bench recordings, fed in 30 ms chunks like the live worker.
    /// Needs the installed models: cargo test real_audio -- --ignored --nocapture
    #[test]
    #[ignore]
    fn real_audio_through_vad_and_engine() {
        let mut engine = SherpaEngine::new(
            models::DEFAULT_MODEL_ID,
            models::model_dir(models::DEFAULT_MODEL_ID).unwrap(),
            4,
        );
        engine.load().unwrap();
        let vad = Segmenter::new(&models::vad_path().unwrap()).unwrap();
        for name in [
            "tech_terms_001.wav",
            "ai_prompts_056.wav",
            "ai_prompts_060.wav",
            "everyday_016.wav",
        ] {
            println!("{name}:");
            let audio = read_wav(name);
            let text = simulate_live(
                &engine,
                &vad,
                &audio,
                LiveTuning::default(),
                true,
                true,
                &[],
            )
            .text;
            println!("  text: {text}");
            let paste = simulate_live(
                &engine,
                &vad,
                &audio,
                LiveTuning::default(),
                false,
                false,
                &[],
            );
            println!(
                "  paste-on-stop ({} ms at stop): {}",
                paste.stop_ms, paste.text
            );
            assert!(!paste.text.is_empty());
            if name == "tech_terms_001.wav" {
                assert!(
                    text.to_lowercase().contains("review the architecture"),
                    "{text}"
                );
            }
        }
    }

    /// `FV_WAV=a.wav;b.wav [FV_HOTWORDS=Opus,…] cargo test --release --lib live_on_wav -- --ignored
    /// --nocapture`: live text and whole-clip text for any 16 kHz mono recordings.
    #[test]
    #[ignore = "needs the downloaded model and FV_WAV"]
    fn live_on_wav() {
        let hot = std::env::var("FV_HOTWORDS").is_ok();
        let mut engine = SherpaEngine::with_options(
            models::DEFAULT_MODEL_ID,
            models::model_dir(models::DEFAULT_MODEL_ID).unwrap(),
            4,
            DecodeOptions::for_hotwords(hot),
        );
        engine.load().unwrap();
        let vad = Segmenter::new(&models::vad_path().unwrap()).unwrap();
        for path in std::env::var("FV_WAV").unwrap().split(';') {
            let audio = read_wav_path(std::path::Path::new(path));
            let verbose = std::env::var("FV_VERBOSE").is_ok();
            let hotwords = env_hotwords();
            let text = simulate_live(
                &engine,
                &vad,
                &audio,
                LiveTuning::default(),
                verbose,
                true,
                &hotwords,
            )
            .text;
            let clip = AudioClip {
                samples: &audio,
                sample_rate: TARGET_RATE,
            };
            let ctx = EngineCtx {
                hotwords: &hotwords,
                prev_text: None,
            };
            let t = engine.transcribe(clip, &ctx).unwrap();
            if std::env::var("FV_WORDS").is_ok() {
                let ws: Vec<&str> = t.words.iter().map(|w| w.text.as_str()).collect();
                println!(
                    "  {} words, {} by spaces: {ws:?}",
                    ws.len(),
                    t.text.split_whitespace().count()
                );
            }
            let whole = t.text;
            println!("{path}\n  live:  {text}\n  whole: {whole}");
        }
    }

    /// Word error rate of `hyp` against `reference`, both compared lowercase without punctuation.
    fn wer(reference: &str, hyp: &str) -> (usize, usize) {
        let r: Vec<String> = reference
            .split_whitespace()
            .map(norm_word)
            .filter(|w| !w.is_empty())
            .collect();
        let h: Vec<String> = hyp
            .split_whitespace()
            .map(norm_word)
            .filter(|w| !w.is_empty())
            .collect();
        let mut row: Vec<usize> = (0..=h.len()).collect();
        for (i, rw) in r.iter().enumerate() {
            let mut next = vec![i + 1];
            for (j, hw) in h.iter().enumerate() {
                next.push(
                    (row[j] + usize::from(rw != hw))
                        .min(row[j + 1] + 1)
                        .min(next[j] + 1),
                );
            }
            row = next;
        }
        (row[h.len()], r.len())
    }

    /// Live typing against decoding each clip whole and against paste-on-stop (T09-v2), on the
    /// bench recordings with references. FV_TUNINGS="hold_ms:first_ms,..." picks live tunings to
    /// compare, FV_STEP=2 every 2nd clip. FV_APP=1 decodes like the app with the default settings:
    /// the built-in hotwords, beam 2 for live and beam 4 for paste-on-stop (else greedy for all).
    /// "post" WER runs `postprocess::run_pipeline` once over the text (in the app, live text is
    /// post-processed per typed chunk, so live "post" is only close to what gets typed).
    /// cargo test --release live_vs_whole -- --ignored --nocapture
    #[test]
    #[ignore]
    fn live_vs_whole_on_bench() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .and_then(|p| p.parent())
            .unwrap()
            .join("bench")
            .join("recordings");
        // FV_TUNINGS="hold_ms:first_ms,..."
        let holds: Vec<LiveTuning> = std::env::var("FV_TUNINGS")
            .unwrap_or_else(|_| "0:0".into())
            .split(',')
            .map(|h| {
                let v: Vec<u32> = h.trim().split(':').map(|x| x.parse().unwrap()).collect();
                LiveTuning {
                    hold_ms: v[0],
                    first_ms: v[1],
                    lookback_ms: v.get(2).copied().unwrap_or(LOOKBACK_MS),
                }
            })
            .collect();
        let step: usize = std::env::var("FV_STEP")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(1);
        let mut names: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .filter_map(|e| e.ok()?.file_name().into_string().ok())
            .filter(|n| n.ends_with(".wav"))
            .collect();
        names.sort();
        let app = std::env::var("FV_APP").is_ok();
        let settings = crate::settings::Settings::default();
        let hotwords = if app { settings.hotwords() } else { Vec::new() };
        let post = settings.post_ctx();
        let load = |mode: DeliveryMode| {
            let width = if app {
                beam_width(mode, !hotwords.is_empty())
            } else {
                0
            };
            let mut e = SherpaEngine::with_options(
                models::DEFAULT_MODEL_ID,
                models::model_dir(models::DEFAULT_MODEL_ID).unwrap(),
                4,
                decode_options(width),
            );
            e.load().unwrap();
            e
        };
        let engine = load(DeliveryMode::Live);
        let paste_engine = load(DeliveryMode::PasteOnStop);
        let vad = Segmenter::new(&models::vad_path().unwrap()).unwrap();
        // per config: (word errors, ref words, clips whose first 2 words differ, lags)
        let mut whole = (0, 0, 0);
        let mut live = vec![(0, 0, 0, Vec::new()); holds.len()];
        // (raw errors, post errors, ref words, stop decode ms per clip) for live[0] and paste
        let mut live_stop = (0, 0, 0, Vec::new());
        let mut paste = (0, 0, 0, Vec::new());
        let post_wer =
            |reference: &str, text: &str| wer(reference, &paste_text(text, post.clone(), false)).0;
        let first2 = |reference: &str, hyp: &str| {
            let f = |t: &str| {
                t.split_whitespace()
                    .map(norm_word)
                    .filter(|w| !w.is_empty())
                    .take(2)
                    .collect::<Vec<_>>()
            };
            usize::from(f(reference) != f(hyp))
        };
        for name in names.iter().step_by(step) {
            let Ok(reference) = std::fs::read_to_string(dir.join(name.replace(".wav", ".txt")))
            else {
                continue;
            };
            let audio = read_wav(name);
            let t = engine
                .transcribe(
                    AudioClip {
                        samples: &audio,
                        sample_rate: TARGET_RATE,
                    },
                    &EngineCtx::default(),
                )
                .unwrap()
                .text;
            let (e, n) = wer(&reference, &t);
            whole = (whole.0 + e, whole.1 + n, whole.2 + first2(&reference, &t));
            let p = simulate_live(
                &paste_engine,
                &vad,
                &audio,
                LiveTuning::default(),
                false,
                false,
                &hotwords,
            );
            let (e, n) = wer(&reference, &p.text);
            paste.0 += e;
            paste.1 += post_wer(&reference, &p.text);
            paste.2 += n;
            paste.3.push(p.stop_ms);
            for (i, &tuning) in holds.iter().enumerate() {
                let SimOut {
                    text,
                    lags,
                    stop_ms,
                } = simulate_live(&engine, &vad, &audio, tuning, false, true, &hotwords);
                let (e, n) = wer(&reference, &text);
                if i == 0 {
                    live_stop.0 += e;
                    live_stop.1 += post_wer(&reference, &text);
                    live_stop.2 += n;
                    live_stop.3.push(stop_ms);
                }
                let l = &mut live[i];
                l.0 += e;
                l.1 += n;
                l.2 += first2(&reference, &text);
                l.3.extend(lags);
                if std::env::var("FV_TRACE").is_ok() && e > wer(&reference, &t).0 {
                    println!(
                        "{name} {tuning:?}\n  ref:   {reference}\n  whole: {t}\n  live:  {text}"
                    );
                }
            }
        }
        println!(
            "whole clip: WER {:.2}% ({} / {} words), first two words wrong in {} clips",
            100.0 * whole.0 as f32 / whole.1 as f32,
            whole.0,
            whole.1,
            whole.2
        );
        for (i, tuning) in holds.iter().enumerate() {
            let (e, n, f, lags) = &mut live[i];
            lags.sort_by(f32::total_cmp);
            let pct = |q: usize| lags.get(lags.len() * q / 100).copied().unwrap_or(0.0);
            println!(
                "live {tuning:?}: WER {:.2}% ({e} / {n}), first two words wrong in {f} clips, \
                 first seen → typed median {:.2} s, p90 {:.2} s",
                100.0 * *e as f32 / *n as f32,
                pct(50),
                pct(90)
            );
        }
        for (label, (raw, posted, n, stops)) in [("live", live_stop), ("paste-on-stop", paste)] {
            let mut stops = stops;
            stops.sort_unstable();
            let q = |p: usize| stops.get(stops.len() * p / 100).copied().unwrap_or(0);
            println!(
                "{label} (app={app}): raw WER {:.2}%, post-processed WER {:.2}% ({n} words) | \
                 decode at stop median {} ms, p90 {} ms, max {} ms (+{} ms post-roll)",
                100.0 * raw as f32 / n as f32,
                100.0 * posted as f32 / n as f32,
                q(50),
                q(90),
                stops.last().copied().unwrap_or(0),
                POST_ROLL.as_millis()
            );
        }
    }

    /// T21: decode time by window length, beam width (with / without the built-in hotwords) and
    /// threads, median of 5. FV_THREADS="4,8" picks the thread counts.
    /// cargo test --release --lib stop_decode_costs -- --ignored --nocapture
    #[test]
    #[ignore = "needs the downloaded model"]
    fn stop_decode_costs() {
        let audio = read_wav("ai_prompts_060.wav");
        let hot = crate::settings::Settings::default().hotwords();
        let threads: Vec<u32> = std::env::var("FV_THREADS")
            .unwrap_or_else(|_| "4,8".into())
            .split(',')
            .map(|t| t.trim().parse().unwrap())
            .collect();
        println!("{} hotwords", hot.len());
        for &th in &threads {
            for (label, width, with_hot) in [
                ("greedy", 0, false),
                ("beam2", 2, false),
                ("beam2+hw", 2, true),
                ("beam4+hw", 4, true),
            ] {
                let mut e = SherpaEngine::with_options(
                    models::DEFAULT_MODEL_ID,
                    models::model_dir(models::DEFAULT_MODEL_ID).unwrap(),
                    th,
                    decode_options(width),
                );
                e.load().unwrap();
                let words: &[String] = if with_hot { &hot } else { &[] };
                let mut row = format!("threads {th:2} {label:9}");
                for secs in [1usize, 2, 3, 4, 6, 8] {
                    let n = (secs * TARGET_RATE as usize).min(audio.len());
                    let mut ms: Vec<u32> = (0..5)
                        .map(|_| {
                            e.transcribe(
                                AudioClip {
                                    samples: &audio[..n],
                                    sample_rate: TARGET_RATE,
                                },
                                &EngineCtx {
                                    hotwords: words,
                                    prev_text: None,
                                },
                            )
                            .unwrap()
                            .ms
                        })
                        .collect();
                    ms.sort_unstable();
                    row += &format!(" | {secs}s {:4}", ms[2]);
                }
                println!("{row}");
            }
        }
    }

    /// T21: is a decode of the audio up to the release the same as one with the post-roll? And
    /// does the level of the post-roll (after the key click) tell them apart? Bench clips end
    /// 300 ms after Enter (record.py), so the release is len - 300 ms.
    /// cargo test --release --lib speculation_safety -- --ignored --nocapture
    #[test]
    #[ignore = "needs the downloaded model"]
    fn speculation_safety() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .and_then(|p| p.parent())
            .unwrap()
            .join("bench")
            .join("recordings");
        let step: usize = std::env::var("FV_STEP")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(1);
        let mut names: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .filter_map(|e| e.ok()?.file_name().into_string().ok())
            .filter(|n| n.ends_with(".wav"))
            .collect();
        names.sort();
        let mut e = SherpaEngine::new(
            models::DEFAULT_MODEL_ID,
            models::model_dir(models::DEFAULT_MODEL_ID).unwrap(),
            4,
        );
        e.load().unwrap();
        let ms = |m: usize| m * SAMPLES_PER_MS;
        let norm = |t: &str| -> Vec<String> {
            t.split_whitespace()
                .map(norm_word)
                .filter(|w| !w.is_empty())
                .collect()
        };
        // (same text, level of R+64..R+160 vs peak, level of R+64..R+256 vs peak)
        let mut rows: Vec<(bool, f32, f32)> = Vec::new();
        for name in names.iter().step_by(step) {
            let audio = read_wav(name);
            let r = audio.len().saturating_sub(ms(300));
            let dec = |end: usize| {
                e.transcribe(
                    AudioClip {
                        samples: &audio[..end],
                        sample_rate: TARGET_RATE,
                    },
                    &EngineCtx::default(),
                )
                .unwrap()
                .text
            };
            // FV_CUT=150: compare the audio up to release + 150 ms with the whole clip instead.
            let cut: Option<usize> = std::env::var("FV_CUT").ok().and_then(|c| c.parse().ok());
            let (spec, full) = match cut {
                Some(c) => (dec(r + ms(c)), dec(audio.len())),
                None => (dec(r), dec(r + ms(250))),
            };
            let same = norm(&spec) == norm(&full);
            let peak = audio[..r]
                .as_chunks::<512>()
                .0
                .iter()
                .map(|b| rms_dbfs(b))
                .fold(-100.0f32, f32::max);
            let level = |from: usize, to: usize| {
                audio[from..to.min(audio.len())]
                    .chunks(512)
                    .map(rms_dbfs)
                    .fold(-100.0f32, f32::max)
                    - peak
            };
            let (l1, l2) = match cut {
                // adaptive post-roll: is the audio just before the early end quiet?
                Some(c) => (
                    level(r + ms(c.saturating_sub(64)), r + ms(c)),
                    level(r + ms(c), audio.len()),
                ),
                None => (
                    level(r + ms(64), r + ms(160)),
                    level(r + ms(64), r + ms(256)),
                ),
            };
            println!("{name:22} same {same:5} post-roll level {l1:6.1} / {l2:6.1} dB vs peak");
            if !same {
                println!("    at release: {spec}\n    +250 ms:    {full}");
            }
            rows.push((same, l1, l2));
        }
        let differ = rows.iter().filter(|r| !r.0).count();
        println!("{} clips, {differ} change with the post-roll", rows.len());
        for thr in [-15.0f32, -20.0, -25.0, -30.0] {
            for (label, pick) in [("R+64..160", 1), ("R+64..256", 2)] {
                let quiet = |r: &(bool, f32, f32)| if pick == 1 { r.1 < thr } else { r.2 < thr };
                let bad = rows.iter().filter(|r| quiet(r) && !r.0).count();
                let ok = rows.iter().filter(|r| quiet(r) && r.0).count();
                println!(
                    "quiet below {thr} dB in {label}: accepted {} ({bad} of them changed), rejected {}",
                    ok + bad,
                    rows.len() - ok - bad
                );
            }
        }
    }

    #[test]
    fn beam_width_by_mode() {
        assert_eq!(beam_width(DeliveryMode::Live, false), 0);
        assert_eq!(beam_width(DeliveryMode::PasteOnStop, false), 0);
        assert_eq!(beam_width(DeliveryMode::Live, true), 2);
        assert_eq!(beam_width(DeliveryMode::PasteOnStop, true), 4);
        assert!(!decode_options(0).beam);
        let o = decode_options(2);
        assert!(o.beam);
        assert_eq!(o.max_active_paths, 2);
        let o = decode_options(4);
        assert!(o.beam);
        assert_eq!(o.max_active_paths, 4);
    }

    #[test]
    fn partials_by_mode_and_window() {
        assert!(wants_partial(DeliveryMode::Live, 0));
        assert!(wants_partial(DeliveryMode::Live, 9000));
        assert!(!wants_partial(DeliveryMode::PasteOnStop, 0));
        assert!(!wants_partial(
            DeliveryMode::PasteOnStop,
            PASTE_WINDOW_MS - 1
        ));
        assert!(wants_partial(DeliveryMode::PasteOnStop, PASTE_WINDOW_MS));
        let sec = TARGET_RATE as usize;
        let mut live = Live::default();
        assert_eq!(live.window_ms(sec * 3), 0);
        live.tuning.lookback_ms = 1000;
        live.speech(sec * 2);
        assert_eq!(live.window_ms(sec * 4), 3000);
    }

    #[test]
    fn post_roll_is_250_ms() {
        assert_eq!(POST_ROLL, Duration::from_millis(250));
    }

    /// Live chunks are post-processed with what was typed before as `prev_text` (T09-v2).
    #[test]
    fn live_chunk_uses_prev_text() {
        let base = PostCtx {
            vocabulary: vec!["Claude".into()],
            ..PostCtx::default()
        };
        // (pending chunk, typed before, at_end, typed)
        let cases: &[(&str, &str, bool, &str)] = &[
            // the start of a dictation: no prev_text, a leading breath "." goes
            (". Free voice", "", false, "Free voice"),
            // mid-sentence: the held-back full stop is kept, the next sentence keeps its capital
            (". Then we", "it is great", false, ". Then we"),
            // a false capital after a pause in the middle of a sentence
            (" The model", "please fix", false, " the model"),
            // names keep their capital
            (" Claude is", "ask", false, " Claude is"),
            // after a full stop a capital stays
            (" The model", "it works.", false, " The model"),
        ];
        for (pending, typed, at_end, want) in cases {
            let ctx = chunk_ctx(base.clone(), typed, *at_end);
            assert_eq!(ctx.at_end, *at_end);
            assert_eq!(ctx.prev_text.is_some(), !typed.is_empty());
            assert_eq!(
                crate::postprocess::run_pipeline(pending, &ctx),
                *want,
                "pending {pending:?} after {typed:?}"
            );
        }
    }

    #[test]
    fn zip_file_sound_alike() {
        let ctx = crate::settings::Settings::default().post_ctx();
        // (raw, pasted)
        let cases = [
            ("I said g file and left.", "I said zip file and left."),
            ("Send the G files.", "Send the zip files."),
            ("A big file.", "A big file"),
            ("Open the config file.", "Open the config file."),
        ];
        for (raw, want) in cases {
            assert_eq!(paste_text(raw, ctx.clone(), false), want, "{raw}");
        }
        // Live typing holds "g" back until the next word is known.
        let held = held_entries(&ctx);
        let text = "I said g";
        let at = crate::postprocess::dictionary::open_tail(text, &held);
        assert_eq!(&text[at..], " g");
    }

    #[test]
    fn paste_text_runs_the_pipeline_once() {
        let ctx = PostCtx {
            vocabulary: vec!["ChatGPT".into()],
            dictionary: vec![("ChatGPT".into(), "ChatGPT".into())],
            commands_on: true,
            remove_fillers: true,
            ..PostCtx::default()
        };
        // (raw transcript, trailing space, inserted)
        let cases: &[(&str, bool, &str)] = &[
            ("", true, ""),
            (" . ", true, ""),
            (
                "I asked chat GPT um about it. Then we left.",
                true,
                "I asked ChatGPT about it. Then we left. ",
            ),
            // a short phrase loses its period (trailing period "Auto", T17)
            ("Then we left.", false, "Then we left"),
            // a leading breath period never starts the text
            (". hello there friend", false, "Hello there friend"),
        ];
        for (raw, space, want) in cases {
            assert_eq!(paste_text(raw, ctx.clone(), *space), *want, "raw {raw:?}");
        }
    }

    /// Paste-on-stop drives `Live` with segment ends only (no partials): the whole transcript
    /// builds up from the pause decodes, with context across pauses and no lone punctuation.
    #[test]
    fn paste_on_stop_builds_text_from_pauses_only() {
        let sec = TARGET_RATE as usize;
        let audio = vec![0.0f32; sec * 10];
        let mut live = Live::default();
        live.speech(sec);
        live.segment_end(
            &audio[..sec * 3],
            sec,
            sec + 4000,
            fake("I asked chat GPT about it."),
        );
        assert_eq!(live.text, "I asked chat GPT about it");
        // a breath at a pause
        live.segment_end(&audio[..sec * 4], sec * 3, sec / 2, fake("."));
        assert_eq!(live.text, "I asked chat GPT about it");
        live.end();
        let ctx = PostCtx {
            vocabulary: vec!["ChatGPT".into()],
            dictionary: vec![("ChatGPT".into(), "ChatGPT".into())],
            ..PostCtx::default()
        };
        assert_eq!(
            paste_text(&live.text, ctx, true),
            "I asked ChatGPT about it. "
        );
    }

    #[test]
    fn blocked_message_says_where_the_words_are() {
        for (copied, partly, in_history, want) in [
            (true, false, true, "Text copied to clipboard"),
            (true, true, true, "The rest is on the clipboard"),
            (false, false, true, "in History"),
            (false, true, false, "clipboard is not available"),
        ] {
            let msg = blocked_message(copied, partly, in_history);
            assert!(msg.contains(want), "{msg}");
        }
    }

    #[test]
    fn silence_timed_out_cases() {
        let cases = [
            (Duration::from_secs(3600), 0, false),
            (Duration::from_millis(119_900), 120, false),
            (Duration::from_secs(120), 120, true),
            (Duration::from_secs(180), 180, true),
        ];
        for (silent_for, limit_secs, expected) in cases {
            assert_eq!(
                silence_timed_out(silent_for, limit_secs),
                expected,
                "silent_for={silent_for:?}, limit_secs={limit_secs}"
            );
        }
    }
}

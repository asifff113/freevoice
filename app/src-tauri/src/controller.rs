//! The dictation controller (T08): hotkey events → push-to-talk state machine → dictation worker.
//! Idle → Recording → Finishing → Idle. The heavy lifting is in `dictation.rs`.

use std::time::Instant;

use crossbeam_channel::{select, unbounded, Receiver, Sender};
use serde::Serialize;
use tauri::{AppHandle, Manager};

use crate::dictation::{self, WorkerCmd, WorkerNote};
use crate::hotkey::spec::HotkeySpec;
use crate::hotkey::{ll_hook, HotkeyEvent, PttCommand, PttMachine};
use crate::ipc::AppState;

/// Sent to the UI in the `state_changed` event as {"state": "idle"} / {"state": {"error": "..."}}.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum DictationState {
    #[default]
    Idle,
    Recording,
    Finishing,
    Error(String),
}

/// Handle kept in Tauri state so settings changes reach the running pieces.
pub struct Controller {
    worker: Sender<WorkerCmd>,
    mode: Sender<crate::hotkey::HotkeyMode>,
}

impl Controller {
    /// Settings were saved: apply the new hotkey, mode, model, mic.
    pub fn apply_settings(&self, s: &crate::settings::Settings) {
        match HotkeySpec::parse(&s.hotkey) {
            Ok(spec) => ll_hook::set_spec(spec),
            Err(e) => tracing::warn!("ignoring bad hotkey '{}': {e}", s.hotkey),
        }
        let _ = self.mode.send(s.hotkey_mode);
        let _ = self.worker.send(WorkerCmd::Reconfigure);
    }
}

/// Start the hotkey hook, the controller thread and the dictation worker.
pub fn start(app: &AppHandle) -> anyhow::Result<Controller> {
    let settings = app.state::<AppState>().settings();
    let spec = HotkeySpec::parse(&settings.hotkey).unwrap_or_else(|e| {
        tracing::warn!("bad hotkey '{}' ({e}); using Win+Space", settings.hotkey);
        HotkeySpec::parse("Win+Space").unwrap_or(HotkeySpec {
            mods: Default::default(),
            key: Some(0x77),
        })
    });

    let (hk_tx, hk_rx) = unbounded::<HotkeyEvent>();
    let (cmd_tx, cmd_rx) = unbounded::<WorkerCmd>();
    let (note_tx, note_rx) = unbounded::<WorkerNote>();
    let (mode_tx, mode_rx) = unbounded();

    dictation::spawn(app.clone(), cmd_rx, note_tx);
    ll_hook::start(spec, hk_tx)?;

    let worker = cmd_tx.clone();
    let mode = settings.hotkey_mode;
    std::thread::Builder::new()
        .name("controller".into())
        .spawn(move || run(PttMachine::new(mode), hk_rx, note_rx, mode_rx, worker))?;
    Ok(Controller {
        worker: cmd_tx,
        mode: mode_tx,
    })
}

fn run(
    mut ptt: PttMachine,
    hotkeys: Receiver<HotkeyEvent>,
    notes: Receiver<WorkerNote>,
    modes: Receiver<crate::hotkey::HotkeyMode>,
    worker: Sender<WorkerCmd>,
) {
    loop {
        select! {
            recv(hotkeys) -> ev => {
                let Ok(ev) = ev else { break };
                let now = Instant::now();
                if let Some(cmd) = ptt.on_event(ev, now) {
                    tracing::debug!(?ev, ?cmd, "hotkey");
                    let msg = match cmd {
                        PttCommand::Start => WorkerCmd::Start,
                        // The release time travels with the Stop: the worker may be busy with a
                        // decode when it arrives, and the post-roll counts from the release (T21).
                        PttCommand::Stop => WorkerCmd::Stop(now),
                        PttCommand::Cancel => WorkerCmd::Cancel,
                    };
                    if worker.send(msg).is_err() {
                        break;
                    }
                }
            }
            recv(notes) -> note => {
                match note {
                    Ok(WorkerNote::Ended) => ptt.reset(),
                    Err(_) => break,
                }
            }
            recv(modes) -> m => {
                if let Ok(m) = m {
                    ptt.set_mode(m);
                }
            }
        }
    }
    tracing::warn!("controller stopped");
}

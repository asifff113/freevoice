//! Logs to %APPDATA%\FreeVoice\logs\freevoice.<date>.log, rotated daily, newest 7 kept.
//! Privacy rule: transcript text is only ever logged at DEBUG.

use std::path::Path;

use tracing_appender::non_blocking::WorkerGuard;
use tracing_appender::rolling::{Builder, Rotation};
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;
use tracing_subscriber::{fmt, EnvFilter};

/// Start logging. Keep the returned guard alive for the whole run, or buffered lines are lost.
pub fn init(log_dir: &Path) -> anyhow::Result<WorkerGuard> {
    std::fs::create_dir_all(log_dir)?;
    let appender = Builder::new()
        .rotation(Rotation::DAILY)
        .filename_prefix("freevoice")
        .filename_suffix("log")
        .max_log_files(7)
        .build(log_dir)?;
    let (file_writer, guard) = tracing_appender::non_blocking(appender);

    let default = if cfg!(debug_assertions) {
        "info,freevoice_lib=debug"
    } else {
        "info"
    };
    let filter =
        EnvFilter::try_from_env("FREEVOICE_LOG").unwrap_or_else(|_| EnvFilter::new(default));

    let file_layer = fmt::layer().with_writer(file_writer).with_ansi(false);
    let console_layer = cfg!(debug_assertions).then(fmt::layer);
    tracing_subscriber::registry()
        .with(filter)
        .with(file_layer)
        .with(console_layer)
        .try_init()?;
    Ok(guard)
}

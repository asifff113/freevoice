//! Past dictations in SQLite, `%APPDATA%\FreeVoice\history.db` (T12). They stay on this PC and
//! their text is never logged.
//!
//! The dictation worker must not wait for the disk, so it hands its text to a writer thread:
//! - while you speak, `save` queues the text so far (at most about once a second) and returns;
//! - before the text is inserted, `save_and_wait` waits for the row to be stored, but only for a
//!   bounded time. The text is in the queue either way.
//!
//! Every save of one dictation carries the same `key` and updates the same row.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use crossbeam_channel::{bounded, unbounded, Receiver, Sender};
use rusqlite::{params, Connection, OptionalExtension, Row};
use serde::{Deserialize, Serialize};

pub const FILE_NAME: &str = "history.db";
/// Only the newest rows are kept.
pub const MAX_ROWS: u32 = 500;

/// How a dictation ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    /// Still being spoken, or about to be inserted.
    Recording,
    #[default]
    Inserted,
    /// Stopped with Esc; what was said is kept here only.
    Cancelled,
    /// The window did not take the text; the missing part was put on the clipboard.
    Clipboard,
    /// The recording broke off (microphone unplugged, FreeVoice closed or crashed).
    Interrupted,
}

impl Outcome {
    fn as_str(self) -> &'static str {
        match self {
            Self::Recording => "recording",
            Self::Inserted => "inserted",
            Self::Cancelled => "cancelled",
            Self::Clipboard => "clipboard",
            Self::Interrupted => "interrupted",
        }
    }

    fn parse(s: &str) -> Self {
        match s {
            "recording" => Self::Recording,
            "cancelled" => Self::Cancelled,
            "clipboard" => Self::Clipboard,
            "interrupted" => Self::Interrupted,
            _ => Self::Inserted,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct HistoryEntry {
    pub id: i64,
    /// Unix time in milliseconds.
    pub created_at: i64,
    pub raw_text: String,
    pub final_text: String,
    pub engine: String,
    pub audio_ms: u32,
    /// Release → everything transcribed.
    pub ms_transcribe: u32,
    /// Release → text inserted.
    pub ms_total: u32,
    /// Process name of the window the text went into.
    pub target_app: String,
    pub outcome: Outcome,
}

/// What the worker knows about a dictation at the time of a save.
#[derive(Debug, Clone, Default)]
pub struct Record {
    /// The same for every save of one dictation, different for each dictation.
    pub key: u64,
    /// Unix time in milliseconds.
    pub created_at: i64,
    pub raw_text: String,
    pub final_text: String,
    pub engine: String,
    pub audio_ms: u32,
    pub ms_transcribe: u32,
    pub ms_total: u32,
    pub target_app: String,
    pub outcome: Outcome,
}

const COLUMNS: &str = "id, created_at, raw_text, final_text, engine, audio_ms, ms_transcribe, \
                       ms_total, target_app, outcome";

/// The database itself.
pub struct Store {
    db: Connection,
}

impl Store {
    pub fn open(path: &Path) -> anyhow::Result<Self> {
        Self::init(Connection::open(path)?)
    }

    fn init(db: Connection) -> anyhow::Result<Self> {
        db.busy_timeout(Duration::from_secs(2))?;
        // journal_mode answers with a row, so it can't be part of the batch.
        db.query_row("PRAGMA journal_mode = WAL", [], |_| Ok(()))?;
        db.execute_batch(
            // secure_delete: deleted text is overwritten in the file, not just unlinked.
            "PRAGMA synchronous = NORMAL;
             PRAGMA secure_delete = ON;
             CREATE TABLE IF NOT EXISTS history (
                 id INTEGER PRIMARY KEY AUTOINCREMENT,
                 created_at INTEGER NOT NULL,
                 raw_text TEXT NOT NULL,
                 final_text TEXT NOT NULL,
                 engine TEXT NOT NULL,
                 audio_ms INTEGER NOT NULL,
                 ms_transcribe INTEGER NOT NULL,
                 ms_total INTEGER NOT NULL,
                 target_app TEXT NOT NULL,
                 outcome TEXT NOT NULL DEFAULT 'inserted'
             );",
        )?;
        let ok: String = db.query_row("PRAGMA quick_check(1)", [], |r| r.get(0))?;
        anyhow::ensure!(ok == "ok", "the history file is damaged");
        // FreeVoice was closed or crashed in the middle of these.
        db.execute(
            "UPDATE history SET outcome = 'interrupted' WHERE outcome = 'recording'",
            [],
        )?;
        Ok(Self { db })
    }

    /// Add a dictation and drop the oldest rows beyond `MAX_ROWS`.
    pub fn insert(&mut self, r: &Record) -> anyhow::Result<i64> {
        let tx = self.db.transaction()?;
        tx.execute(
            "INSERT INTO history (created_at, raw_text, final_text, engine, audio_ms,
                                  ms_transcribe, ms_total, target_app, outcome)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                r.created_at,
                r.raw_text,
                r.final_text,
                r.engine,
                r.audio_ms,
                r.ms_transcribe,
                r.ms_total,
                r.target_app,
                r.outcome.as_str()
            ],
        )?;
        let id = tx.last_insert_rowid();
        tx.execute(
            "DELETE FROM history WHERE id NOT IN
                 (SELECT id FROM history ORDER BY id DESC LIMIT ?1)",
            [MAX_ROWS],
        )?;
        tx.commit()?;
        Ok(id)
    }

    /// Overwrite row `id`. A row the user has deleted meanwhile stays deleted.
    pub fn update(&self, id: i64, r: &Record) -> anyhow::Result<()> {
        self.db.execute(
            "UPDATE history SET raw_text = ?2, final_text = ?3, engine = ?4, audio_ms = ?5,
                 ms_transcribe = ?6, ms_total = ?7, target_app = ?8, outcome = ?9
             WHERE id = ?1",
            params![
                id,
                r.raw_text,
                r.final_text,
                r.engine,
                r.audio_ms,
                r.ms_transcribe,
                r.ms_total,
                r.target_app,
                r.outcome.as_str()
            ],
        )?;
        Ok(())
    }

    /// Newest first.
    pub fn list(&self, limit: u32, offset: u32) -> anyhow::Result<Vec<HistoryEntry>> {
        let mut q = self.db.prepare(&format!(
            "SELECT {COLUMNS} FROM history ORDER BY id DESC LIMIT ?1 OFFSET ?2"
        ))?;
        let rows = q.query_map([limit, offset], entry)?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn get(&self, id: i64) -> anyhow::Result<HistoryEntry> {
        self.db
            .query_row(
                &format!("SELECT {COLUMNS} FROM history WHERE id = ?1"),
                [id],
                entry,
            )
            .optional()?
            .ok_or_else(|| anyhow::anyhow!("this dictation is no longer in History"))
    }

    pub fn set_final_text(&self, id: i64, text: &str) -> anyhow::Result<()> {
        self.db.execute(
            "UPDATE history SET final_text = ?2 WHERE id = ?1",
            params![id, text],
        )?;
        Ok(())
    }

    pub fn delete(&self, id: i64) -> anyhow::Result<()> {
        self.db.execute("DELETE FROM history WHERE id = ?1", [id])?;
        self.forget_deleted()
    }

    pub fn clear(&self) -> anyhow::Result<()> {
        self.db.execute("DELETE FROM history", [])?;
        self.db.execute_batch("VACUUM")?;
        self.forget_deleted()
    }

    /// Empty the write-ahead log, which would otherwise still hold the deleted text.
    fn forget_deleted(&self) -> anyhow::Result<()> {
        self.db
            .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))?;
        Ok(())
    }
}

fn entry(r: &Row<'_>) -> rusqlite::Result<HistoryEntry> {
    Ok(HistoryEntry {
        id: r.get(0)?,
        created_at: r.get(1)?,
        raw_text: r.get(2)?,
        final_text: r.get(3)?,
        engine: r.get(4)?,
        audio_ms: r.get(5)?,
        ms_transcribe: r.get(6)?,
        ms_total: r.get(7)?,
        target_app: r.get(8)?,
        outcome: Outcome::parse(&r.get::<_, String>(9)?),
    })
}

struct Save {
    record: Record,
    /// Answered with the row id once it is stored.
    done: Option<Sender<i64>>,
}

/// Handle to the history: the store for the History window, the queue for the worker.
#[derive(Clone)]
pub struct History {
    dir: PathBuf,
    store: Arc<Mutex<Option<Store>>>,
    queue: Sender<Save>,
}

impl History {
    /// Open (or create) the history in `dir`. Never fails: a damaged file is set aside as
    /// history.db.bak and a new one started; if that fails too, dictation works without history.
    pub fn start(dir: &Path) -> Self {
        let path = dir.join(FILE_NAME);
        let opened = std::fs::create_dir_all(dir)
            .map_err(anyhow::Error::from)
            .and_then(|()| Store::open(&path))
            .or_else(|e| {
                tracing::warn!("cannot open the history ({e:#}); starting a new one");
                std::fs::rename(&path, dir.join(format!("{FILE_NAME}.bak")))?;
                for tail in ["-wal", "-shm"] {
                    let _ = std::fs::remove_file(dir.join(format!("{FILE_NAME}{tail}")));
                }
                Store::open(&path)
            });
        let store = opened
            .map_err(|e| tracing::error!("no history: {e:#}"))
            .ok();
        Self::with_store(dir, store)
    }

    fn with_store(dir: &Path, store: Option<Store>) -> Self {
        let store = Arc::new(Mutex::new(store));
        let (queue, rx) = unbounded();
        let writer = Arc::clone(&store);
        let spawned = std::thread::Builder::new()
            .name("history".into())
            .spawn(move || write_all(&writer, &rx));
        if let Err(e) = spawned {
            tracing::error!("cannot start the history thread: {e}");
        }
        Self {
            dir: dir.to_path_buf(),
            store,
            queue,
        }
    }

    /// Queue a save; returns at once.
    pub fn save(&self, record: Record) {
        let _ = self.queue.send(Save { record, done: None });
    }

    /// Queue a save and wait up to `max` for it to be stored. Returns the row id, or None when it
    /// took longer or failed.
    pub fn save_and_wait(&self, record: Record, max: Duration) -> Option<i64> {
        let (done, stored) = bounded(1);
        self.queue
            .send(Save {
                record,
                done: Some(done),
            })
            .ok()?;
        let id = stored.recv_timeout(max).ok();
        if id.is_none() {
            tracing::warn!("history not confirmed within {max:?}");
        }
        id
    }

    /// Delete every dictation, also those in a damaged file that was set aside.
    pub fn clear(&self) -> anyhow::Result<()> {
        self.with(Store::clear)?;
        match std::fs::remove_file(self.dir.join(format!("{FILE_NAME}.bak"))) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
            _ => Ok(()),
        }
    }

    /// Run `f` on the store. Don't call this from the dictation worker: it may wait for the disk.
    pub fn with<T>(&self, f: impl FnOnce(&Store) -> anyhow::Result<T>) -> anyhow::Result<T> {
        f(lock(&self.store)
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("the history file could not be opened"))?)
    }
}

fn lock(store: &Mutex<Option<Store>>) -> MutexGuard<'_, Option<Store>> {
    store.lock().unwrap_or_else(|p| p.into_inner())
}

/// The writer thread: stores what the worker queues, until the last `History` handle is gone.
fn write_all(store: &Mutex<Option<Store>>, queue: &Receiver<Save>) {
    // The dictation being saved: its key and row.
    let mut current: Option<(u64, i64)> = None;
    while let Ok(save) = queue.recv() {
        let r = &save.record;
        let mut guard = lock(store);
        let Some(store) = guard.as_mut() else {
            continue;
        };
        let stored = match current {
            Some((key, id)) if key == r.key => store.update(id, r).map(|()| id),
            _ => store.insert(r),
        };
        match stored {
            Ok(id) => {
                current = Some((r.key, id));
                if let Some(done) = save.done {
                    let _ = done.send(id);
                }
            }
            Err(e) => tracing::error!("dictation not saved to history: {e:#}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WAIT: Duration = Duration::from_secs(10);

    fn rec(key: u64, text: &str) -> Record {
        Record {
            key,
            created_at: 1_700_000_000_000 + key as i64,
            raw_text: text.to_lowercase(),
            final_text: text.into(),
            engine: "test".into(),
            audio_ms: 1500,
            ms_transcribe: 90,
            ms_total: 120,
            target_app: "Code.exe".into(),
            outcome: Outcome::Inserted,
        }
    }

    fn texts(h: &History) -> Vec<String> {
        h.with(|s| s.list(1000, 0))
            .unwrap()
            .into_iter()
            .map(|e| e.final_text)
            .collect()
    }

    /// Everything SQLite has on disk for this history.
    fn bytes_on_disk(dir: &Path) -> Vec<u8> {
        std::fs::read_dir(dir)
            .unwrap()
            .filter_map(|f| std::fs::read(f.ok()?.path()).ok())
            .flatten()
            .collect()
    }

    fn contains(hay: &[u8], needle: &str) -> bool {
        hay.windows(needle.len()).any(|w| w == needle.as_bytes())
    }

    #[test]
    fn round_trip_newest_first() {
        let dir = tempfile::tempdir().unwrap();
        let h = History::start(dir.path());
        let a = h.save_and_wait(rec(1, "First"), WAIT).unwrap();
        let b = h.save_and_wait(rec(2, "Second"), WAIT).unwrap();
        assert!(b > a);
        assert_eq!(texts(&h), ["Second", "First"]);
        let e = h.with(|s| s.get(a)).unwrap();
        assert_eq!((e.raw_text.as_str(), e.audio_ms), ("first", 1500));
        assert_eq!((e.ms_transcribe, e.ms_total), (90, 120));
        assert_eq!(e.target_app, "Code.exe");
        assert_eq!(h.with(|s| s.list(1, 1)).unwrap()[0].id, a);
        assert!(h.with(|s| s.get(999)).is_err());
    }

    #[test]
    fn saves_of_one_dictation_share_a_row() {
        let dir = tempfile::tempdir().unwrap();
        let h = History::start(dir.path());
        let part = Record {
            outcome: Outcome::Recording,
            ..rec(7, "one two")
        };
        h.save(part);
        let id = h.save_and_wait(rec(7, "one two three"), WAIT).unwrap();
        assert_eq!(texts(&h), ["one two three"]);
        assert_eq!(h.with(|s| s.get(id)).unwrap().outcome, Outcome::Inserted);
    }

    #[test]
    fn a_crash_leaves_the_words_so_far() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open(&dir.path().join(FILE_NAME)).unwrap();
        let part = Record {
            outcome: Outcome::Recording,
            ..rec(1, "half a sentence")
        };
        store.insert(&part).unwrap();
        drop(store);
        let h = History::start(dir.path());
        let e = &h.with(|s| s.list(10, 0)).unwrap()[0];
        assert_eq!(e.final_text, "half a sentence");
        assert_eq!(e.outcome, Outcome::Interrupted);
    }

    #[test]
    fn keeps_the_newest_500() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open(&dir.path().join(FILE_NAME)).unwrap();
        for i in 0..u64::from(MAX_ROWS) + 5 {
            store.insert(&rec(i, &format!("n{i}"))).unwrap();
        }
        let rows = store.list(1000, 0).unwrap();
        assert_eq!(rows.len(), MAX_ROWS as usize);
        assert_eq!(rows[0].final_text, "n504");
        assert_eq!(rows[499].final_text, "n5");
    }

    #[test]
    fn deleted_text_is_gone_from_disk() {
        let dir = tempfile::tempdir().unwrap();
        let h = History::start(dir.path());
        let id = h.save_and_wait(rec(1, "SecretAlpha"), WAIT).unwrap();
        h.save_and_wait(rec(2, "SecretBeta"), WAIT).unwrap();
        assert!(contains(&bytes_on_disk(dir.path()), "SecretAlpha"));
        h.with(|s| s.delete(id)).unwrap();
        assert_eq!(texts(&h), ["SecretBeta"]);
        assert!(!contains(&bytes_on_disk(dir.path()), "SecretAlpha"));
        h.clear().unwrap();
        assert!(texts(&h).is_empty());
        assert!(!contains(&bytes_on_disk(dir.path()), "SecretBeta"));
    }

    #[test]
    fn a_row_deleted_while_dictating_stays_deleted() {
        let dir = tempfile::tempdir().unwrap();
        let h = History::start(dir.path());
        let id = h.save_and_wait(rec(1, "one"), WAIT).unwrap();
        h.with(|s| s.delete(id)).unwrap();
        h.save_and_wait(rec(1, "one two"), WAIT).unwrap();
        assert!(texts(&h).is_empty());
        h.save_and_wait(rec(2, "next"), WAIT).unwrap();
        assert_eq!(texts(&h), ["next"]);
    }

    #[test]
    fn a_damaged_file_is_set_aside() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join(FILE_NAME),
            "not a database at all".repeat(99),
        )
        .unwrap();
        let h = History::start(dir.path());
        assert!(h.save_and_wait(rec(1, "works"), WAIT).is_some());
        assert!(dir.path().join("history.db.bak").exists());
        h.clear().unwrap();
        assert!(!dir.path().join("history.db.bak").exists());
    }

    #[test]
    fn without_a_store_saving_gives_up_quickly() {
        let h = History::with_store(Path::new(""), None);
        let t = std::time::Instant::now();
        assert_eq!(h.save_and_wait(rec(1, "x"), WAIT), None);
        assert!(t.elapsed() < WAIT);
        assert!(h.with(|s| s.list(1, 0)).is_err());
    }

    /// What a save costs the dictation worker, with a full history and long texts:
    /// cargo test --release --lib history_save_cost -- --ignored --nocapture
    #[test]
    #[ignore = "a measurement"]
    fn history_save_cost() {
        let dir = tempfile::tempdir().unwrap();
        let h = History::start(dir.path());
        let text = "a word or two ".repeat(150);
        for i in 0..u64::from(MAX_ROWS) {
            h.save(rec(i, &text));
        }
        h.save_and_wait(rec(9999, &text), WAIT).unwrap();
        let mut queued = Vec::new();
        let mut waited = Vec::new();
        for i in 0..300 {
            let t = std::time::Instant::now();
            h.save(rec(10_000 + i, &text));
            queued.push(t.elapsed().as_micros());
            std::thread::sleep(Duration::from_millis(20));
            let t = std::time::Instant::now();
            h.save_and_wait(rec(10_000 + i, &text), WAIT).unwrap();
            waited.push(t.elapsed().as_micros());
        }
        for (name, v) in [("queue only", &mut queued), ("save and wait", &mut waited)] {
            v.sort_unstable();
            println!(
                "{name}: median {} µs, p99 {} µs, max {} µs",
                v[150], v[297], v[299]
            );
        }
    }
}

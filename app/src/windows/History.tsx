// Past dictations: search, copy, paste again, delete, and "Fix a word": correct the text, check what
// would be learned from it, confirm. Nothing is learned without that confirmation.
import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { api, events, type Fix, type HistoryEntry, type Outcome } from "../api";

/** Matches MAX_ROWS in history.rs. */
const MAX_ROWS = 500;

const OUTCOMES: Record<Outcome, string | null> = {
  inserted: null,
  recording: "Recording…",
  cancelled: "Cancelled, not typed",
  clipboard: "Not typed, was copied",
  interrupted: "Interrupted",
};

const seconds = (ms: number) => `${(ms / 1000).toFixed(1)} s`;

function when(ms: number): string {
  const d = new Date(ms);
  const time = d.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
  const today = new Date();
  if (d.toDateString() === today.toDateString()) return `Today ${time}`;
  today.setDate(today.getDate() - 1);
  if (d.toDateString() === today.toDateString()) return `Yesterday ${time}`;
  return `${d.toLocaleDateString()} ${time}`;
}

/** A button that asks once more before it deletes something. */
function ConfirmButton(props: { label: string; question: string; onConfirm: () => void }) {
  const [asking, setAsking] = useState(false);
  if (!asking) {
    return (
      <button className="secondary small" onClick={() => setAsking(true)}>
        {props.label}
      </button>
    );
  }
  return (
    <span className="confirm">
      {props.question}
      <button
        className="danger small"
        onClick={() => {
          setAsking(false);
          props.onConfirm();
        }}
      >
        Delete
      </button>
      <button className="secondary small" autoFocus onClick={() => setAsking(false)}>
        Keep
      </button>
    </span>
  );
}

function FixRow(props: { fix: Fix; checked: boolean; onChange: (on: boolean) => void }) {
  const { fix } = props;
  const blocked = fix.kind === "blocked";
  const notes = [
    fix.note,
    fix.seen_in > 0 &&
      `Also in ${fix.seen_in} other dictation${fix.seen_in === 1 ? "" : "s"}: only accept it if "${fix.heard}" is wrong there too.`,
  ].filter(Boolean);
  return (
    <li className={blocked ? "blocked" : undefined}>
      <label>
        <input
          type="checkbox"
          checked={props.checked}
          disabled={blocked}
          onChange={(e) => props.onChange(e.target.checked)}
        />
        <span>
          <s>{fix.heard}</s> → <strong>{fix.meant}</strong>
          {blocked && " (not learned)"}
          {notes.map((n) => (
            <small key={String(n)}>{n}</small>
          ))}
        </span>
      </label>
    </li>
  );
}

/** Correct the text, then confirm what to remember. */
function Editor(props: { entry: HistoryEntry; onDone: (message?: string) => void }) {
  const { entry, onDone } = props;
  const [text, setText] = useState(entry.final_text);
  const [fixes, setFixes] = useState<Fix[] | null>(null);
  const [accepted, setAccepted] = useState<Set<number>>(new Set());
  const [error, setError] = useState<string>();
  const [busy, setBusy] = useState(false);

  const run = async (work: () => Promise<void>) => {
    setBusy(true);
    setError(undefined);
    try {
      await work();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  };

  const save = (chosen: Fix[]) =>
    run(async () => {
      const pairs = chosen.map(({ heard, meant }) => ({ heard, meant }));
      await api.learnFix(entry.id, text, pairs);
      onDone(
        chosen.length
          ? `Learned: ${chosen.map((f) => `${f.heard} → ${f.meant}`).join(", ")}. Used from the next dictation on.`
          : "Text corrected. Nothing new was learned.",
      );
    });

  const check = () =>
    run(async () => {
      const found = await api.previewFix(entry.id, text);
      setFixes(found);
      setAccepted(new Set(found.flatMap((f, i) => (f.recommended && f.kind !== "blocked" ? [i] : []))));
    });

  const toggle = (i: number, on: boolean) => {
    const next = new Set(accepted);
    if (on) next.add(i);
    else next.delete(i);
    setAccepted(next);
  };

  return (
    <div className="editor">
      <textarea
        aria-label="Corrected text"
        autoFocus
        rows={Math.min(10, Math.max(3, Math.ceil(text.length / 70)))}
        value={text}
        onChange={(e) => {
          setText(e.target.value);
          setFixes(null);
        }}
      />
      {fixes === null ? (
        <div className="row-actions">
          <button className="small" disabled={busy || !text.trim() || text === entry.final_text} onClick={check}>
            Next: check the fix
          </button>
          <button className="secondary small" onClick={() => onDone()}>
            Cancel
          </button>
          <span className="muted">Correct the wrong word, leave the rest.</span>
        </div>
      ) : (
        <>
          <p className="ask">
            {fixes.some((f) => f.kind !== "blocked")
              ? "Remember this for the next dictations?"
              : "There is nothing here to remember. You can still save the corrected text."}
          </p>
          <ul className="fixes">
            {fixes.map((f, i) => (
              <FixRow key={i} fix={f} checked={accepted.has(i)} onChange={(on) => toggle(i, on)} />
            ))}
          </ul>
          <div className="row-actions">
            <button className="small" disabled={busy} onClick={() => save(fixes.filter((_, i) => accepted.has(i)))}>
              {accepted.size > 0 ? "Save & learn" : "Save the text only"}
            </button>
            <button className="secondary small" onClick={() => setFixes(null)}>
              Back
            </button>
          </div>
        </>
      )}
      {error && <p className="status error">{error}</p>}
    </div>
  );
}

function Badge({ children }: { children: ReactNode }) {
  return <span className="badge">{children}</span>;
}

export function History() {
  const [items, setItems] = useState<HistoryEntry[] | null>(null);
  const [historyOn, setHistoryOn] = useState(true);
  const [query, setQuery] = useState("");
  const [editing, setEditing] = useState<number | null>(null);
  const [copied, setCopied] = useState<number | null>(null);
  const [status, setStatus] = useState<{ error: boolean; text: string }>();
  const copiedTimer = useRef<number>(undefined);

  const load = useCallback(() => {
    api
      .getHistory(MAX_ROWS, 0)
      .then(setItems)
      .catch((e) => setStatus({ error: true, text: String(e) }));
    api
      .getSettings()
      .then((s) => setHistoryOn(s.history_on))
      .catch(() => undefined);
  }, []);

  useEffect(() => {
    load();
    const subs = [
      events.onTranscriptReady(load),
      events.onHistoryChanged(load),
      events.onSettingsChanged(load),
    ];
    return () => {
      subs.forEach((s) => s.then((f) => f()));
    };
  }, [load]);

  const shown = useMemo(() => {
    const q = query.trim().toLowerCase();
    if (!q) return items ?? [];
    return (items ?? []).filter(
      (h) => h.final_text.toLowerCase().includes(q) || h.target_app.toLowerCase().includes(q),
    );
  }, [items, query]);

  const attempt = async (work: () => Promise<void>) => {
    setStatus(undefined);
    try {
      await work();
    } catch (e) {
      setStatus({ error: true, text: String(e) });
    }
  };

  const copy = (id: number) =>
    attempt(async () => {
      await api.copyHistory(id);
      setCopied(id);
      window.clearTimeout(copiedTimer.current);
      copiedTimer.current = window.setTimeout(() => setCopied(null), 1500);
    });

  const switchHistory = (on: boolean) =>
    attempt(async () => {
      await api.saveSettings({ ...(await api.getSettings()), history_on: on });
      setHistoryOn(on);
    });

  return (
    <main className="page history-page">
      <header className="title-row">
        <h1>History</h1>
        <button className="secondary" onClick={() => api.showWindow("settings")}>
          Settings
        </button>
      </header>
      <div className="toolbar">
        <input
          type="search"
          aria-label="Search"
          placeholder="Search text or app"
          value={query}
          onChange={(e) => setQuery(e.target.value)}
        />
        <label className="check">
          <input type="checkbox" checked={historyOn} onChange={(e) => switchHistory(e.target.checked)} />
          Save new dictations
        </label>
        {items && items.length > 0 && (
          <ConfirmButton
            label="Clear all"
            question={`Delete all ${items.length}? This can't be undone.`}
            onConfirm={() => attempt(() => api.clearHistory())}
          />
        )}
      </div>
      <p className="muted">
        {historyOn
          ? "The last 500 dictations, stored only on this PC."
          : "History is off: new dictations are not saved. Older ones stay until you delete them."}
      </p>
      {status && (
        <p role="status" className={`status ${status.error ? "error" : "saved"}`}>
          {status.text}
        </p>
      )}
      {items === null && !status && <p>Loading…</p>}
      {items?.length === 0 && <p className="muted">No dictations yet.</p>}
      {items && items.length > 0 && shown.length === 0 && <p className="muted">Nothing found.</p>}
      <ul className="history">
        {shown.map((h) => (
          <li key={h.id}>
            <div className="meta">
              <time>{when(h.created_at)}</time>
              {h.target_app && <Badge>{h.target_app}</Badge>}
              <Badge>
                {seconds(h.audio_ms)} spoken{h.ms_total > 0 && `, ${h.ms_total} ms to text`}
              </Badge>
              {OUTCOMES[h.outcome] && <Badge>{OUTCOMES[h.outcome]}</Badge>}
            </div>
            {editing === h.id ? (
              <Editor
                entry={h}
                onDone={(message) => {
                  setEditing(null);
                  if (message) setStatus({ error: false, text: message });
                }}
              />
            ) : (
              <>
                <p className="text">{h.final_text}</p>
                {h.outcome !== "recording" && (
                  <div className="row-actions">
                    <button className="secondary small" onClick={() => copy(h.id)}>
                      {copied === h.id ? "Copied" : "Copy"}
                    </button>
                    <button
                      className="secondary small"
                      title="Pastes into the window you used before this one"
                      onClick={() => attempt(() => api.repaste(h.id))}
                    >
                      Paste again
                    </button>
                    <button className="secondary small" onClick={() => setEditing(h.id)}>
                      Fix a word
                    </button>
                    <ConfirmButton
                      label="Delete"
                      question="Delete this one?"
                      onConfirm={() => attempt(() => api.deleteHistory(h.id))}
                    />
                  </div>
                )}
              </>
            )}
          </li>
        ))}
      </ul>
    </main>
  );
}

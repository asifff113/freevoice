// Minimal settings form to prove the settings round trip. The full Settings UI is T11.
import { useEffect, useState } from "react";
import { api, events, type DictEntry, type ModelInfo, type Settings as SettingsT } from "../api";

type Status = { kind: "idle" | "saved" | "error"; text?: string };

/** One term per line (commas also split). */
function parseWords(text: string): string[] {
  return text
    .split(/[\n,]/)
    .map((w) => w.trim())
    .filter((w) => w.length > 0);
}

/** "from -> to" (or "from → to") per line. Lines without an arrow are ignored. */
function parseReplacements(text: string): DictEntry[] {
  return text.split("\n").flatMap((line) => {
    const m = line.match(/^(.+?)\s*(?:->|→)\s*(.+)$/);
    if (!m) return [];
    const from = m[1].trim();
    const to = m[2].trim();
    return from && to ? [{ from, to, require_nearby: [] }] : [];
  });
}

const formatReplacements = (dict: DictEntry[]) =>
  dict
    .filter((d) => d.require_nearby.length === 0)
    .map((d) => `${d.from} -> ${d.to}`)
    .join("\n");

/** Add the lines of `saved` that `shown` doesn't have, so text being edited here is kept. */
function addMissingLines(shown: string, saved: string): string {
  const have = new Set(shown.split("\n").map((l) => l.trim()));
  const missing = saved.split("\n").filter((l) => l.trim() && !have.has(l.trim()));
  return missing.length ? [shown.trimEnd(), ...missing].filter(Boolean).join("\n") : shown;
}

export function Settings() {
  const [settings, setSettings] = useState<SettingsT | null>(null);
  const [models, setModels] = useState<ModelInfo[]>([]);
  const [status, setStatus] = useState<Status>({ kind: "idle" });
  // Raw text of the two word boxes, so typing a new line isn't undone by parsing.
  const [wordsText, setWordsText] = useState("");
  const [replText, setReplText] = useState("");

  useEffect(() => {
    api
      .getSettings()
      .then((s) => {
        setSettings(s);
        setWordsText(s.vocabulary.join("\n"));
        setReplText(formatReplacements(s.dictionary));
      })
      .catch((e) => setStatus({ kind: "error", text: String(e) }));
    api.listModels().then(setModels).catch(() => setModels([]));
  }, []);

  // The History window can add words and switch the history off. Take those over, so saving here
  // later doesn't undo them.
  useEffect(() => {
    const sub = events.onSettingsChanged(() => {
      api
        .getSettings()
        .then((s) => {
          setSettings((cur) => cur && { ...cur, dictionary: s.dictionary, history_on: s.history_on });
          setWordsText((t) => addMissingLines(t, s.vocabulary.join("\n")));
          setReplText((t) => addMissingLines(t, formatReplacements(s.dictionary)));
        })
        .catch(() => undefined);
    });
    return () => {
      sub.then((f) => f());
    };
  }, []);

  if (!settings) {
    return <main className="page">{status.kind === "error" ? status.text : "Loading\u2026"}</main>;
  }

  const set = <K extends keyof SettingsT>(key: K, value: SettingsT[K]) => {
    setSettings({ ...settings, [key]: value });
    setStatus({ kind: "idle" });
  };

  const save = async () => {
    // Context rules (require_nearby) have no editor yet: keep them as they are.
    const kept = settings.dictionary.filter((d) => d.require_nearby.length > 0);
    const next: SettingsT = {
      ...settings,
      vocabulary: parseWords(wordsText),
      dictionary: [...parseReplacements(replText), ...kept],
    };
    try {
      await api.saveSettings(next);
      setSettings(next);
      setStatus({ kind: "saved", text: "Saved" });
    } catch (e) {
      setStatus({ kind: "error", text: String(e) });
    }
  };

  const checkbox = (key: keyof SettingsT, label: string) => (
    <label className="check">
      <input
        type="checkbox"
        checked={settings[key] as boolean}
        onChange={(e) => set(key, e.target.checked as never)}
      />
      {label}
    </label>
  );

  return (
    <main className="page">
      <h1>Settings</h1>

      <section>
        <h2>Hotkey</h2>
        <label className="field">
          Key
          <input value={settings.hotkey} onChange={(e) => set("hotkey", e.target.value)} />
        </label>
        <label className="field">
          Mode
          <select
            value={settings.hotkey_mode}
            onChange={(e) => set("hotkey_mode", e.target.value as SettingsT["hotkey_mode"])}
          >
            <option value="hold">Hold to talk (or tap for hands-free)</option>
            <option value="toggle">Tap to start, tap to stop</option>
          </select>
        </label>
        <label className="field">
          Auto-stop after silence
          <select
            value={settings.auto_stop_silence_secs}
            onChange={(e) => set("auto_stop_silence_secs", Number(e.target.value))}
          >
            {![0, 60, 120, 180, 300].includes(settings.auto_stop_silence_secs) && (
              <option value={settings.auto_stop_silence_secs}>
                Custom ({settings.auto_stop_silence_secs} s)
              </option>
            )}
            <option value={60}>1 minute</option>
            <option value={120}>2 minutes (default)</option>
            <option value={180}>3 minutes</option>
            <option value={300}>5 minutes</option>
            <option value={0}>Off (10 min max limit)</option>
          </select>
        </label>
      </section>

      <section>
        <h2>Output</h2>
        <label className="field">
          When to insert text
          <select
            value={settings.delivery_mode}
            onChange={(e) => set("delivery_mode", e.target.value as SettingsT["delivery_mode"])}
          >
            <option value="live">Live while speaking (default)</option>
            <option value="paste_on_stop">When finished speaking (most accurate)</option>
          </select>
        </label>
        <label className="field">
          Insert text by
          <select
            value={settings.insert_mode}
            onChange={(e) => set("insert_mode", e.target.value as SettingsT["insert_mode"])}
          >
            <option value="paste">Pasting (fast)</option>
            <option value="type">Typing (for apps that block paste)</option>
          </select>
        </label>
        {checkbox("add_trailing_space", "Add a space after the text")}
        {checkbox("commands_on", 'Spoken commands ("new line", "full stop")')}
        {checkbox("remove_fillers", "Remove fillers (um, uh)")}
      </section>

      <section>
        <h2>My words</h2>
        {checkbox("default_pack_on", "Built-in AI & developer vocabulary")}
        <label className="field">
          Names and terms to spell exactly like this, one per line (e.g. ChatGPT, Astra)
          <textarea
            rows={5}
            value={wordsText}
            onChange={(e) => {
              setWordsText(e.target.value);
              setStatus({ kind: "idle" });
            }}
          />
        </label>
        <label className="field">
          Replacements, one per line (e.g. estra -&gt; Astra)
          <textarea
            rows={4}
            value={replText}
            onChange={(e) => {
              setReplText(e.target.value);
              setStatus({ kind: "idle" });
            }}
          />
        </label>
      </section>

      <section>
        <h2>Speech model</h2>
        <label className="field">
          Model
          <select value={settings.model_id} onChange={(e) => set("model_id", e.target.value)}>
            {models.map((m) => (
              <option key={m.id} value={m.id}>
                {m.name} ({m.size_mb} MB{m.installed ? "" : ", not downloaded"})
              </option>
            ))}
          </select>
        </label>
        <label className="field">
          CPU threads
          <input
            type="number"
            min={1}
            max={32}
            value={settings.threads}
            onChange={(e) => set("threads", Number(e.target.value))}
          />
        </label>
        <label className="field">
          Unload model after (minutes idle, 0 = never)
          <input
            type="number"
            min={0}
            max={1440}
            value={settings.unload_after_minutes}
            onChange={(e) => set("unload_after_minutes", Number(e.target.value))}
          />
        </label>
      </section>

      <section>
        <h2>General</h2>
        {checkbox("keep_mic_warm", "Keep microphone ready (first word never cut off)")}
        {checkbox("start_with_windows", "Start with Windows")}
        {checkbox("history_on", "Keep a history of dictations (the last 500, only on this PC)")}
      </section>

      <footer className="actions">
        <button onClick={save}>Save</button>
        {status.text && <span className={`status ${status.kind}`}>{status.text}</span>}
        <button className="secondary push-right" onClick={() => api.showWindow("history")}>
          History
        </button>
      </footer>
    </main>
  );
}

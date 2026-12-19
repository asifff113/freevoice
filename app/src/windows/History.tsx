// Placeholder history list. Full History window with search and "learn this fix" is T12.
import { useEffect, useState } from "react";
import { api, type HistoryEntry } from "../api";

export function History() {
  const [items, setItems] = useState<HistoryEntry[] | null>(null);
  const [error, setError] = useState<string>();

  useEffect(() => {
    api.getHistory(100, 0).then(setItems).catch((e) => setError(String(e)));
  }, []);

  return (
    <main className="page">
      <header className="title-row">
        <h1>History</h1>
        <button className="secondary" onClick={() => api.showWindow("settings")}>
          Settings
        </button>
      </header>
      {error && <p className="status error">{error}</p>}
      {items === null && !error && <p>Loading…</p>}
      {items?.length === 0 && <p className="muted">No dictations yet.</p>}
      <ul className="history">
        {items?.map((h) => (
          <li key={h.id}>
            <time>{new Date(h.created_at).toLocaleString()}</time>
            <p>{h.final_text}</p>
          </li>
        ))}
      </ul>
    </main>
  );
}

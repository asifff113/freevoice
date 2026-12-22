// Typed wrappers for the Rust commands and events. Names are a contract: docs/ARCHITECTURE.md §5.
// Keep these types in sync with app/src-tauri/src/settings.rs and ipc.rs.
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

export type HotkeyMode = "hold" | "toggle";
export type InsertMode = "paste" | "type";
/** When text goes in: typed live while speaking (default) or pasted once on stop. */
export type DeliveryMode = "live" | "paste_on_stop";
export type LlmProvider = "off" | "ollama" | "claude";
export type LlmMode = "light" | "prompt";
/** What to do with the period at the end of an utterance. */
export type TrailingPeriodMode = "auto" | "always" | "never";

export interface DictEntry {
  from: string;
  to: string;
  require_nearby: string[];
}

export interface LlmConfig {
  provider: LlmProvider;
  model: string;
  mode: LlmMode;
}

export interface Settings {
  hotkey: string;
  hotkey_mode: HotkeyMode;
  auto_stop_silence_secs: number;
  mic_id: string | null;
  keep_mic_warm: boolean;
  model_id: string;
  threads: number;
  unload_after_minutes: number;
  insert_mode: InsertMode;
  delivery_mode: DeliveryMode;
  add_trailing_space: boolean;
  commands_on: boolean;
  remove_fillers: boolean;
  dictionary: DictEntry[];
  /** "My words": terms to spell exactly like this; hotwords for the engine too. */
  vocabulary: string[];
  /** Built-in AI & developer vocabulary and sound-alike rules (~120 terms). */
  default_pack_on: boolean;
  llm: LlmConfig;
  start_with_windows: boolean;
  /** What to do with the period at the end of an utterance. */
  trailing_period: TrailingPeriodMode;
}

export interface MicInfo {
  id: string;
  name: string;
  is_default: boolean;
}

export interface ModelInfo {
  id: string;
  name: string;
  size_mb: number;
  language: string;
  needs_gpu: boolean;
  installed: boolean;
}

export interface HistoryEntry {
  id: number;
  created_at: number;
  raw_text: string;
  final_text: string;
  engine: string;
  audio_ms: number;
  ms_transcribe: number;
  ms_total: number;
  target_app: string;
}

export interface MicTest {
  peak_dbfs: number;
  speech_rms_dbfs: number;
  clipping: boolean;
  too_quiet: boolean;
}

export type DictationState = "idle" | "recording" | "finishing" | { error: string };

export const api = {
  getSettings: () => invoke<Settings>("get_settings"),
  saveSettings: (settings: Settings) => invoke<void>("save_settings", { settings }),
  listMics: () => invoke<MicInfo[]>("list_mics"),
  listModels: () => invoke<ModelInfo[]>("list_models"),
  downloadModel: (id: string) => invoke<void>("download_model", { id }),
  getHistory: (limit: number, offset: number) => invoke<HistoryEntry[]>("get_history", { limit, offset }),
  repaste: (id: number) => invoke<void>("repaste", { id }),
  learnFix: (id: number, correctedText: string) => invoke<void>("learn_fix", { id, correctedText }),
  testMic: () => invoke<MicTest>("test_mic"),
  showWindow: (label: "settings" | "history") => invoke<void>("show_window", { label }),
};

export const events = {
  onStateChanged: (cb: (p: { state: DictationState }) => void): Promise<UnlistenFn> =>
    listen<{ state: DictationState }>("state_changed", (e) => cb(e.payload)),
  onTranscriptPartial: (cb: (p: { final_text: string; partial_text: string }) => void): Promise<UnlistenFn> =>
    listen<{ final_text: string; partial_text: string }>("transcript_partial", (e) => cb(e.payload)),
  onMicLevel: (cb: (p: { rms: number }) => void): Promise<UnlistenFn> =>
    listen<{ rms: number }>("mic_level", (e) => cb(e.payload)),
  onTranscriptReady: (cb: (p: { id: number; text: string; ms_total: number }) => void): Promise<UnlistenFn> =>
    listen<{ id: number; text: string; ms_total: number }>("transcript_ready", (e) => cb(e.payload)),
  onModelDownloadProgress: (cb: (p: { id: string; bytes: number; total: number }) => void): Promise<UnlistenFn> =>
    listen<{ id: string; bytes: number; total: number }>("model_download_progress", (e) => cb(e.payload)),
  onError: (cb: (p: { message: string }) => void): Promise<UnlistenFn> =>
    listen<{ message: string }>("error", (e) => cb(e.payload)),
};

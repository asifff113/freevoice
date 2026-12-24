//! User settings, stored as JSON in %APPDATA%\FreeVoice\settings.json.
//! API keys never go here: they live in Windows Credential Manager (T13).

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::engine::models::DEFAULT_MODEL_ID;
use crate::hotkey::HotkeyMode;
use crate::output::inserter::InsertMode;
use crate::postprocess::LlmConfig;
use crate::postprocess::TrailingPeriodMode;

pub const FILE_NAME: &str = "settings.json";
const APP_DIR: &str = "FreeVoice";

/// %APPDATA%\FreeVoice (settings, logs, history). Models go to %LOCALAPPDATA% (T06).
pub fn app_data_dir() -> anyhow::Result<PathBuf> {
    let base = std::env::var_os("APPDATA")
        .or_else(|| std::env::var_os("XDG_CONFIG_HOME"))
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        .ok_or_else(|| anyhow::anyhow!("cannot find the APPDATA folder"))?;
    Ok(base.join(APP_DIR))
}

/// One dictionary entry: replace `from` with `to` (whole words, case-insensitive). See T10.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct DictEntry {
    pub from: String,
    pub to: String,
    /// Only replace when one of these words is nearby (e.g. "jason" → "JSON" only near "API").
    pub require_nearby: Vec<String>,
}

/// When dictated text goes into the focused window (T09-v2). Live is the default: the owner
/// chose live typing on 2026-12-20 (context/DECISIONS.md).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum DeliveryMode {
    /// Type committed words live into the focused window while speaking.
    #[default]
    Live,
    /// Transcribe segments in the background and paste the cleaned text on stop (most accurate).
    PasteOnStop,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// e.g. "Ctrl+Win", "F8", "Ctrl+Shift+Space" (parsed by T04)
    pub hotkey: String,
    pub hotkey_mode: HotkeyMode,
    /// Automatically stop recording after this many seconds of continuous silence (0 = off).
    pub auto_stop_silence_secs: u32,
    /// None = Windows default microphone
    pub mic_id: Option<String>,
    /// Keep the mic stream open so the first word is never cut (shows the "mic in use" icon).
    pub keep_mic_warm: bool,
    pub model_id: String,
    pub threads: u32,
    /// Unload the speech model after this many idle minutes (0 = never).
    pub unload_after_minutes: u32,
    pub insert_mode: InsertMode,
    /// Type words while speaking (default) or paste everything once on stop.
    pub delivery_mode: DeliveryMode,
    pub add_trailing_space: bool,
    /// "new line", "full stop", ...
    pub commands_on: bool,
    pub remove_fillers: bool,
    pub dictionary: Vec<DictEntry>,
    /// "My words": names and terms to spell exactly like this ("ChatGPT", "Astra"). Each is a
    /// hotword for the engine and a dictionary entry that fixes its case and spacing ("chat GPT").
    pub vocabulary: Vec<String>,
    /// Built-in Vibe-Coding & AI vocabulary and sound-alike rules (~120 terms).
    pub default_pack_on: bool,
    pub llm: LlmConfig,
    pub start_with_windows: bool,
    /// What to do with the period at the end of an utterance (T17).
    pub trailing_period: TrailingPeriodMode,
    /// Keep past dictations in history.db on this PC (T12).
    pub history_on: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            hotkey: "Win+Space".into(),
            hotkey_mode: HotkeyMode::Hold,
            auto_stop_silence_secs: 120,
            mic_id: None,
            keep_mic_warm: true,
            model_id: DEFAULT_MODEL_ID.into(),
            threads: 4,
            unload_after_minutes: 10,
            insert_mode: InsertMode::Paste,
            delivery_mode: DeliveryMode::Live,
            add_trailing_space: true,
            commands_on: true,
            remove_fillers: true,
            dictionary: Vec::new(),
            vocabulary: Vec::new(),
            default_pack_on: true,
            llm: LlmConfig::default(),
            start_with_windows: false,
            trailing_period: TrailingPeriodMode::default(),
            history_on: true,
        }
    }
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum SettingsError {
    #[error("hotkey must not be empty")]
    EmptyHotkey,
    #[error("hotkey '{0}': {1}")]
    BadHotkey(String, String),
    #[error("auto_stop_silence_secs must be at most 3600, got {0}")]
    SilenceTimeout(u32),
    #[error("threads must be between 1 and 32, got {0}")]
    Threads(u32),
    #[error("unload_after_minutes must be at most 1440, got {0}")]
    UnloadMinutes(u32),
    #[error("dictionary entry {0} has an empty 'from'")]
    EmptyDictFrom(usize),
    #[error("at most {MAX_VOCABULARY} words in 'My words', got {0}")]
    TooManyWords(usize),
}

/// More hotwords barely slow decoding (60 terms cost nothing measurable), but keep the list sane.
pub const MAX_VOCABULARY: usize = 500;

impl Settings {
    pub fn validate(&self) -> Result<(), SettingsError> {
        if self.hotkey.trim().is_empty() {
            return Err(SettingsError::EmptyHotkey);
        }
        if let Err(e) = crate::hotkey::spec::HotkeySpec::parse(&self.hotkey) {
            return Err(SettingsError::BadHotkey(self.hotkey.clone(), e.to_string()));
        }
        if self.auto_stop_silence_secs > 3600 {
            return Err(SettingsError::SilenceTimeout(self.auto_stop_silence_secs));
        }
        if !(1..=32).contains(&self.threads) {
            return Err(SettingsError::Threads(self.threads));
        }
        if self.unload_after_minutes > 1440 {
            return Err(SettingsError::UnloadMinutes(self.unload_after_minutes));
        }
        if let Some(i) = self
            .dictionary
            .iter()
            .position(|e| e.from.trim().is_empty())
        {
            return Err(SettingsError::EmptyDictFrom(i));
        }
        if self.vocabulary.len() > MAX_VOCABULARY {
            return Err(SettingsError::TooManyWords(self.vocabulary.len()));
        }
        Ok(())
    }

    /// "My words" without blanks and duplicates (case-insensitive; the first spelling wins).
    fn words(&self) -> Vec<&str> {
        let mut out: Vec<&str> = Vec::new();
        for w in self.vocabulary.iter().map(|w| w.trim()) {
            if !w.is_empty() && !out.iter().any(|o| o.eq_ignore_ascii_case(w)) {
                out.push(w);
            }
        }
        out
    }

    /// Hotwords for the engine: "My words", every dictionary `to` that is safe as one, and (when `default_pack_on`
    /// is true) the built-in Vibe-Coding & AI vocabulary and rule targets.
    pub fn hotwords(&self) -> Vec<String> {
        let mut out: Vec<String> = self.words().into_iter().map(String::from).collect();
        let mut push_unique = |term: &str| {
            let t = term.trim();
            if !t.is_empty() && !out.iter().any(|o| o.eq_ignore_ascii_case(t)) {
                out.push(t.to_string());
            }
        };
        for e in &self.dictionary {
            // A short or everyday target ("zip file") would be heard where it wasn't said (T22).
            if crate::learn::hotword_safe(&e.to) {
                push_unique(&e.to);
            }
        }
        if self.default_pack_on {
            for &term in crate::postprocess::defaults::vocabulary() {
                push_unique(term);
            }
            for r in crate::postprocess::defaults::rules() {
                push_unique(&r.to);
            }
        }
        out
    }

    /// Post-processing settings. User dictionary entries and "My words" come first (so they
    /// override defaults). Entries with `require_nearby` go to `context_rules`. When
    /// `default_pack_on` is true, built-in Vibe-Coding vocabulary and rules are appended
    /// (deduplicated case-insensitively and skipping any rule shadowed by a user entry).
    pub fn post_ctx(&self) -> crate::postprocess::PostCtx {
        use crate::postprocess::dictionary::key_of;
        use crate::postprocess::ContextRule;
        use std::collections::HashSet;

        let mut user_rule_keys: HashSet<String> = HashSet::new();
        let mut dictionary: Vec<(String, String)> = Vec::new();
        let mut context_rules: Vec<ContextRule> = Vec::new();
        let mut dict_keys: HashSet<String> = HashSet::new();

        for e in &self.dictionary {
            let k = key_of(&e.from);
            if !k.is_empty() {
                user_rule_keys.insert(k.clone());
            }
            if e.require_nearby.is_empty() {
                dictionary.push((e.from.clone(), e.to.clone()));
                dict_keys.insert(k);
            } else {
                context_rules.push(ContextRule {
                    from: e.from.clone(),
                    to: e.to.clone(),
                    require_nearby: e.require_nearby.clone(),
                });
            }
        }

        let mut vocabulary: Vec<String> = Vec::new();
        for w in self.words() {
            vocabulary.push(w.to_string());
            let k = key_of(w);
            if dict_keys.insert(k) {
                dictionary.push((w.to_string(), w.to_string()));
            }
        }

        if self.default_pack_on {
            for &term in crate::postprocess::defaults::vocabulary() {
                if !vocabulary.iter().any(|v| v.eq_ignore_ascii_case(term)) {
                    vocabulary.push(term.to_string());
                }
                let k = key_of(term);
                if !user_rule_keys.contains(&k) && dict_keys.insert(k) {
                    dictionary.push((term.to_string(), term.to_string()));
                }
            }
            for r in crate::postprocess::defaults::rules() {
                let k = key_of(&r.from);
                if user_rule_keys.contains(&k) {
                    continue;
                }
                if r.require_nearby.is_empty() {
                    if dict_keys.insert(k) {
                        dictionary.push((r.from, r.to));
                    }
                } else {
                    context_rules.push(r);
                }
            }
        }

        crate::postprocess::PostCtx {
            dictionary,
            context_rules,
            vocabulary,
            prev_text: None,
            commands_on: self.commands_on,
            remove_fillers: self.remove_fillers,
            llm: (self.llm.provider != crate::postprocess::LlmProvider::Off)
                .then(|| self.llm.clone()),
            trailing_period: self.trailing_period,
            at_end: false,
        }
    }

    /// Load from `dir/settings.json`. Never fails: a missing file gives defaults; a broken or invalid
    /// file is renamed to settings.json.bak (so nothing the user wrote is lost) and defaults are used.
    pub fn load(dir: &Path) -> Settings {
        let path = dir.join(FILE_NAME);
        let text = match fs::read_to_string(&path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Settings::default(),
            Err(e) => {
                tracing::warn!("cannot read {}: {e}; using defaults", path.display());
                return Settings::default();
            }
        };
        let parsed = serde_json::from_str::<Settings>(&text)
            .map_err(|e| e.to_string())
            .and_then(|s| s.validate().map(|_| s).map_err(|e| e.to_string()));
        match parsed {
            Ok(s) => s,
            Err(e) => {
                let backup = dir.join(format!("{FILE_NAME}.bak"));
                tracing::warn!(
                    "{} is invalid ({e}); moved it to {} and using defaults",
                    path.display(),
                    backup.display()
                );
                if let Err(err) = fs::rename(&path, &backup) {
                    tracing::warn!("could not back up broken settings: {err}");
                }
                Settings::default()
            }
        }
    }

    /// Validate, then write atomically (temp file + rename) so a crash never leaves half a file.
    pub fn save(&self, dir: &Path) -> anyhow::Result<()> {
        self.validate()?;
        fs::create_dir_all(dir)?;
        let tmp = dir.join(format!("{FILE_NAME}.tmp"));
        fs::write(&tmp, serde_json::to_string_pretty(self)?)?;
        fs::rename(&tmp, dir.join(FILE_NAME))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_file_gives_defaults() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(Settings::load(dir.path()), Settings::default());
    }

    #[test]
    fn round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let s = Settings {
            hotkey: "F8".into(),
            hotkey_mode: HotkeyMode::Toggle,
            insert_mode: InsertMode::Type,
            dictionary: vec![DictEntry {
                from: "cloud code".into(),
                to: "Claude Code".into(),
                require_nearby: vec![],
            }],
            ..Settings::default()
        };
        s.save(dir.path()).unwrap();
        assert_eq!(Settings::load(dir.path()), s);
        assert!(!dir.path().join("settings.json.tmp").exists());
    }

    #[test]
    fn partial_file_is_filled_with_defaults() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join(FILE_NAME),
            r#"{"hotkey":"F9","insert_mode":"type"}"#,
        )
        .unwrap();
        let s = Settings::load(dir.path());
        assert_eq!(s.hotkey, "F9");
        assert_eq!(s.insert_mode, InsertMode::Type);
        assert_eq!(s.threads, 4);
    }

    #[test]
    fn broken_file_is_backed_up() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(FILE_NAME), "{ not json").unwrap();
        assert_eq!(Settings::load(dir.path()), Settings::default());
        assert!(dir.path().join("settings.json.bak").exists());
        assert!(!dir.path().join(FILE_NAME).exists());
    }

    #[test]
    fn invalid_values_are_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let bad = Settings {
            threads: 0,
            ..Settings::default()
        };
        assert_eq!(bad.validate(), Err(SettingsError::Threads(0)));
        assert!(bad.save(dir.path()).is_err());
        let empty = Settings {
            hotkey: " ".into(),
            ..Settings::default()
        };
        assert_eq!(empty.validate(), Err(SettingsError::EmptyHotkey));
        let dict = Settings {
            dictionary: vec![DictEntry::default()],
            ..Settings::default()
        };
        assert_eq!(dict.validate(), Err(SettingsError::EmptyDictFrom(0)));
    }

    #[test]
    fn vocabulary_feeds_hotwords_and_dictionary() {
        let s = Settings {
            vocabulary: vec![
                "ChatGPT".into(),
                " Astra ".into(),
                "".into(),
                "chatgpt".into(),
            ],
            dictionary: vec![
                DictEntry {
                    from: "estra".into(),
                    to: "Astra".into(),
                    require_nearby: vec![],
                },
                DictEntry {
                    from: "cloud code".into(),
                    to: "Claude Code".into(),
                    require_nearby: vec![],
                },
                DictEntry {
                    from: "jason".into(),
                    to: "JSON".into(),
                    require_nearby: vec!["API".into()],
                },
            ],
            default_pack_on: false,
            ..Settings::default()
        };
        assert_eq!(
            s.hotwords(),
            vec!["ChatGPT", "Astra", "Claude Code", "JSON"]
        );
        let ctx = s.post_ctx();
        let pair = |a: &str, b: &str| (a.to_string(), b.to_string());
        assert_eq!(
            ctx.dictionary,
            vec![
                pair("estra", "Astra"),
                pair("cloud code", "Claude Code"),
                pair("ChatGPT", "ChatGPT"),
                pair("Astra", "Astra"),
            ]
        );
        assert_eq!(ctx.context_rules.len(), 1);
        assert_eq!(ctx.context_rules[0].from, "jason");
        assert_eq!(
            crate::postprocess::run_pipeline("Chat GPT Estra and chat GPT Astra", &ctx),
            "ChatGPT Astra and ChatGPT Astra"
        );
        let many = Settings {
            vocabulary: vec!["x".into(); MAX_VOCABULARY + 1],
            ..Settings::default()
        };
        assert_eq!(
            many.validate(),
            Err(SettingsError::TooManyWords(MAX_VOCABULARY + 1))
        );
    }

    #[test]
    fn default_pack_on_feeds_hotwords_and_post_ctx_and_round_trips() {
        assert!(Settings::default().default_pack_on);

        let dir = tempfile::tempdir().unwrap();
        let s = Settings {
            vocabulary: vec!["MyCustomTool".into(), "chatgpt".into()],
            dictionary: vec![DictEntry {
                from: "cloud".into(),
                to: "MyCloud".into(),
                require_nearby: vec![],
            }],
            default_pack_on: true,
            ..Settings::default()
        };
        s.save(dir.path()).unwrap();
        assert_eq!(Settings::load(dir.path()), s);

        let off = Settings {
            default_pack_on: false,
            ..s.clone()
        };
        off.save(dir.path()).unwrap();
        assert!(!Settings::load(dir.path()).default_pack_on);

        // User entries appear first, built-in pack is appended and deduplicated.
        let hw = s.hotwords();
        assert_eq!(hw[0], "MyCustomTool");
        assert_eq!(hw[1], "chatgpt");
        assert_eq!(hw[2], "MyCloud");
        assert!(hw.iter().any(|h| h == "DeepSeek Flash"));
        assert!(hw.iter().any(|h| h == "NVIDIA"));
        assert_eq!(
            hw.iter()
                .filter(|h| h.eq_ignore_ascii_case("chatgpt"))
                .count(),
            1
        );

        let ctx = s.post_ctx();
        assert!(ctx.vocabulary.iter().any(|v| v == "DeepSeek Flash"));
        assert!(ctx.context_rules.iter().any(|r| r.from == "pokemon"));
        // User rule for "cloud" shadows default "cloud" -> "Claude".
        assert!(!ctx.context_rules.iter().any(|r| r.from == "cloud"));
        assert_eq!(
            crate::postprocess::run_pipeline("ask the cloud model", &ctx),
            "ask the MyCloud model"
        );
    }

    #[test]
    fn json_uses_snake_case_enums() {
        let json = serde_json::to_value(Settings::default()).unwrap();
        assert_eq!(json["hotkey_mode"], "hold");
        assert_eq!(json["insert_mode"], "paste");
        assert_eq!(json["llm"]["provider"], "off");
    }

    #[test]
    fn delivery_mode_defaults_to_live_and_round_trips() {
        assert_eq!(Settings::default().delivery_mode, DeliveryMode::Live);
        let json = serde_json::to_value(Settings::default()).unwrap();
        assert_eq!(json["delivery_mode"], "live");

        // A settings file from before T09-v2 (no delivery_mode) loads as Live.
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(FILE_NAME), r#"{"hotkey":"F9"}"#).unwrap();
        assert_eq!(Settings::load(dir.path()).delivery_mode, DeliveryMode::Live);

        for mode in [DeliveryMode::PasteOnStop, DeliveryMode::Live] {
            let s = Settings {
                delivery_mode: mode,
                ..Settings::default()
            };
            s.save(dir.path()).unwrap();
            assert_eq!(Settings::load(dir.path()).delivery_mode, mode);
        }
        let text = fs::read_to_string(dir.path().join(FILE_NAME)).unwrap();
        assert!(text.contains(r#""delivery_mode": "live""#), "{text}");
        fs::write(
            dir.path().join(FILE_NAME),
            r#"{"delivery_mode":"paste_on_stop"}"#,
        )
        .unwrap();
        assert_eq!(
            Settings::load(dir.path()).delivery_mode,
            DeliveryMode::PasteOnStop
        );
    }

    #[test]
    fn auto_stop_silence_secs_defaults_validates_and_round_trips() {
        assert_eq!(Settings::default().auto_stop_silence_secs, 120);

        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(FILE_NAME), r#"{"hotkey":"F9"}"#).unwrap();
        assert_eq!(Settings::load(dir.path()).auto_stop_silence_secs, 120);

        for secs in [180, 0] {
            let s = Settings {
                auto_stop_silence_secs: secs,
                ..Settings::default()
            };
            s.save(dir.path()).unwrap();
            assert_eq!(Settings::load(dir.path()).auto_stop_silence_secs, secs);
        }

        let bad = Settings {
            auto_stop_silence_secs: 3601,
            ..Settings::default()
        };
        assert_eq!(bad.validate(), Err(SettingsError::SilenceTimeout(3601)));
        assert!(bad.save(dir.path()).is_err());
    }
}

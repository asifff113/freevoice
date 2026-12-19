//! User settings, stored as JSON in %APPDATA%\FreeVoice\settings.json.
//! API keys never go here: they live in Windows Credential Manager (T13).

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::engine::models::DEFAULT_MODEL_ID;
use crate::hotkey::HotkeyMode;
use crate::output::inserter::InsertMode;
use crate::postprocess::LlmConfig;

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
    pub add_trailing_space: bool,
    /// "new line", "full stop", ...
    pub commands_on: bool,
    pub remove_fillers: bool,
    pub dictionary: Vec<DictEntry>,
    /// "My words": names and terms to spell exactly like this ("ChatGPT", "Astra"). Each is a
    /// hotword for the engine and a dictionary entry that fixes its case and spacing ("chat GPT").
    pub vocabulary: Vec<String>,
    pub llm: LlmConfig,
    pub start_with_windows: bool,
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
            add_trailing_space: true,
            commands_on: true,
            remove_fillers: true,
            dictionary: Vec::new(),
            vocabulary: Vec::new(),
            llm: LlmConfig::default(),
            start_with_windows: false,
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

    /// Hotwords for the engine: "My words" and every dictionary `to`.
    pub fn hotwords(&self) -> Vec<String> {
        let mut out: Vec<String> = self.words().into_iter().map(String::from).collect();
        for e in &self.dictionary {
            let to = e.to.trim();
            if !to.is_empty() && !out.iter().any(|o| o.eq_ignore_ascii_case(to)) {
                out.push(to.to_string());
            }
        }
        out
    }

    /// Post-processing settings. Dictionary entries come first (an explicit "Estra" → "Astra"
    /// rule beats nothing), then each word of "My words" as (word → word). Entries with
    /// `require_nearby` are left out until the pipeline supports context rules (T10).
    pub fn post_ctx(&self) -> crate::postprocess::PostCtx {
        let mut dictionary: Vec<(String, String)> = self
            .dictionary
            .iter()
            .filter(|e| e.require_nearby.is_empty())
            .map(|e| (e.from.clone(), e.to.clone()))
            .collect();
        dictionary.extend(
            self.words()
                .into_iter()
                .map(|w| (w.to_string(), w.to_string())),
        );
        crate::postprocess::PostCtx {
            dictionary,
            commands_on: self.commands_on,
            remove_fillers: self.remove_fillers,
            llm: (self.llm.provider != crate::postprocess::LlmProvider::Off)
                .then(|| self.llm.clone()),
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
    fn json_uses_snake_case_enums() {
        let json = serde_json::to_value(Settings::default()).unwrap();
        assert_eq!(json["hotkey_mode"], "hold");
        assert_eq!(json["insert_mode"], "paste");
        assert_eq!(json["llm"]["provider"], "off");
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

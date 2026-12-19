//! Hotkey strings like "Win+Space", "Ctrl+Shift+F8", "Ctrl+Win" ↔ modifiers + Windows virtual-key code.

use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Mods {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    pub win: bool,
}

impl Mods {
    pub fn any(&self) -> bool {
        self.ctrl || self.shift || self.alt || self.win
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HotkeySpec {
    pub mods: Mods,
    /// Windows virtual-key code of the main key. None = modifiers only (e.g. "Ctrl+Win").
    pub key: Option<u32>,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum SpecError {
    #[error("empty hotkey")]
    Empty,
    #[error("unknown key '{0}'")]
    UnknownKey(String),
    #[error("only one main key is allowed, got '{0}' and '{1}'")]
    TwoKeys(String, String),
    #[error("a single modifier can't be a hotkey; add a key (e.g. Win+Space)")]
    LoneModifier,
    #[error("a plain letter or digit needs a modifier, or it would block typing")]
    NeedsModifier,
}

pub const VK_SPACE: u32 = 0x20;

fn key_code(name: &str) -> Option<u32> {
    let n = name.to_ascii_lowercase();
    let code = match n.as_str() {
        "space" => VK_SPACE,
        "tab" => 0x09,
        "capslock" | "caps" => 0x14,
        "esc" | "escape" => 0x1B,
        "insert" => 0x2D,
        "pause" => 0x13,
        "scrolllock" => 0x91,
        _ => {
            if let Some(num) = n.strip_prefix('f').and_then(|s| s.parse::<u32>().ok()) {
                if (1..=24).contains(&num) {
                    return Some(0x70 + num - 1);
                }
                return None;
            }
            let mut chars = n.chars();
            match (chars.next(), chars.next()) {
                (Some(c), None) if c.is_ascii_alphanumeric() => c.to_ascii_uppercase() as u32,
                _ => return None,
            }
        }
    };
    Some(code)
}

fn key_name(vk: u32) -> String {
    match vk {
        VK_SPACE => "Space".into(),
        0x09 => "Tab".into(),
        0x14 => "CapsLock".into(),
        0x1B => "Esc".into(),
        0x2D => "Insert".into(),
        0x13 => "Pause".into(),
        0x91 => "ScrollLock".into(),
        0x70..=0x87 => format!("F{}", vk - 0x70 + 1),
        _ => char::from_u32(vk).map_or_else(|| format!("VK{vk:#x}"), |c| c.to_string()),
    }
}

impl HotkeySpec {
    pub fn parse(s: &str) -> Result<Self, SpecError> {
        let mut mods = Mods::default();
        let mut key: Option<(u32, String)> = None;
        let parts: Vec<&str> = s
            .split('+')
            .map(str::trim)
            .filter(|p| !p.is_empty())
            .collect();
        if parts.is_empty() {
            return Err(SpecError::Empty);
        }
        for part in parts {
            match part.to_ascii_lowercase().as_str() {
                "ctrl" | "control" => mods.ctrl = true,
                "shift" => mods.shift = true,
                "alt" => mods.alt = true,
                "win" | "windows" | "super" | "meta" | "cmd" => mods.win = true,
                _ => {
                    let code =
                        key_code(part).ok_or_else(|| SpecError::UnknownKey(part.to_string()))?;
                    if let Some((_, prev)) = &key {
                        return Err(SpecError::TwoKeys(prev.clone(), part.to_string()));
                    }
                    key = Some((code, part.to_string()));
                }
            }
        }
        let key = key.map(|(code, _)| code);
        let mod_count = [mods.ctrl, mods.shift, mods.alt, mods.win]
            .iter()
            .filter(|b| **b)
            .count();
        if key.is_none() && mod_count < 2 {
            return Err(SpecError::LoneModifier);
        }
        if let Some(k) = key {
            let plain = (0x30..=0x39).contains(&k) || (0x41..=0x5A).contains(&k) || k == VK_SPACE;
            if plain && !mods.any() {
                return Err(SpecError::NeedsModifier);
            }
        }
        Ok(Self { mods, key })
    }
}

impl fmt::Display for HotkeySpec {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut parts: Vec<String> = Vec::new();
        if self.mods.ctrl {
            parts.push("Ctrl".into());
        }
        if self.mods.shift {
            parts.push("Shift".into());
        }
        if self.mods.alt {
            parts.push("Alt".into());
        }
        if self.mods.win {
            parts.push("Win".into());
        }
        if let Some(k) = self.key {
            parts.push(key_name(k));
        }
        write!(f, "{}", parts.join("+"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_common_hotkeys() {
        let s = HotkeySpec::parse("Win+Space").unwrap();
        assert!(s.mods.win && !s.mods.ctrl);
        assert_eq!(s.key, Some(VK_SPACE));
        assert_eq!(s.to_string(), "Win+Space");

        let s = HotkeySpec::parse(" ctrl + shift + f8 ").unwrap();
        assert!(s.mods.ctrl && s.mods.shift);
        assert_eq!(s.key, Some(0x77));
        assert_eq!(s.to_string(), "Ctrl+Shift+F8");

        let s = HotkeySpec::parse("Ctrl+Win").unwrap();
        assert_eq!(s.key, None);
        assert_eq!(HotkeySpec::parse("F9").unwrap().key, Some(0x78));
        assert_eq!(HotkeySpec::parse("Alt+Q").unwrap().key, Some(0x51));
    }

    #[test]
    fn rejects_bad_hotkeys() {
        assert_eq!(HotkeySpec::parse(""), Err(SpecError::Empty));
        assert_eq!(HotkeySpec::parse("Win"), Err(SpecError::LoneModifier));
        assert_eq!(HotkeySpec::parse("Space"), Err(SpecError::NeedsModifier));
        assert_eq!(HotkeySpec::parse("A"), Err(SpecError::NeedsModifier));
        assert!(matches!(
            HotkeySpec::parse("Win+Spaec"),
            Err(SpecError::UnknownKey(_))
        ));
        assert!(matches!(
            HotkeySpec::parse("Ctrl+A+B"),
            Err(SpecError::TwoKeys(_, _))
        ));
        assert!(HotkeySpec::parse("F25").is_err());
    }
}

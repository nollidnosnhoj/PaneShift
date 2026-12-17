use crate::model::Command;
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Hotkey {
    pub modifiers: u32,
    pub key: u32,
}
impl Hotkey {
    pub fn parse(text: &str) -> Result<Option<Self>, String> {
        if text.trim().is_empty() {
            return Ok(None);
        }
        let mut modifiers = 0;
        let mut key = None;
        for token in text.split('+').map(|s| s.trim().to_ascii_uppercase()) {
            let modifier = match token.as_str() {
                "ALT" => 1,
                "CTRL" => 2,
                "SHIFT" => 4,
                "WIN" => 8,
                _ => 0,
            };
            if modifier != 0 {
                if modifiers & modifier != 0 {
                    return Err("Repeated modifier".into());
                }
                modifiers |= modifier;
            } else {
                let k =
                    match token.as_str() {
                        "LEFT" => 0x25,
                        "UP" => 0x26,
                        "RIGHT" => 0x27,
                        "DOWN" => 0x28,
                        "PAGEUP" => 0x21,
                        "PAGEDOWN" => 0x22,
                        "HOME" => 0x24,
                        "END" => 0x23,
                        "SPACE" => 0x20,
                        "INSERT" => 0x2d,
                        "DELETE" => 0x2e,
                        s if s.len() == 1 && s.as_bytes()[0].is_ascii_alphanumeric() => {
                            u32::from(s.as_bytes()[0])
                        }
                        s if s.starts_with('F') => s[1..]
                            .parse::<u32>()
                            .ok()
                            .filter(|n| (1..=24).contains(n))
                            .map(|n| 0x6f + n)
                            .ok_or("Use F1 through F24")?,
                        _ => return Err(
                            "Unknown key; use a letter, digit, arrow, PageUp, PageDown, or F1–F24"
                                .into(),
                        ),
                    };
                if key.replace(k).is_some() {
                    return Err("Use exactly one key".into());
                }
            }
        }
        let hotkey = Self {
            modifiers,
            key: key.ok_or("A key is required")?,
        };
        hotkey.validate()?;
        Ok(Some(hotkey))
    }
    fn validate(self) -> Result<(), String> {
        if self.modifiers == 0 || self.modifiers & !15 != 0 {
            return Err("Use at least one Ctrl, Alt, Shift, or Win modifier".into());
        }
        if !matches!(self.key,0x20..=0x28|0x2d..=0x2e|0x30..=0x39|0x41..=0x5a|0x70..=0x87) {
            return Err("Unsupported shortcut key".into());
        }
        Ok(())
    }
    pub fn label(self) -> String {
        let mut parts = Vec::<String>::new();
        for (flag, name) in [(2, "Ctrl"), (1, "Alt"), (4, "Shift"), (8, "Win")] {
            if self.modifiers & flag != 0 {
                parts.push(name.into());
            }
        }
        parts.push(match self.key {
            0x25 => "Left".into(),
            0x26 => "Up".into(),
            0x27 => "Right".into(),
            0x28 => "Down".into(),
            0x21 => "PageUp".into(),
            0x22 => "PageDown".into(),
            0x24 => "Home".into(),
            0x23 => "End".into(),
            0x20 => "Space".into(),
            0x2d => "Insert".into(),
            0x2e => "Delete".into(),
            0x70..=0x87 => format!("F{}", self.key - 0x6f),
            k => char::from_u32(k).unwrap_or('?').to_string(),
        });
        parts.join("+")
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Binding {
    pub command: Command,
    pub shortcut: Option<Hotkey>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Settings {
    pub version: u32,
    pub startup: bool,
    pub bindings: Vec<Binding>,
}
impl Default for Settings {
    fn default() -> Self {
        use Command::*;
        Self {
            version: 1,
            startup: false,
            bindings: Command::ALL
                .into_iter()
                .map(|command| {
                    let key = match command {
                        Left => 0x25,
                        Right => 0x27,
                        Top => 0x26,
                        Bottom => 0x28,
                        Center => 0x43,
                        Maximize => 0x4d,
                        FillWidth => 0x48,
                        FillHeight => 0x56,
                        Undo => 0x5a,
                        PreviousMonitor => 0x21,
                        NextMonitor => 0x22,
                        _ => 0,
                    };
                    Binding {
                        command,
                        shortcut: (key != 0).then_some(Hotkey { modifiers: 3, key }),
                    }
                })
                .collect(),
        }
    }
}
impl Settings {
    pub fn shortcut(&self, command: Command) -> Option<Hotkey> {
        self.bindings
            .iter()
            .find(|b| b.command == command)?
            .shortcut
    }

    pub fn with_shortcut(&self, command: Command, text: &str) -> Result<Self, String> {
        let shortcut = Hotkey::parse(text)?;
        if shortcut.is_some()
            && self
                .bindings
                .iter()
                .any(|b| b.command != command && b.shortcut == shortcut)
        {
            return Err("That shortcut is already assigned to another command.".into());
        }
        let mut next = self.clone();
        next.bindings
            .iter_mut()
            .find(|b| b.command == command)
            .ok_or("Missing command in settings")?
            .shortcut = shortcut;
        Ok(next)
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.version != 1 {
            return Err(format!("Unsupported settings version {}", self.version));
        }
        let mut commands = HashSet::new();
        for b in &self.bindings {
            if !commands.insert(b.command) {
                return Err("Repeated command in settings".into());
            }
            if let Some(h) = b.shortcut {
                h.validate()?;
            }
        }
        if commands.len() != Command::ALL.len() {
            return Err("Settings must contain all commands".into());
        }
        Ok(())
    }
    pub fn duplicates(&self) -> HashSet<Command> {
        let mut used = HashSet::new();
        self.bindings
            .iter()
            .filter_map(|b| b.shortcut.filter(|h| !used.insert(*h)).map(|_| b.command))
            .collect()
    }
}
pub(crate) struct Loaded {
    pub settings: Settings,
    pub first: bool,
    pub recovery: Option<String>,
}
pub(crate) fn load(path: &Path) -> Loaded {
    match std::fs::read(path) {
        Ok(bytes) => match serde_json::from_slice::<Settings>(&bytes)
            .map_err(|e| e.to_string())
            .and_then(|s| {
                s.validate()?;
                Ok(s)
            }) {
            Ok(settings) => Loaded {
                settings,
                first: false,
                recovery: None,
            },
            Err(error) => Loaded {
                settings: Settings::default(),
                first: false,
                recovery: Some(format!(
                    "Settings preserved: {error}. Restore defaults to recover."
                )),
            },
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Loaded {
            settings: Settings::default(),
            first: true,
            recovery: None,
        },
        Err(e) => Loaded {
            settings: Settings::default(),
            first: false,
            recovery: Some(format!("Cannot read settings: {e}")),
        },
    }
}
pub(crate) fn save(path: &Path, settings: &Settings) -> Result<(), String> {
    use std::io::Write;
    settings.validate()?;
    std::fs::create_dir_all(path.parent().ok_or("Missing settings directory")?)
        .map_err(|e| e.to_string())?;
    let temp = path.with_extension(format!("{}.tmp", std::process::id()));
    let result = (|| {
        let mut file = std::fs::File::create(&temp).map_err(|e| e.to_string())?;
        file.write_all(&serde_json::to_vec_pretty(settings).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
        file.sync_all().map_err(|e| e.to_string())?;
        drop(file);
        crate::win::replace_file(&temp, path)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(temp);
    }
    result
}
pub(crate) fn backup(path: &Path) -> Result<PathBuf, String> {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|e| e.to_string())?
        .as_nanos();
    let target = path.with_extension(format!("preserved-{stamp}.json"));
    std::fs::copy(path, &target).map_err(|e| e.to_string())?;
    Ok(target)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn edits_use_command_identity_and_reject_duplicates_without_mutating_settings() {
        let mut original = Settings::default();
        original.bindings.reverse();
        let edited = original
            .with_shortcut(Command::Left, "win+shift+f2")
            .unwrap();
        assert_eq!(
            edited.shortcut(Command::Left).unwrap().label(),
            "Shift+Win+F2"
        );
        assert!(edited.with_shortcut(Command::Undo, "Shift+Win+F2").is_err());
        assert!(edited.with_shortcut(Command::Left, "F2").is_err());
        assert_eq!(
            original.shortcut(Command::Left).unwrap().label(),
            "Ctrl+Alt+Left"
        );
        assert_eq!(
            edited
                .with_shortcut(Command::Left, "")
                .unwrap()
                .shortcut(Command::Left),
            None
        );
    }

    #[test]
    fn shortcuts_roundtrip_and_reject_duplicates() {
        for b in Settings::default().bindings {
            if let Some(h) = b.shortcut {
                assert_eq!(Hotkey::parse(&h.label()).unwrap(), Some(h));
            }
        }
        assert!(Hotkey::parse("Ctrl+Ctrl+A").is_err());
        assert!(Hotkey::parse("A").is_err());
        let mut s = Settings::default();
        s.bindings[1].shortcut = s.bindings[0].shortcut;
        assert!(s.duplicates().contains(&Command::Right));
    }
    #[test]
    fn persistence_and_recovery_preserve_bytes() {
        let dir = std::env::temp_dir().join(format!("paneshift-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        assert!(load(&path).first);
        save(&path, &Settings::default()).unwrap();
        assert!(load(&path).recovery.is_none());
        let s = Settings {
            startup: true,
            ..Settings::default()
        };
        save(&path, &s).unwrap();
        assert!(load(&path).settings.startup);
        std::fs::write(&path, b"{broken").unwrap();
        assert!(load(&path).recovery.is_some());
        assert_eq!(std::fs::read(&path).unwrap(), b"{broken");
        let preserved = backup(&path).unwrap();
        save(&path, &Settings::default()).unwrap();
        assert_eq!(std::fs::read(preserved).unwrap(), b"{broken");
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn reject_unknown_schema() {
        let mut s = Settings {
            version: 9,
            ..Settings::default()
        };
        assert!(s.validate().is_err());
        s.version = 1;
        s.bindings.pop();
        assert!(s.validate().is_err());
    }
}

//! `db-access.json`: what the app remembers between launches.

use crate::error::{AppError, AppResult};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

/// Which databases were open and, per database, whether the user exposed it to MCP clients.
/// Read-Write is never stored.
#[derive(Default)]
pub struct SettingsStore {
    file: Option<PathBuf>,
    exposed: HashMap<String, bool>,
    open: Vec<String>,
}

#[derive(Default, Serialize, Deserialize)]
struct Saved {
    #[serde(default)]
    exposed: HashMap<String, bool>,
    #[serde(default)]
    open: Vec<String>,
}

impl SettingsStore {
    /// Reads `file`; a missing or corrupt file means defaults. Changes are written back to it.
    pub fn load(file: PathBuf) -> Self {
        let saved = fs::read_to_string(&file)
            .ok()
            .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
            .map(parse_saved)
            .unwrap_or_default();
        Self {
            file: Some(file),
            exposed: saved.exposed,
            open: saved.open,
        }
    }

    pub fn exposed(&self, location: &str) -> Option<bool> {
        self.exposed.get(location).copied()
    }

    pub fn set_exposed(&mut self, location: &str, exposed: bool) -> AppResult<()> {
        let previous = self.exposed.insert(location.to_string(), exposed);
        if let Err(e) = self.save() {
            match previous {
                Some(old) => self.exposed.insert(location.to_string(), old),
                None => self.exposed.remove(location),
            };
            return Err(e);
        }
        Ok(())
    }

    /// Databases that were open, in the order they were opened.
    pub fn open_locations(&self) -> &[String] {
        &self.open
    }

    pub fn remember_open(&mut self, location: &str) {
        if !self.open.iter().any(|p| p == location) {
            self.open.push(location.to_string());
            self.save_quietly();
        }
    }

    pub fn forget_open(&mut self, location: &str) {
        let before = self.open.len();
        self.open.retain(|p| p != location);
        if self.open.len() != before {
            self.save_quietly();
        }
    }

    fn save_quietly(&self) {
        if let Err(e) = self.save() {
            eprintln!("Could not save settings: {e}");
        }
    }

    fn save(&self) -> AppResult<()> {
        let Some(file) = &self.file else {
            return Ok(());
        };
        if let Some(parent) = file.parent() {
            fs::create_dir_all(parent)?;
        }
        let text = serde_json::to_string_pretty(&Saved {
            exposed: self.exposed.clone(),
            open: self.open.clone(),
        })
        .map_err(|e| AppError::Invalid(format!("Cannot save settings: {e}")))?;
        replace_file(file, &text)?;
        Ok(())
    }
}

/// Writes beside the file and renames over it: an interrupted save must not leave a truncated
/// file, which would load as defaults and be overwritten (losing Hidden choices, saved queries).
pub(crate) fn replace_file(file: &Path, text: &str) -> std::io::Result<()> {
    let mut tmp = file.as_os_str().to_owned();
    tmp.push(".tmp");
    fs::write(&tmp, text)?;
    fs::rename(&tmp, file)
}

/// Reads the current format, or the first version of the file: a bare `{path: exposed}` map.
fn parse_saved(value: serde_json::Value) -> Saved {
    let current = value
        .as_object()
        .is_some_and(|o| o.contains_key("exposed") || o.contains_key("open"));
    if current {
        serde_json::from_value(value).unwrap_or_default()
    } else {
        Saved {
            exposed: serde_json::from_value(value).unwrap_or_default(),
            open: Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn corrupt_file_falls_back_to_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("db-access.json");
        fs::write(&file, "{ not json").unwrap();
        let store = SettingsStore::load(file);
        assert_eq!(store.exposed("/p/a.db"), None);
        assert!(store.open_locations().is_empty());
    }

    #[test]
    fn a_failed_save_keeps_the_previous_file() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("db-access.json");
        let mut store = SettingsStore::load(file.clone());
        store.set_exposed("/p/a.db", false).unwrap();
        let before = fs::read_to_string(&file).unwrap();
        // The temporary file cannot be created, so the save fails and the old file stays whole.
        fs::create_dir(dir.path().join("db-access.json.tmp")).unwrap();
        assert!(store.set_exposed("/p/b.db", true).is_err());
        assert_eq!(fs::read_to_string(&file).unwrap(), before);
    }

    #[test]
    fn first_version_of_the_file_is_still_read() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("db-access.json");
        fs::write(&file, r#"{"/p/secret.db": false}"#).unwrap();
        let store = SettingsStore::load(file);
        assert_eq!(store.exposed("/p/secret.db"), Some(false));
        assert!(store.open_locations().is_empty());
    }
}

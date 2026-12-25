//! Small UI preferences in `ui-prefs.json` (page size, last database, tab, pane sizes, query
//! history, saved queries). Nothing here is security-relevant: Read-Write is never stored.
//!
//! The first run imports what the earlier webview version kept in WebKit's localStorage, so
//! history and saved queries survive the switch to the native UI.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub const PAGE_SIZES: [usize; 5] = [50, 100, 250, 500, 1000];
pub const DEFAULT_PAGE_SIZE: usize = 100;
const MAX_HISTORY: usize = 50;
const MAX_NAME: usize = 80;
/// localStorage key the webview version used.
const LEGACY_KEY: &str = "sqlitemcp-studio.prefs";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedQuery {
    pub name: String,
    pub sql: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Tab {
    #[default]
    Data,
    Sql,
}

/// Same field names as the webview version's localStorage object.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Stored {
    page_size: Option<usize>,
    last_active_path: Option<String>,
    sql_history: Vec<String>,
    saved_queries: Vec<SavedQuery>,
    layout: HashMap<String, f32>,
    tab: Option<Tab>,
}

pub struct Prefs {
    file: Option<PathBuf>,
    data: Stored,
}

impl Prefs {
    /// Loads `ui-prefs.json` from `dir`, importing the webview version's prefs the first time.
    pub fn load(dir: &Path) -> Self {
        let file = dir.join("ui-prefs.json");
        let data = match std::fs::read_to_string(&file) {
            Ok(text) => serde_json::from_str(&text).unwrap_or_default(),
            Err(_) => {
                let imported = import_legacy(dir).unwrap_or_default();
                let prefs = Self {
                    file: Some(file.clone()),
                    data: imported,
                };
                prefs.save();
                return prefs;
            }
        };
        Self {
            file: Some(file),
            data,
        }
    }

    /// Prefs that are never written (tests).
    #[cfg(test)]
    pub fn in_memory() -> Self {
        Self {
            file: None,
            data: Stored::default(),
        }
    }

    fn save(&self) {
        let Some(file) = &self.file else { return };
        let write = || -> std::io::Result<()> {
            if let Some(dir) = file.parent() {
                std::fs::create_dir_all(dir)?;
            }
            let text = serde_json::to_string_pretty(&self.data).map_err(std::io::Error::other)?;
            crate::state::settings::replace_file(file, &text)
        };
        // Preferences are a convenience only.
        if let Err(e) = write() {
            eprintln!("Could not save preferences: {e}");
        }
    }

    pub fn page_size(&self) -> usize {
        self.data
            .page_size
            .filter(|n| PAGE_SIZES.contains(n))
            .unwrap_or(DEFAULT_PAGE_SIZE)
    }

    pub fn set_page_size(&mut self, n: usize) {
        self.data.page_size = Some(n);
        self.save();
    }

    pub fn last_active_path(&self) -> Option<&str> {
        self.data.last_active_path.as_deref()
    }

    pub fn set_last_active_path(&mut self, path: &str) {
        if self.data.last_active_path.as_deref() != Some(path) {
            self.data.last_active_path = Some(path.to_string());
            self.save();
        }
    }

    pub fn tab(&self) -> Tab {
        self.data.tab.unwrap_or_default()
    }

    pub fn set_tab(&mut self, tab: Tab) {
        if self.data.tab != Some(tab) {
            self.data.tab = Some(tab);
            self.save();
        }
    }

    /// A remembered pane size, clamped to `min..=max`.
    pub fn layout(&self, key: &str, default: f32, min: f32, max: f32) -> f32 {
        self.data
            .layout
            .get(key)
            .copied()
            .filter(|n| n.is_finite())
            .unwrap_or(default)
            .clamp(min, max)
    }

    pub fn set_layout(&mut self, key: &str, size: f32) {
        let size = size.round();
        if self.data.layout.get(key) != Some(&size) {
            self.data.layout.insert(key.to_string(), size);
            self.save();
        }
    }

    pub fn sql_history(&self) -> &[String] {
        &self.data.sql_history
    }

    /// Adds a query to the front of the history (newest first, no duplicates, capped).
    pub fn add_sql_history(&mut self, sql: &str) {
        let q = sql.trim();
        if q.is_empty() {
            return;
        }
        self.data.sql_history.retain(|x| x != q);
        self.data.sql_history.insert(0, q.to_string());
        self.data.sql_history.truncate(MAX_HISTORY);
        self.save();
    }

    pub fn clear_sql_history(&mut self) {
        self.data.sql_history.clear();
        self.save();
    }

    pub fn saved_queries(&self) -> &[SavedQuery] {
        &self.data.saved_queries
    }

    /// Saves a query under a name (trimmed, at most 80 characters), replacing one with the
    /// same name. Returns the stored name, or `None` when the name or SQL is blank.
    pub fn save_query(&mut self, name: &str, sql: &str) -> Option<String> {
        let name: String = name.trim().chars().take(MAX_NAME).collect();
        if name.is_empty() || sql.trim().is_empty() {
            return None;
        }
        match self.data.saved_queries.iter_mut().find(|q| q.name == name) {
            Some(existing) => existing.sql = sql.to_string(),
            None => self.data.saved_queries.push(SavedQuery {
                name: name.clone(),
                sql: sql.to_string(),
            }),
        }
        self.save();
        Some(name)
    }

    pub fn delete_saved_query(&mut self, name: &str) {
        self.data.saved_queries.retain(|q| q.name != name);
        self.save();
    }
}

/// Watches a resizable pane and says when to save its size: once, after it changed and the
/// pointer is released (not on every frame of a drag, nor when nothing changed).
#[derive(Default)]
pub struct PaneSize {
    last: Option<f32>,
    changed: bool,
}

impl PaneSize {
    pub fn track(&mut self, size: f32, pointer_down: bool) -> Option<f32> {
        if self.last.is_some_and(|prev| (size - prev).abs() >= 1.0) {
            self.changed = true;
        }
        self.last = Some(size);
        if self.changed && !pointer_down {
            self.changed = false;
            return Some(size);
        }
        None
    }
}

/// Reads the prefs object the webview version stored in WebKit's localStorage database
/// (`localstorage/*.localstorage`, table `ItemTable`, values in UTF-16LE).
fn import_legacy(dir: &Path) -> Option<Stored> {
    let folder = dir.join("localstorage");
    for entry in std::fs::read_dir(folder).ok()?.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("localstorage") {
            continue;
        }
        let conn = rusqlite::Connection::open_with_flags(
            &path,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .ok()?;
        let blob: Vec<u8> = conn
            .query_row(
                "SELECT value FROM ItemTable WHERE key = ?1",
                [LEGACY_KEY],
                |r| r.get(0),
            )
            .ok()?;
        let units: Vec<u16> = blob
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&b| u16::from_le_bytes(b))
            .collect();
        let text = String::from_utf16(&units).ok()?;
        return serde_json::from_str(&text).ok();
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_is_newest_first_without_duplicates_and_capped() {
        let mut p = Prefs::in_memory();
        p.add_sql_history(" SELECT 1 ");
        p.add_sql_history("SELECT 2");
        p.add_sql_history("SELECT 1");
        p.add_sql_history("   ");
        assert_eq!(p.sql_history(), ["SELECT 1", "SELECT 2"]);
        for i in 0..60 {
            p.add_sql_history(&format!("SELECT {i}"));
        }
        assert_eq!(p.sql_history().len(), 50);
        p.clear_sql_history();
        assert!(p.sql_history().is_empty());
    }

    #[test]
    fn a_failed_save_keeps_the_previous_file() {
        let dir = tempfile::tempdir().unwrap();
        let mut p = Prefs::load(dir.path());
        p.save_query("q1", "SELECT 1");
        std::fs::create_dir(dir.path().join("ui-prefs.json.tmp")).unwrap();
        p.save_query("q2", "SELECT 2");
        let kept = Prefs::load(dir.path());
        assert_eq!(kept.saved_queries().len(), 1);
    }

    #[test]
    fn saved_queries_replace_by_name_and_trim_names() {
        let mut p = Prefs::in_memory();
        assert_eq!(p.save_query("  q1 ", "SELECT 1").as_deref(), Some("q1"));
        p.save_query("q2", "SELECT 2");
        p.save_query("q1", "SELECT 11");
        assert_eq!(p.saved_queries().len(), 2);
        assert_eq!(p.saved_queries()[0].sql, "SELECT 11");
        assert!(p.save_query(" ", "SELECT 1").is_none());
        assert!(p.save_query("x", "  ").is_none());
        assert_eq!(p.save_query(&"n".repeat(100), "S").unwrap().len(), 80);
        p.delete_saved_query("q1");
        assert_eq!(p.saved_queries()[0].name, "q2");
    }

    #[test]
    fn pane_sizes_are_saved_once_after_a_change() {
        let mut p = PaneSize::default();
        assert_eq!(p.track(280.0, false), None, "first frame only records");
        assert_eq!(p.track(280.0, false), None, "unchanged");
        assert_eq!(p.track(300.0, true), None, "still dragging");
        assert_eq!(p.track(320.0, true), None);
        assert_eq!(p.track(320.0, false), Some(320.0), "released");
        assert_eq!(p.track(320.0, false), None, "saved once");
    }

    #[test]
    fn page_size_and_layout_are_validated() {
        let mut p = Prefs::in_memory();
        assert_eq!(p.page_size(), 100);
        p.set_page_size(250);
        assert_eq!(p.page_size(), 250);
        p.data.page_size = Some(7);
        assert_eq!(p.page_size(), 100, "unknown sizes fall back");
        assert_eq!(p.layout("sidebarWidth", 280.0, 180.0, 560.0), 280.0);
        p.set_layout("sidebarWidth", 9000.0);
        assert_eq!(p.layout("sidebarWidth", 280.0, 180.0, 560.0), 560.0);
    }

    #[test]
    fn persists_and_imports_the_webview_prefs() {
        let dir = tempfile::tempdir().unwrap();
        let ls = dir.path().join("localstorage");
        std::fs::create_dir_all(&ls).unwrap();
        let conn = rusqlite::Connection::open(ls.join("tauri_localhost_0.localstorage")).unwrap();
        conn.execute_batch("CREATE TABLE ItemTable (key TEXT UNIQUE ON CONFLICT REPLACE PRIMARY KEY NOT NULL, value BLOB NOT NULL)").unwrap();
        let json = r#"{"pageSize":500,"tab":"sql","sqlHistory":["SELECT 1"],"savedQueries":[{"name":"n","sql":"SELECT 2"}],"layout":{"sidebarWidth":300},"lastActivePath":"/p/a.db"}"#;
        let utf16: Vec<u8> = json.encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
        conn.execute(
            "INSERT INTO ItemTable VALUES (?1, ?2)",
            rusqlite::params![LEGACY_KEY, utf16],
        )
        .unwrap();
        drop(conn);

        let p = Prefs::load(dir.path());
        assert_eq!(p.page_size(), 500);
        assert_eq!(p.tab(), Tab::Sql);
        assert_eq!(p.sql_history(), ["SELECT 1"]);
        assert_eq!(p.saved_queries()[0].name, "n");
        assert_eq!(p.layout("sidebarWidth", 280.0, 180.0, 560.0), 300.0);
        assert_eq!(p.last_active_path(), Some("/p/a.db"));

        // Written to ui-prefs.json; later changes stick and the import is not repeated.
        let mut p = Prefs::load(dir.path());
        p.set_tab(Tab::Data);
        assert_eq!(Prefs::load(dir.path()).tab(), Tab::Data);
    }
}

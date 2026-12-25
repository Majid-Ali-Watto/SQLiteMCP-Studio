//! The single state shared by the UI and the MCP server: every open database with its MCP
//! access rules. (The MCP master switch lives in `McpRuntime`, readable without this lock.)

pub(crate) mod settings;

pub use settings::SettingsStore;

use crate::domain::{Database, DbInfo};
use crate::error::{AppError, AppResult};
use serde::Serialize;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};

/// New databases are visible to MCP clients (read-only) until the user opts out per database.
pub const DEFAULT_EXPOSED: bool = true;
pub const DEFAULT_READ_ONLY: bool = true;

/// One open database and its own MCP access rules.
pub struct OpenDb {
    pub id: u32,
    /// Unique, human-friendly name MCP clients use to pick the database.
    pub alias: String,
    pub conn: Box<dyn Database>,
    /// Visible to MCP clients at all. Remembered per database across restarts.
    pub mcp_exposed: bool,
    /// MCP clients may not write. Always starts true; never remembered.
    pub mcp_read_only: bool,
}

impl OpenDb {
    pub fn location(&self) -> &str {
        self.conn.location()
    }

    /// How the UI sees this database.
    pub fn summary(&self) -> AppResult<OpenDbInfo> {
        Ok(OpenDbInfo {
            id: self.id,
            alias: self.alias.clone(),
            info: self.conn.info()?,
            mcp_exposed: self.mcp_exposed,
            mcp_read_only: self.mcp_read_only,
        })
    }
}

/// An open database as the UI sees it: its facts plus its MCP access rules.
#[derive(Debug, Clone, Serialize)]
pub struct OpenDbInfo {
    pub id: u32,
    pub alias: String,
    #[serde(flatten)]
    pub info: DbInfo,
    pub mcp_exposed: bool,
    pub mcp_read_only: bool,
}

/// State shared by the UI and the MCP server.
pub struct AppState {
    pub dbs: Vec<OpenDb>,
    next_id: u32,
    settings: SettingsStore,
}

impl Default for AppState {
    fn default() -> Self {
        Self {
            dbs: Vec::new(),
            next_id: 1,
            settings: SettingsStore::default(),
        }
    }
}

impl AppState {
    pub fn set_settings_store(&mut self, store: SettingsStore) {
        self.settings = store;
    }

    /// Registers an open database. Opening the same location twice returns the existing entry.
    pub fn add_db(&mut self, conn: Box<dyn Database>) -> u32 {
        let location = conn.location().to_string();
        if let Some(existing) = self.dbs.iter().find(|d| d.location() == location) {
            return existing.id;
        }
        let id = self.next_id;
        self.next_id += 1;
        self.dbs.push(OpenDb {
            id,
            alias: self.unique_alias(&location),
            conn,
            mcp_exposed: self.settings.exposed(&location).unwrap_or(DEFAULT_EXPOSED),
            mcp_read_only: DEFAULT_READ_ONLY,
        });
        self.settings.remember_open(&location);
        id
    }

    /// Databases that were open when the app last ran, in their original order.
    pub fn saved_open_locations(&self) -> Vec<String> {
        self.settings.open_locations().to_vec()
    }

    /// Drops a database from the remembered list (for example, the file no longer exists).
    pub fn forget_open(&mut self, location: &str) {
        self.settings.forget_open(location);
    }

    pub fn remove_db(&mut self, id: u32) -> AppResult<()> {
        let index = self
            .dbs
            .iter()
            .position(|d| d.id == id)
            .ok_or(AppError::NoDatabase)?;
        let removed = self.dbs.remove(index);
        self.settings.forget_open(removed.location());
        Ok(())
    }

    pub fn db(&self, id: u32) -> AppResult<&OpenDb> {
        self.dbs
            .iter()
            .find(|d| d.id == id)
            .ok_or(AppError::NoDatabase)
    }

    pub fn db_mut(&mut self, id: u32) -> AppResult<&mut OpenDb> {
        self.dbs
            .iter_mut()
            .find(|d| d.id == id)
            .ok_or(AppError::NoDatabase)
    }

    /// Changes MCP access for one database. Exposure is remembered for its location. The
    /// setting is saved first; if saving fails, nothing changes in memory either.
    pub fn set_db_mcp(&mut self, id: u32, exposed: bool, read_only: bool) -> AppResult<()> {
        let location = self.db(id)?.location().to_string();
        self.settings.set_exposed(&location, exposed)?;
        let db = self.db_mut(id)?;
        db.mcp_exposed = exposed;
        db.mcp_read_only = read_only;
        Ok(())
    }

    /// Picks the database an MCP call refers to. Databases that are not exposed do not exist
    /// as far as MCP clients can tell. MCP code must reach databases only through this.
    pub fn resolve_mcp_db(&mut self, name: Option<&str>) -> AppResult<&mut OpenDb> {
        let exposed: Vec<usize> = (0..self.dbs.len())
            .filter(|&i| self.dbs[i].mcp_exposed)
            .collect();
        let list = |dbs: &[OpenDb]| {
            exposed
                .iter()
                .map(|&i| dbs[i].alias.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        };
        let index = match name.map(str::trim).filter(|n| !n.is_empty()) {
            Some(n) => exposed
                .iter()
                .copied()
                .find(|&i| {
                    self.dbs[i].alias.eq_ignore_ascii_case(n) || self.dbs[i].location() == n
                })
                .ok_or_else(|| {
                    AppError::Invalid(format!(
                        "Unknown database '{n}'. Available databases: {}",
                        list(&self.dbs)
                    ))
                })?,
            None => match exposed.as_slice() {
                [only] => *only,
                [] => {
                    return Err(AppError::Invalid(
                        "No database is available to MCP clients. Open a database in SQLiteMCP Studio and make sure MCP access is enabled for it."
                            .into(),
                    ))
                }
                _ => {
                    return Err(AppError::Invalid(format!(
                        "Several databases are available; pass the 'database' argument. Available databases: {}",
                        list(&self.dbs)
                    )))
                }
            },
        };
        Ok(&mut self.dbs[index])
    }

    fn unique_alias(&self, location: &str) -> String {
        let stem = Path::new(location)
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "database".to_string());
        let taken = |a: &str| self.dbs.iter().any(|d| d.alias.eq_ignore_ascii_case(a));
        if !taken(&stem) {
            return stem;
        }
        (2..)
            .map(|n| format!("{stem}-{n}"))
            .find(|a| !taken(a))
            .unwrap_or(stem)
    }
}

pub type SharedState = Arc<Mutex<AppState>>;

pub fn new_shared_state() -> SharedState {
    Arc::new(Mutex::new(AppState::default()))
}

/// Locks the state, recovering from a poisoned mutex (a panicking task must not brick the app).
pub fn lock(state: &SharedState) -> MutexGuard<'_, AppState> {
    state.lock().unwrap_or_else(|e| e.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drivers::sqlite::SqliteDatabase;

    fn mem(location: &str) -> Box<dyn Database> {
        Box::new(SqliteDatabase::from_connection(
            rusqlite::Connection::open_in_memory().unwrap(),
            location,
        ))
    }

    #[test]
    fn new_state_and_databases_default_to_safe_values() {
        let mut s = AppState::default();
        assert!(s.dbs.is_empty());
        let id = s.add_db(mem("/p/a.db"));
        let db = s.db(id).unwrap();
        assert!(db.mcp_exposed);
        assert!(db.mcp_read_only);
        assert!(matches!(s.db(999), Err(AppError::NoDatabase)));
    }

    #[test]
    fn aliases_are_unique_and_same_file_is_not_opened_twice() {
        let mut s = AppState::default();
        let a = s.add_db(mem("/one/app.db"));
        let b = s.add_db(mem("/two/app.db"));
        let c = s.add_db(mem("/three/APP.sqlite"));
        assert_eq!(
            s.add_db(mem("/one/app.db")),
            a,
            "same path reuses the entry"
        );
        assert_eq!(s.dbs.len(), 3);
        assert_eq!(s.db(a).unwrap().alias, "app");
        assert_eq!(s.db(b).unwrap().alias, "app-2");
        assert_eq!(s.db(c).unwrap().alias, "APP-3");
    }

    #[test]
    fn failed_save_leaves_mcp_access_unchanged() {
        let dir = tempfile::tempdir().unwrap();
        // A file where the settings folder should be: saving can never succeed.
        let blocker = dir.path().join("blocker");
        std::fs::write(&blocker, "x").unwrap();
        let mut s = AppState::default();
        s.set_settings_store(SettingsStore::load(blocker.join("db-access.json")));
        let a = s.add_db(mem("/p/a.db"));
        assert!(s.set_db_mcp(a, false, false).is_err());
        let db = s.db(a).unwrap();
        assert!(
            db.mcp_exposed,
            "exposure must not change when it was not saved"
        );
        assert!(db.mcp_read_only);
        assert!(s.resolve_mcp_db(None).is_ok());
    }

    #[test]
    fn closing_removes_the_database() {
        let mut s = AppState::default();
        let a = s.add_db(mem("/p/a.db"));
        s.remove_db(a).unwrap();
        assert!(s.dbs.is_empty());
        assert!(s.remove_db(a).is_err());
    }

    #[test]
    fn resolve_requires_a_name_when_several_are_exposed() {
        let mut s = AppState::default();
        assert!(s.resolve_mcp_db(None).is_err(), "nothing open");
        let a = s.add_db(mem("/p/alpha.db"));
        assert_eq!(
            s.resolve_mcp_db(None).unwrap().id,
            a,
            "a single database needs no name"
        );
        let b = s.add_db(mem("/p/beta.db"));
        let err = s.resolve_mcp_db(None).err().unwrap().to_string();
        assert!(err.contains("alpha") && err.contains("beta"), "{err}");
        assert_eq!(s.resolve_mcp_db(Some("BETA")).unwrap().id, b);
        assert_eq!(s.resolve_mcp_db(Some("/p/alpha.db")).unwrap().id, a);
        assert!(s.resolve_mcp_db(Some("gamma")).is_err());
    }

    #[test]
    fn hidden_databases_are_invisible_to_mcp() {
        let mut s = AppState::default();
        let a = s.add_db(mem("/p/alpha.db"));
        let b = s.add_db(mem("/p/secret.db"));
        s.set_db_mcp(b, false, true).unwrap();
        assert_eq!(
            s.resolve_mcp_db(None).unwrap().id,
            a,
            "only the exposed one is left"
        );
        let err = s.resolve_mcp_db(Some("secret")).err().unwrap().to_string();
        assert!(err.contains("Unknown database"), "{err}");
        assert!(
            !err.contains("secret.db"),
            "must not reveal hidden databases: {err}"
        );
        s.set_db_mcp(a, false, true).unwrap();
        assert!(s.resolve_mcp_db(None).is_err(), "nothing exposed");
    }

    #[test]
    fn exposure_is_remembered_per_path_but_read_write_is_not() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("db-access.json");

        let mut s = AppState::default();
        s.set_settings_store(SettingsStore::load(file.clone()));
        let a = s.add_db(mem("/p/a.db"));
        let b = s.add_db(mem("/p/b.db"));
        s.set_db_mcp(a, false, false).unwrap();
        s.set_db_mcp(b, true, false).unwrap();

        let mut fresh = AppState::default();
        fresh.set_settings_store(SettingsStore::load(file));
        let a2 = fresh.add_db(mem("/p/a.db"));
        let b2 = fresh.add_db(mem("/p/b.db"));
        let c2 = fresh.add_db(mem("/p/never-seen.db"));
        assert!(!fresh.db(a2).unwrap().mcp_exposed, "opt-out is remembered");
        assert!(fresh.db(b2).unwrap().mcp_exposed);
        assert!(
            fresh.db(c2).unwrap().mcp_exposed,
            "unknown files use the default"
        );
        for id in [a2, b2, c2] {
            assert!(
                fresh.db(id).unwrap().mcp_read_only,
                "Read-Write never survives a restart"
            );
        }
    }

    #[test]
    fn open_databases_are_remembered_in_order_and_forgotten_on_close() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("db-access.json");

        let mut s = AppState::default();
        s.set_settings_store(SettingsStore::load(file.clone()));
        let a = s.add_db(mem("/p/a.db"));
        s.add_db(mem("/p/b.db"));
        s.add_db(mem("/p/c.db"));
        s.add_db(mem("/p/b.db"));
        s.remove_db(a).unwrap();

        let mut fresh = AppState::default();
        fresh.set_settings_store(SettingsStore::load(file));
        assert_eq!(fresh.saved_open_locations(), vec!["/p/b.db", "/p/c.db"]);
        fresh.forget_open("/p/b.db");
        assert_eq!(fresh.saved_open_locations(), vec!["/p/c.db"]);
    }
}

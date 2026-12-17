use crate::error::{AppError, AppResult};
use rusqlite::Connection;
use std::collections::HashMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, RwLock};

/// New databases are visible to MCP clients (read-only) until the user opts out per database.
pub const DEFAULT_EXPOSED: bool = true;
pub const DEFAULT_READ_ONLY: bool = true;

/// One open database and its own MCP access rules.
pub struct OpenDb {
    pub id: u32,
    /// Unique, human-friendly name MCP clients use to pick the database.
    pub alias: String,
    pub path: String,
    pub conn: Connection,
    /// Visible to MCP clients at all. Remembered per file path across restarts.
    pub mcp_exposed: bool,
    /// MCP clients may not write. Always starts true; never remembered.
    pub mcp_read_only: bool,
}

/// State shared by the Tauri commands and the MCP server.
pub struct AppState {
    pub dbs: Vec<OpenDb>,
    next_id: u32,
    /// Master switch for the whole MCP server (per-database flags apply on top).
    pub mcp_enabled: bool,
    access: AccessStore,
}

impl Default for AppState {
    fn default() -> Self {
        Self {
            dbs: Vec::new(),
            next_id: 1,
            mcp_enabled: true,
            access: AccessStore::default(),
        }
    }
}

impl AppState {
    pub fn set_access_store(&mut self, store: AccessStore) {
        self.access = store;
    }

    /// Registers an open connection. Opening the same file twice returns the existing entry.
    pub fn add_db(&mut self, conn: Connection, path: String) -> u32 {
        if let Some(existing) = self.dbs.iter().find(|d| d.path == path) {
            return existing.id;
        }
        let id = self.next_id;
        self.next_id += 1;
        let alias = self.unique_alias(&path);
        let mcp_exposed = self.access.get(&path).unwrap_or(DEFAULT_EXPOSED);
        self.dbs.push(OpenDb {
            id,
            alias,
            path,
            conn,
            mcp_exposed,
            mcp_read_only: DEFAULT_READ_ONLY,
        });
        id
    }

    pub fn remove_db(&mut self, id: u32) -> AppResult<()> {
        let before = self.dbs.len();
        self.dbs.retain(|d| d.id != id);
        if self.dbs.len() == before {
            return Err(AppError::NoDatabase);
        }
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

    /// Changes MCP access for one database. Exposure is remembered for this file path.
    pub fn set_db_mcp(&mut self, id: u32, exposed: bool, read_only: bool) -> AppResult<()> {
        let path = {
            let db = self.db_mut(id)?;
            db.mcp_exposed = exposed;
            db.mcp_read_only = read_only;
            db.path.clone()
        };
        self.access.set(&path, exposed)
    }

    /// Picks the database an MCP call refers to. Databases that are not exposed do not exist
    /// as far as MCP clients can tell.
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
                .find(|&i| self.dbs[i].alias.eq_ignore_ascii_case(n) || self.dbs[i].path == n)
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

    fn unique_alias(&self, path: &str) -> String {
        let stem = Path::new(path)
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

/// Remembers, per database file, whether the user exposed it to MCP clients.
/// Only the exposure choice is stored; Read-Write is never persisted.
#[derive(Default)]
pub struct AccessStore {
    file: Option<PathBuf>,
    exposed: HashMap<String, bool>,
}

impl AccessStore {
    pub fn load(file: PathBuf) -> Self {
        let exposed = fs::read_to_string(&file)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        Self {
            file: Some(file),
            exposed,
        }
    }

    pub fn get(&self, db_path: &str) -> Option<bool> {
        self.exposed.get(db_path).copied()
    }

    pub fn set(&mut self, db_path: &str, exposed: bool) -> AppResult<()> {
        self.exposed.insert(db_path.to_string(), exposed);
        if let Some(file) = &self.file {
            if let Some(parent) = file.parent() {
                fs::create_dir_all(parent)?;
            }
            let text = serde_json::to_string_pretty(&self.exposed)
                .map_err(|e| AppError::Invalid(format!("Cannot save MCP access settings: {e}")))?;
            fs::write(file, text)?;
        }
        Ok(())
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum McpStatus {
    Starting,
    Running,
    Failed(String),
}

/// Runtime facts about the MCP server: port, auth token and bind status.
#[derive(Clone)]
pub struct McpRuntime {
    pub port: u16,
    token: Arc<RwLock<String>>,
    token_path: Arc<PathBuf>,
    status: Arc<Mutex<McpStatus>>,
}

impl McpRuntime {
    /// Loads the token stored in `data_dir` or creates a new one.
    pub fn init(data_dir: &Path, port: u16) -> AppResult<Self> {
        let token_path = data_dir.join("mcp-token");
        let token = load_or_create_token(&token_path)?;
        Ok(Self::with_token(port, token, token_path))
    }

    pub fn with_token(port: u16, token: String, token_path: PathBuf) -> Self {
        Self {
            port,
            token: Arc::new(RwLock::new(token)),
            token_path: Arc::new(token_path),
            status: Arc::new(Mutex::new(McpStatus::Starting)),
        }
    }

    pub fn token(&self) -> String {
        self.token.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Replaces the token (persisting it) and returns the new value.
    pub fn regenerate_token(&self) -> AppResult<String> {
        let new = generate_token()?;
        write_token(&self.token_path, &new)?;
        *self.token.write().unwrap_or_else(|e| e.into_inner()) = new.clone();
        Ok(new)
    }

    pub fn status(&self) -> McpStatus {
        self.status
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub fn set_status(&self, status: McpStatus) {
        *self.status.lock().unwrap_or_else(|e| e.into_inner()) = status;
    }

    pub fn url(&self) -> String {
        format!("http://127.0.0.1:{}/mcp", self.port)
    }
}

fn generate_token() -> std::io::Result<String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|e| std::io::Error::other(e.to_string()))?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

fn load_or_create_token(path: &Path) -> std::io::Result<String> {
    if let Ok(existing) = fs::read_to_string(path) {
        let t = existing.trim();
        if t.len() >= 32 && t.chars().all(|c| c.is_ascii_hexdigit()) {
            return Ok(t.to_string());
        }
    }
    let token = generate_token()?;
    write_token(path, &token)?;
    Ok(token)
}

fn write_token(path: &Path, token: &str) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut options = fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    file.write_all(token.as_bytes())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_is_created_persisted_and_rotated() {
        let dir = tempfile::tempdir().unwrap();
        let rt = McpRuntime::init(dir.path(), 3333).unwrap();
        let first = rt.token();
        assert_eq!(first.len(), 64);
        let again = McpRuntime::init(dir.path(), 3333).unwrap();
        assert_eq!(again.token(), first);
        let rotated = rt.regenerate_token().unwrap();
        assert_ne!(rotated, first);
        assert_eq!(McpRuntime::init(dir.path(), 3333).unwrap().token(), rotated);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(dir.path().join("mcp-token"))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600);
        }
    }

    fn mem() -> Connection {
        Connection::open_in_memory().unwrap()
    }

    #[test]
    fn new_state_and_databases_default_to_safe_values() {
        let mut s = AppState::default();
        assert!(s.mcp_enabled);
        assert!(s.dbs.is_empty());
        let id = s.add_db(mem(), "/p/a.db".into());
        let db = s.db(id).unwrap();
        assert!(db.mcp_exposed);
        assert!(db.mcp_read_only);
        assert!(matches!(s.db(999), Err(AppError::NoDatabase)));
    }

    #[test]
    fn aliases_are_unique_and_same_file_is_not_opened_twice() {
        let mut s = AppState::default();
        let a = s.add_db(mem(), "/one/app.db".into());
        let b = s.add_db(mem(), "/two/app.db".into());
        let c = s.add_db(mem(), "/three/APP.sqlite".into());
        assert_eq!(
            s.add_db(mem(), "/one/app.db".into()),
            a,
            "same path reuses the entry"
        );
        assert_eq!(s.dbs.len(), 3);
        assert_eq!(s.db(a).unwrap().alias, "app");
        assert_eq!(s.db(b).unwrap().alias, "app-2");
        assert_eq!(s.db(c).unwrap().alias, "APP-3");
    }

    #[test]
    fn closing_removes_the_database() {
        let mut s = AppState::default();
        let a = s.add_db(mem(), "/p/a.db".into());
        s.remove_db(a).unwrap();
        assert!(s.dbs.is_empty());
        assert!(s.remove_db(a).is_err());
    }

    #[test]
    fn resolve_requires_a_name_when_several_are_exposed() {
        let mut s = AppState::default();
        assert!(s.resolve_mcp_db(None).is_err(), "nothing open");
        let a = s.add_db(mem(), "/p/alpha.db".into());
        assert_eq!(
            s.resolve_mcp_db(None).unwrap().id,
            a,
            "a single database needs no name"
        );
        let b = s.add_db(mem(), "/p/beta.db".into());
        let err = s.resolve_mcp_db(None).err().unwrap().to_string();
        assert!(err.contains("alpha") && err.contains("beta"), "{err}");
        assert_eq!(s.resolve_mcp_db(Some("BETA")).unwrap().id, b);
        assert_eq!(s.resolve_mcp_db(Some("/p/alpha.db")).unwrap().id, a);
        assert!(s.resolve_mcp_db(Some("gamma")).is_err());
    }

    #[test]
    fn hidden_databases_are_invisible_to_mcp() {
        let mut s = AppState::default();
        let a = s.add_db(mem(), "/p/alpha.db".into());
        let b = s.add_db(mem(), "/p/secret.db".into());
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
        s.set_access_store(AccessStore::load(file.clone()));
        let a = s.add_db(mem(), "/p/a.db".into());
        let b = s.add_db(mem(), "/p/b.db".into());
        s.set_db_mcp(a, false, false).unwrap();
        s.set_db_mcp(b, true, false).unwrap();

        let mut fresh = AppState::default();
        fresh.set_access_store(AccessStore::load(file));
        let a2 = fresh.add_db(mem(), "/p/a.db".into());
        let b2 = fresh.add_db(mem(), "/p/b.db".into());
        let c2 = fresh.add_db(mem(), "/p/never-seen.db".into());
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
    fn corrupt_access_file_falls_back_to_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("db-access.json");
        fs::write(&file, "{ not json").unwrap();
        let store = AccessStore::load(file);
        assert_eq!(store.get("/p/a.db"), None);
    }
}

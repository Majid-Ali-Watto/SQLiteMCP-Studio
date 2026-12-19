//! Runtime facts about the MCP server: port, auth token (persisted, mode 600) and bind status.

use crate::error::AppResult;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};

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
    /// Master switch for the whole server (per-database access applies on top). Starts on.
    enabled: Arc<AtomicBool>,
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
            enabled: Arc::new(AtomicBool::new(true)),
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

    pub fn is_enabled(&self) -> bool {
        self.enabled.load(Ordering::Relaxed)
    }

    pub fn set_enabled(&self, enabled: bool) {
        self.enabled.store(enabled, Ordering::Relaxed);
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
            // A token file made by an older version (or copied in) may be readable by others.
            restrict_to_owner(path)?;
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
    restrict_to_owner(path)
}

/// Mode 600 on unix: only the owner may read the token. (Creating the file with that mode is
/// not enough when the file already exists.)
fn restrict_to_owner(path: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
    }
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn existing_token_file_is_made_private_on_load() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("mcp-token");
        let token = "ab".repeat(32);
        fs::write(&path, &token).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        assert_eq!(McpRuntime::init(dir.path(), 3333).unwrap().token(), token);
        let mode = fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[test]
    fn token_is_created_persisted_and_rotated() {
        let dir = tempfile::tempdir().unwrap();
        let rt = McpRuntime::init(dir.path(), 3333).unwrap();
        let first = rt.token();
        assert_eq!(first.len(), 64);
        assert!(rt.is_enabled(), "the server starts switched on");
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
}

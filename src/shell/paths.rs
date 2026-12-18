//! Where the app keeps its files. The folder is the same one earlier (Tauri) versions used, so
//! the MCP token, remembered databases and preferences carry over.

use std::path::PathBuf;

/// Folder name inside the platform data directory.
pub const APP_ID: &str = "dev.sqlitemcp.studio";

/// `$XDG_DATA_HOME/dev.sqlitemcp.studio` (default `~/.local/share/...`) on Linux,
/// `~/Library/Application Support/...` on macOS, `%APPDATA%\...` on Windows.
pub fn data_dir() -> PathBuf {
    platform_data_home().join(APP_ID)
}

fn env_path(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

fn home() -> PathBuf {
    env_path("HOME")
        .or_else(|| env_path("USERPROFILE"))
        .unwrap_or_else(std::env::temp_dir)
}

#[cfg(target_os = "macos")]
fn platform_data_home() -> PathBuf {
    home().join("Library/Application Support")
}

#[cfg(windows)]
fn platform_data_home() -> PathBuf {
    env_path("APPDATA").unwrap_or_else(|| home().join("AppData/Roaming"))
}

#[cfg(not(any(target_os = "macos", windows)))]
fn platform_data_home() -> PathBuf {
    env_path("XDG_DATA_HOME").unwrap_or_else(|| home().join(".local/share"))
}

/// Per-user runtime folder for the single-instance socket.
#[cfg(unix)]
pub fn runtime_dir() -> PathBuf {
    env_path("XDG_RUNTIME_DIR").unwrap_or_else(data_dir)
}

/// `$XDG_CONFIG_HOME` (default `~/.config`), where login items live on Linux.
#[cfg(target_os = "linux")]
pub fn config_home() -> PathBuf {
    env_path("XDG_CONFIG_HOME").unwrap_or_else(|| home().join(".config"))
}

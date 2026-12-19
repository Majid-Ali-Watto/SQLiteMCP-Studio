//! Append-only audit trail of MCP writes: when, which database, the SQL text and the rows
//! affected. It never holds row data. It is written whether or not the window is open.
//! The file is `mcp-audit.log` in the app data dir (mode 0600). When it reaches the size cap it
//! is moved to `mcp-audit.log.1` (replacing the previous one), so at most two files are kept.

use serde_json::json;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

/// Size at which the log is rotated.
pub const MAX_LOG_BYTES: u64 = 5 * 1024 * 1024;

/// One successful MCP write.
pub struct AuditEntry<'a> {
    pub database: &'a str,
    /// The database's file path.
    pub path: &'a str,
    pub sql: &'a str,
    pub rows_affected: usize,
}

#[derive(Clone)]
pub struct AuditLog {
    path: Arc<PathBuf>,
    max_bytes: u64,
}

impl AuditLog {
    pub fn new(path: PathBuf) -> Self {
        Self::with_max_bytes(path, MAX_LOG_BYTES)
    }

    pub fn with_max_bytes(path: PathBuf, max_bytes: u64) -> Self {
        Self {
            path: Arc::new(path),
            max_bytes,
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Appends one line (JSON) for `entry`.
    pub fn record(&self, entry: &AuditEntry<'_>) -> io::Result<()> {
        let line = json!({
            "time": utc_timestamp(now_secs()),
            "database": entry.database,
            "path": entry.path,
            "sql": entry.sql,
            "rows_affected": entry.rows_affected,
        });
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent)?;
        }
        let size = fs::metadata(&*self.path).map(|m| m.len()).unwrap_or(0);
        if size >= self.max_bytes {
            fs::rename(&*self.path, rotated(&self.path))?;
        }
        let mut options = fs::OpenOptions::new();
        options.create(true).append(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&*self.path)?;
        writeln!(file, "{line}")
    }
}

fn rotated(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".1");
    PathBuf::from(name)
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// ISO 8601 UTC time for Unix seconds (`2026-12-20T10:15:00Z`), without a date crate.
fn utc_timestamp(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    // Howard Hinnant's civil-from-days.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(sql: &str) -> AuditEntry<'_> {
        AuditEntry {
            database: "main",
            path: "/p/main.db",
            sql,
            rows_affected: 2,
        }
    }

    #[test]
    fn timestamps_are_utc_iso_8601() {
        assert_eq!(utc_timestamp(0), "1970-01-01T00:00:00Z");
        assert_eq!(utc_timestamp(1_767_225_600), "2026-01-01T00:00:00Z");
        assert_eq!(
            utc_timestamp(1_767_225_600 + 86_400 * 59 + 3_661),
            "2026-03-01T01:01:01Z"
        );
    }

    #[test]
    fn appends_one_json_line_per_write() {
        let dir = tempfile::tempdir().unwrap();
        let log = AuditLog::new(dir.path().join("mcp-audit.log"));
        log.record(&entry("UPDATE users SET name = 'x'")).unwrap();
        log.record(&entry("DELETE FROM users")).unwrap();
        let text = fs::read_to_string(log.path()).unwrap();
        let lines: Vec<serde_json::Value> = text
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0]["sql"], "UPDATE users SET name = 'x'");
        assert_eq!(lines[0]["database"], "main");
        assert_eq!(lines[0]["path"], "/p/main.db");
        assert_eq!(lines[1]["rows_affected"], 2);
        assert!(lines[0]["time"].as_str().unwrap().ends_with('Z'));
    }

    #[test]
    fn rotates_when_full_and_keeps_one_previous_file() {
        let dir = tempfile::tempdir().unwrap();
        let log = AuditLog::with_max_bytes(dir.path().join("mcp-audit.log"), 200);
        for i in 0..20 {
            log.record(&entry(&format!("UPDATE t SET a = {i}")))
                .unwrap();
        }
        let current = fs::metadata(log.path()).unwrap().len();
        assert!(current < 400, "current file stays near the cap: {current}");
        assert!(rotated(log.path()).exists());
    }

    #[cfg(unix)]
    #[test]
    fn log_is_created_mode_600() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let log = AuditLog::new(dir.path().join("mcp-audit.log"));
        log.record(&entry("UPDATE t SET a = 1")).unwrap();
        let mode = fs::metadata(log.path()).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
}

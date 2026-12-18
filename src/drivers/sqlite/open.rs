//! Opening database files safely, and the file facts shown in the UI.

use crate::domain::DbInfo;
use crate::error::{AppError, AppResult};
use rusqlite::config::DbConfig;
use rusqlite::{Connection, OpenFlags};
use std::path::Path;
use std::time::Duration;

/// Negative `cache_size` means KiB rather than pages.
const CACHE_SIZE_KIB: i64 = -1024;

/// Opens an existing file and returns the connection with the file's canonical path.
pub(super) fn open_file(path: &str) -> AppResult<(Connection, String)> {
    let p = Path::new(path);
    let meta = std::fs::metadata(p)
        .map_err(|e| AppError::Invalid(format!("Cannot open '{path}': {e}")))?;
    if !meta.is_file() {
        return Err(AppError::Invalid(format!("'{path}' is not a file")));
    }

    // Never create a new database by accident; fall back to read-only for locked-down files.
    let conn = Connection::open_with_flags(
        p,
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .or_else(|_| {
        Connection::open_with_flags(
            p,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
    })?;

    // The file is untrusted input: views/triggers inside it must not call unsafe functions.
    conn.set_db_config(DbConfig::SQLITE_DBCONFIG_TRUSTED_SCHEMA, false)?;
    conn.busy_timeout(Duration::from_secs(5))?;
    // Page cache per open database: 1 MiB instead of SQLite's 2 MiB default. A viewer reads
    // pages once per screen; the OS file cache serves repeats.
    conn.pragma_update(None, "cache_size", CACHE_SIZE_KIB)?;
    conn.query_row("SELECT COUNT(*) FROM sqlite_master", [], |r| {
        r.get::<_, i64>(0)
    })
    .map_err(|_| AppError::Invalid(format!("'{path}' is not a valid SQLite database")))?;

    Ok((conn, canonical(path)))
}

/// Creates a new, empty database file. Refuses a path that already exists.
pub(super) fn create_file(path: &str) -> AppResult<()> {
    let p = Path::new(path);
    if p.exists() {
        return Err(AppError::Invalid(format!(
            "'{path}' already exists. Use Open Database to open it."
        )));
    }
    let conn = Connection::open_with_flags(
        p,
        OpenFlags::SQLITE_OPEN_READ_WRITE
            | OpenFlags::SQLITE_OPEN_CREATE
            | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    // Writing the header makes the file a real (empty) database rather than a 0-byte file.
    conn.pragma_update(None, "user_version", 0)?;
    Ok(())
}

fn canonical(path: &str) -> String {
    std::fs::canonicalize(path)
        .map(|c| c.to_string_lossy().into_owned())
        .unwrap_or_else(|_| path.to_string())
}

/// Metadata for a database file (no connection needed).
pub(super) fn file_info(path: &str) -> AppResult<DbInfo> {
    let p = Path::new(path);
    let meta = std::fs::metadata(p)
        .map_err(|e| AppError::Invalid(format!("Cannot read '{path}': {e}")))?;
    Ok(DbInfo {
        engine: "SQLite",
        engine_version: rusqlite::version().to_string(),
        file_name: p
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.to_string()),
        file_size: meta.len(),
        path: canonical(path),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_reports_metadata_and_rejects_non_databases() {
        let dir = tempfile::tempdir().unwrap();
        let good = dir.path().join("a.db");
        Connection::open(&good)
            .unwrap()
            .execute_batch("CREATE TABLE t(x);")
            .unwrap();
        let (conn, path) = open_file(good.to_str().unwrap()).unwrap();
        let cache: i64 = conn
            .pragma_query_value(None, "cache_size", |r| r.get(0))
            .unwrap();
        assert_eq!(cache, CACHE_SIZE_KIB);
        let info = file_info(&path).unwrap();
        assert_eq!(info.file_name, "a.db");
        assert_eq!(info.engine, "SQLite");
        assert!(info.file_size > 0);
        assert!(!info.engine_version.is_empty());

        let bad = dir.path().join("b.db");
        std::fs::write(
            &bad,
            "this is definitely not sqlite, just plain text padding....",
        )
        .unwrap();
        assert!(open_file(bad.to_str().unwrap()).is_err());

        let missing = dir.path().join("nope.db");
        assert!(open_file(missing.to_str().unwrap()).is_err());
        assert!(!missing.exists(), "opening must never create a file");
    }

    #[test]
    fn create_makes_an_empty_database_and_never_overwrites() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("new.db");
        let p = path.to_str().unwrap();
        create_file(p).unwrap();
        assert!(std::fs::metadata(&path).unwrap().len() > 0);
        let (conn, _) = open_file(p).unwrap();
        conn.execute_batch("CREATE TABLE t(x)").unwrap();
        drop(conn);
        assert!(create_file(p).is_err());
        let (conn, _) = open_file(p).unwrap();
        let n: i64 = conn
            .query_row("SELECT COUNT(*) FROM sqlite_master", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 1, "an existing file must be left as it was");
    }
}

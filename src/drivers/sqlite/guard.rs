//! Guarded SQL for MCP clients: enforced by SQLite itself (authorizer + `readonly()` +
//! progress-handler deadline), never by looking at keywords. See docs/SECURITY.md.

use super::query::{collect_rows, elapsed_ms, Budget};
use crate::domain::{Access, GuardOpts, QueryResult};
use crate::error::{AppError, AppResult};
use rusqlite::hooks::{AuthAction, AuthContext, Authorization};
use rusqlite::limits::Limit;
use rusqlite::Connection;
use std::time::{Duration, Instant};

const INTROSPECTION_PRAGMAS: [&str; 9] = [
    "table_info",
    "table_xinfo",
    "table_list",
    "foreign_key_list",
    "index_list",
    "index_info",
    "index_xinfo",
    "database_list",
    "collation_list",
];

/// Functions denied even though the rest are allowed. `load_extension` runs native code;
/// `fts3_tokenizer` can register a tokenizer (native code pointer) and is only needed to write FTS
/// schema, so it is refused outright.
const DENIED_FUNCTIONS: [&str; 2] = ["load_extension", "fts3_tokenizer"];

fn is_introspection_pragma(name: &str) -> bool {
    INTROSPECTION_PRAGMAS
        .iter()
        .any(|p| p.eq_ignore_ascii_case(name))
}

fn policy(action: AuthAction<'_>, access: Access) -> Authorization {
    match action {
        AuthAction::Select | AuthAction::Recursive | AuthAction::Read { .. } => {
            Authorization::Allow
        }
        // Table-valued `pragma_*()` functions and plain PRAGMA statements are compiled through the
        // authorizer as PRAGMA actions. Only schema introspection is allowed; nothing that sets state.
        AuthAction::Pragma { pragma_name, .. } if is_introspection_pragma(pragma_name) => {
            Authorization::Allow
        }
        AuthAction::Function { function_name } => {
            if DENIED_FUNCTIONS
                .iter()
                .any(|f| f.eq_ignore_ascii_case(function_name))
            {
                Authorization::Deny
            } else {
                Authorization::Allow
            }
        }
        AuthAction::Insert { table_name }
        | AuthAction::Delete { table_name }
        | AuthAction::Update { table_name, .. }
            if access == Access::ReadWrite && !table_name.starts_with("sqlite_") =>
        {
            Authorization::Allow
        }
        _ => Authorization::Deny,
    }
}

fn install_guard(conn: &mut Connection, access: Access, timeout: Duration) -> AppResult<()> {
    conn.authorizer(Some(move |ctx: AuthContext<'_>| policy(ctx.action, access)))?;
    let deadline = Instant::now() + timeout;
    conn.progress_handler(1_000, Some(move || Instant::now() > deadline))?;
    Ok(())
}

fn remove_guard(conn: &mut Connection) {
    // Clearing cannot meaningfully fail; the next install replaces both handlers anyway.
    let _ = conn.authorizer(None::<fn(AuthContext<'_>) -> Authorization>);
    let _ = conn.progress_handler(0, None::<fn() -> bool>);
}

fn map_guarded_error(err: rusqlite::Error, access: Access, timeout: Duration) -> AppError {
    let msg = err.to_string();
    if matches!(err, rusqlite::Error::MultipleStatement) {
        return AppError::Invalid("Only one SQL statement is allowed per call".into());
    }
    // SQLite says "not authorized" when preparing and "authorization denied" when running.
    if msg.contains("not authorized") || msg.contains("authorization denied") {
        let allowed = match access {
            Access::ReadOnly => "read_query only permits SELECT-style reads",
            Access::ReadWrite => "write_query only permits INSERT, UPDATE and DELETE",
        };
        return AppError::Denied(format!("Statement not permitted: {allowed} ({msg})"));
    }
    if msg.contains("interrupted") {
        return AppError::Invalid(format!(
            "Query exceeded the {}s time limit and was stopped",
            timeout.as_secs()
        ));
    }
    AppError::Sqlite(err)
}

/// Runs one statement under the MCP safety rules. The authorizer, the deadline and the lower
/// value-size limit are set only for the duration of the call (the caller holds the state
/// lock), and restored afterwards on success, error and panic alike, so the UI's own queries
/// are never restricted.
pub(super) fn run_guarded(
    conn: &mut Connection,
    sql: &str,
    access: Access,
    opts: GuardOpts,
) -> AppResult<QueryResult> {
    let previous_length = conn.limit(Limit::SQLITE_LIMIT_LENGTH)?;
    conn.set_limit(Limit::SQLITE_LIMIT_LENGTH, opts.max_value_bytes)?;
    let outcome = match install_guard(conn, access, opts.timeout) {
        Err(e) => Ok(Err(e)),
        Ok(()) => std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            run_guarded_inner(conn, sql, access, opts)
        })),
    };
    remove_guard(conn);
    // Restoring a limit that was just read cannot meaningfully fail.
    let _ = conn.set_limit(Limit::SQLITE_LIMIT_LENGTH, previous_length);
    match outcome {
        Ok(result) => result,
        Err(panic) => std::panic::resume_unwind(panic),
    }
}

fn run_guarded_inner(
    conn: &Connection,
    sql: &str,
    access: Access,
    opts: GuardOpts,
) -> AppResult<QueryResult> {
    let start = Instant::now();
    let map = |e| map_guarded_error(e, access, opts.timeout);

    let mut stmt = conn.prepare(sql).map_err(map)?;
    match access {
        Access::ReadOnly if !stmt.readonly() => {
            return Err(AppError::Denied(
                "read_query only accepts read-only statements; use write_query to modify data"
                    .into(),
            ))
        }
        Access::ReadWrite if stmt.readonly() => {
            return Err(AppError::Denied(
                "write_query only accepts INSERT, UPDATE or DELETE; use read_query to read data"
                    .into(),
            ))
        }
        _ => {}
    }

    let cap = if access == Access::ReadOnly && !has_limit_keyword(sql) {
        opts.default_rows
    } else {
        opts.max_rows
    };

    let mut result = QueryResult::empty();
    if stmt.column_count() > 0 {
        let budget = Budget {
            cell_chars: opts.max_cell_chars,
            bytes: opts.max_result_bytes,
        };
        let (columns, rows, truncated) = collect_rows(&mut stmt, cap, Some(budget)).map_err(map)?;
        result.columns = columns;
        result.rows = rows;
        result.truncated = truncated;
        result.returns_rows = true;
        if access == Access::ReadWrite {
            result.rows_affected = conn.changes() as usize;
        }
    } else {
        result.rows_affected = stmt.execute([]).map_err(map)?;
    }
    result.execution_time_ms = elapsed_ms(start);
    Ok(result)
}

/// True when the SQL contains a bare `LIMIT` keyword (ignoring strings, quoted names and comments).
fn has_limit_keyword(sql: &str) -> bool {
    let b = sql.as_bytes();
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'\'' | b'"' | b'`' => {
                let q = b[i];
                i += 1;
                while i < b.len() {
                    if b[i] == q {
                        if b.get(i + 1) == Some(&q) {
                            i += 2;
                            continue;
                        }
                        break;
                    }
                    i += 1;
                }
                i += 1;
            }
            b'[' => {
                while i < b.len() && b[i] != b']' {
                    i += 1;
                }
                i += 1;
            }
            b'-' if b.get(i + 1) == Some(&b'-') => {
                while i < b.len() && b[i] != b'\n' {
                    i += 1;
                }
            }
            b'/' if b.get(i + 1) == Some(&b'*') => {
                i += 2;
                while i + 1 < b.len() && !(b[i] == b'*' && b[i + 1] == b'/') {
                    i += 1;
                }
                i += 2;
            }
            c if c.is_ascii_alphabetic() || c == b'_' => {
                let start = i;
                while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                    i += 1;
                }
                if sql[start..i].eq_ignore_ascii_case("limit") {
                    return true;
                }
            }
            _ => i += 1,
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::super::test_support::{fixture, many_rows, object_count};
    use super::*;
    use crate::domain::limits::{MCP_DEFAULT_ROWS, MCP_MAX_ROWS};
    use serde_json::Value;

    fn read(conn: &mut Connection, sql: &str) -> AppResult<QueryResult> {
        run_guarded(conn, sql, Access::ReadOnly, GuardOpts::default())
    }
    fn write(conn: &mut Connection, sql: &str) -> AppResult<QueryResult> {
        run_guarded(conn, sql, Access::ReadWrite, GuardOpts::default())
    }

    #[test]
    fn guarded_read_allows_selects() {
        let mut conn = fixture();
        assert_eq!(
            read(&mut conn, "SELECT * FROM users").unwrap().rows.len(),
            3
        );
        assert_eq!(
            read(&mut conn, "WITH x AS (SELECT 1 AS a) SELECT a FROM x")
                .unwrap()
                .rows
                .len(),
            1
        );
        assert!(read(&mut conn, "SELECT * FROM pragma_table_info('users')").is_ok());
        assert!(read(&mut conn, "PRAGMA table_info(users)").is_ok());
        assert!(read(&mut conn, "PRAGMA foreign_key_list(orders)").is_ok());
        assert!(read(&mut conn, "SELECT sql FROM sqlite_master").is_ok());
        assert!(read(&mut conn, "EXPLAIN QUERY PLAN SELECT * FROM users").is_ok());
    }

    #[test]
    fn guarded_read_blocks_everything_else() {
        let mut conn = fixture();
        for sql in [
            "INSERT INTO users (name) VALUES ('x')",
            "UPDATE users SET name = 'x'",
            "DELETE FROM users",
            "DROP TABLE users",
            "CREATE TABLE z (a)",
            "ALTER TABLE users ADD COLUMN q",
            "ATTACH DATABASE ':memory:' AS other",
            "PRAGMA writable_schema = 1",
            "PRAGMA user_version = 3",
            "PRAGMA journal_mode = DELETE",
            "SELECT * FROM pragma_user_version",
            "VACUUM",
            "BEGIN",
            "SAVEPOINT s",
            "WITH d AS (SELECT 1) DELETE FROM users",
            "SELECT 1; DELETE FROM users",
            "SELECT load_extension('x')",
        ] {
            assert!(read(&mut conn, sql).is_err(), "must be blocked: {sql}");
        }
        let n: i64 = conn
            .query_row("SELECT COUNT(*) FROM users", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 3, "data untouched");
        assert!(conn.prepare("SELECT 1").is_ok());
    }

    #[test]
    fn guarded_authorizer_is_removed_afterwards() {
        let mut conn = fixture();
        let _ = read(&mut conn, "SELECT 1");
        conn.execute_batch("CREATE TABLE after (a); PRAGMA user_version = 3;")
            .unwrap();
        let _ = write(&mut conn, "INSERT INTO users (name) VALUES ('q')");
        conn.execute_batch("CREATE TABLE after2 (a);").unwrap();
    }

    #[test]
    fn guarded_read_applies_default_and_explicit_limits() {
        let mut conn = many_rows(1500);
        let r = read(&mut conn, "SELECT n FROM t").unwrap();
        assert_eq!(r.rows.len(), MCP_DEFAULT_ROWS);
        assert!(r.truncated);
        let r = read(&mut conn, "SELECT n FROM t LIMIT 500").unwrap();
        assert_eq!(r.rows.len(), 500);
        assert!(!r.truncated);
        let r = read(&mut conn, "select n from t limit 5000").unwrap();
        assert_eq!(r.rows.len(), MCP_MAX_ROWS);
        assert!(r.truncated);
        let r = read(&mut conn, "SELECT 'limit' AS word FROM t").unwrap();
        assert_eq!(
            r.rows.len(),
            MCP_DEFAULT_ROWS,
            "string literal 'limit' is not a LIMIT clause"
        );
    }

    #[test]
    fn guarded_write_allows_only_dml() {
        let mut conn = fixture();
        let r = write(&mut conn, "INSERT INTO users (name) VALUES ('zed')").unwrap();
        assert_eq!(r.rows_affected, 1);
        let r = write(&mut conn, "UPDATE users SET score = 0").unwrap();
        assert_eq!(r.rows_affected, 4);
        let r = write(&mut conn, "DELETE FROM orders WHERE total < 100").unwrap();
        assert_eq!(r.rows_affected, 1);
        let r = write(
            &mut conn,
            "INSERT INTO users (name) VALUES ('ret') RETURNING id",
        )
        .unwrap();
        assert!(r.returns_rows);
        assert_eq!(r.rows_affected, 1);

        for sql in [
            "SELECT * FROM users",
            "DROP TABLE users",
            "CREATE TABLE z (a)",
            "CREATE TRIGGER tr AFTER INSERT ON users BEGIN SELECT 1; END",
            "ALTER TABLE users RENAME TO u2",
            "ATTACH DATABASE ':memory:' AS other",
            "PRAGMA user_version = 5",
            "DELETE FROM sqlite_master",
            "UPDATE sqlite_master SET sql = ''",
            "INSERT INTO users (name) VALUES ('a'); DROP TABLE users",
            "BEGIN",
        ] {
            assert!(write(&mut conn, sql).is_err(), "must be blocked: {sql}");
        }
        assert_eq!(object_count(&conn), 3);
    }

    #[test]
    fn guarded_query_times_out() {
        let mut conn = fixture();
        let opts = GuardOpts {
            timeout: Duration::from_millis(150),
            ..GuardOpts::default()
        };
        let started = Instant::now();
        let err = run_guarded(
            &mut conn,
            "WITH RECURSIVE c(x) AS (SELECT 1 UNION ALL SELECT x+1 FROM c) SELECT COUNT(*) FROM c",
            Access::ReadOnly,
            opts,
        )
        .unwrap_err();
        assert!(started.elapsed() < Duration::from_secs(5));
        assert!(err.to_string().contains("time limit"), "{err}");
        assert!(
            read(&mut conn, "SELECT 1").is_ok(),
            "connection still usable"
        );
    }

    #[test]
    fn file_writing_and_native_loading_functions_are_denied_for_reads() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("copy.db");
        let vacuum = format!("VACUUM INTO '{}'", target.display());
        assert!(read(&mut fixture(), &vacuum).is_err());
        // write_query only checks `readonly()`, so the authorizer is what stops VACUUM INTO here.
        let err = write(&mut fixture(), &vacuum).unwrap_err().to_string();
        assert!(
            err.contains("not permitted"),
            "denied by the authorizer: {err}"
        );
        assert!(!target.exists(), "VACUUM INTO must not write a file");

        for sql in [
            "SELECT fts3_tokenizer('simple')",
            "SELECT fts3_tokenizer('simple', x'00')",
            "SELECT load_extension('x')",
        ] {
            let err = read(&mut fixture(), sql).unwrap_err().to_string();
            assert!(err.contains("not authorized"), "{sql}: {err}");
        }
    }

    #[test]
    fn value_size_limit_applies_during_the_call_and_is_restored() {
        let mut conn = fixture();
        let before = conn.limit(Limit::SQLITE_LIMIT_LENGTH).unwrap();
        let opts = GuardOpts {
            max_value_bytes: 1_000,
            ..GuardOpts::default()
        };
        for sql in [
            "SELECT length(zeroblob(5000))",
            "SELECT hex(zeroblob(2000))",
        ] {
            let r = run_guarded(&mut conn, sql, Access::ReadOnly, opts);
            assert!(r.is_err(), "{sql} must hit the size limit");
        }
        let small = run_guarded(
            &mut conn,
            "SELECT length(zeroblob(500))",
            Access::ReadOnly,
            opts,
        );
        assert!(small.is_ok());
        assert_eq!(
            conn.limit(Limit::SQLITE_LIMIT_LENGTH).unwrap(),
            before,
            "limit restored"
        );
        assert!(conn
            .query_row("SELECT length(zeroblob(5000))", [], |_| Ok(()))
            .is_ok());
    }

    #[test]
    fn mcp_results_cut_long_cells_and_stop_at_the_byte_budget() {
        let mut conn = fixture();
        conn.execute_batch(
            "CREATE TABLE big (s TEXT);
             WITH RECURSIVE c(x) AS (SELECT 1 UNION ALL SELECT x+1 FROM c WHERE x < 40)
             INSERT INTO big SELECT replace(hex(zeroblob(50000)), '0', 'x') FROM c;",
        )
        .unwrap();
        let r = read(&mut conn, "SELECT s FROM big LIMIT 40").unwrap();
        assert_eq!(r.rows.len(), 40);
        assert!(!r.truncated);
        assert_eq!(
            r.rows[0][0],
            Value::from(format!("{}… (100000 chars)", "x".repeat(2_000)))
        );

        // Each cut cell is about 2 KB: a 10 KB budget keeps four rows and marks the rest.
        let small = GuardOpts {
            max_result_bytes: 10_000,
            ..GuardOpts::default()
        };
        let r = run_guarded(
            &mut conn,
            "SELECT s FROM big LIMIT 40",
            Access::ReadOnly,
            small,
        )
        .unwrap();
        assert_eq!(r.rows.len(), 4);
        assert!(r.truncated);
    }

    #[test]
    fn limit_keyword_detection() {
        assert!(has_limit_keyword("select * from t limit 5"));
        assert!(has_limit_keyword("SELECT * FROM t LIMIT 1 OFFSET 2"));
        assert!(!has_limit_keyword("select 'limit' from t"));
        assert!(!has_limit_keyword("select \"limit\" from t"));
        assert!(!has_limit_keyword("select [limit] from t"));
        assert!(!has_limit_keyword("select * from t -- limit 5\n"));
        assert!(!has_limit_keyword("select /* limit */ * from t"));
        assert!(!has_limit_keyword("select unlimited from t"));
        assert!(has_limit_keyword("select 'it''s' from t limit 3"));
    }
}

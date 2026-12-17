//! All SQLite logic. Commands and the MCP server call into this module so the UI and
//! AI clients behave identically.

use crate::error::{AppError, AppResult};
use fallible_iterator::FallibleIterator;
use rusqlite::config::DbConfig;
use rusqlite::hooks::{AuthAction, AuthContext, Authorization};
use rusqlite::types::ValueRef;
use rusqlite::{Connection, OpenFlags, Statement};
use serde::Serialize;
use serde_json::Value;
use std::path::Path;
use std::time::{Duration, Instant};

/// Row cap for the UI SQL editor.
pub const UI_MAX_ROWS: usize = 5_000;
/// Rows returned by an MCP `read_query` that has no `LIMIT`.
pub const MCP_DEFAULT_ROWS: usize = 200;
/// Hard cap for MCP queries, even with an explicit `LIMIT`.
pub const MCP_MAX_ROWS: usize = 1_000;
/// Time budget for one MCP query.
pub const MCP_TIMEOUT: Duration = Duration::from_secs(10);
/// Largest page the data browser may request.
pub const MAX_PAGE_SIZE: usize = 10_000;

/// Integers above this are sent as strings so JavaScript does not lose precision.
const MAX_SAFE_INT: u64 = 9_007_199_254_740_991;

// ---------------------------------------------------------------------------
// Types
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
pub struct DbInfo {
    pub file_name: String,
    pub file_size: u64,
    pub sqlite_version: String,
    pub path: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct ColumnInfo {
    pub cid: i64,
    pub name: String,
    pub data_type: String,
    pub not_null: bool,
    pub default_value: Option<String>,
    /// 1-based position in the primary key, 0 when the column is not part of it.
    pub pk: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct ForeignKey {
    pub id: i64,
    pub seq: i64,
    pub table: String,
    pub from: String,
    pub to: Option<String>,
    pub on_update: String,
    pub on_delete: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct TableInfo {
    pub name: String,
    /// `"table"` or `"view"`.
    pub kind: String,
    pub sql: Option<String>,
    pub columns: Vec<ColumnInfo>,
    pub foreign_keys: Vec<ForeignKey>,
}

#[derive(Debug, Clone, Serialize)]
pub struct IndexInfo {
    pub name: String,
    pub table: String,
    pub unique: bool,
    pub sql: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Schema {
    pub tables: Vec<TableInfo>,
    pub views: Vec<TableInfo>,
    pub indexes: Vec<IndexInfo>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ObjectRef {
    pub name: String,
    #[serde(rename = "type")]
    pub kind: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct TableData {
    pub columns: Vec<String>,
    pub rows: Vec<Vec<Value>>,
    pub total_rows: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct QueryResult {
    pub columns: Vec<String>,
    pub rows: Vec<Vec<Value>>,
    pub rows_affected: usize,
    pub execution_time_ms: f64,
    pub truncated: bool,
    /// True when the statement produced a result set (SELECT, PRAGMA, EXPLAIN, RETURNING).
    pub returns_rows: bool,
}

// ---------------------------------------------------------------------------
// Open / metadata
// ---------------------------------------------------------------------------

pub fn open(path: &str) -> AppResult<(Connection, DbInfo)> {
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
    conn.query_row("SELECT COUNT(*) FROM sqlite_master", [], |r| {
        r.get::<_, i64>(0)
    })
    .map_err(|_| AppError::Invalid(format!("'{path}' is not a valid SQLite database")))?;

    let info = file_info(path)?;
    Ok((conn, info))
}

/// Metadata for a database file (no connection needed).
pub fn file_info(path: &str) -> AppResult<DbInfo> {
    let p = Path::new(path);
    let meta = std::fs::metadata(p)
        .map_err(|e| AppError::Invalid(format!("Cannot read '{path}': {e}")))?;
    let full_path = std::fs::canonicalize(p)
        .map(|c| c.to_string_lossy().into_owned())
        .unwrap_or_else(|_| path.to_string());
    Ok(DbInfo {
        file_name: p
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.to_string()),
        file_size: meta.len(),
        sqlite_version: rusqlite::version().to_string(),
        path: full_path,
    })
}

pub fn quote_ident(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

/// Returns the canonical (stored) name of a table or view, matching case-insensitively.
fn resolve_object(conn: &Connection, name: &str) -> AppResult<(String, String)> {
    conn.query_row(
        "SELECT name, type FROM sqlite_master \
         WHERE type IN ('table','view') AND name = ?1 COLLATE NOCASE \
         ORDER BY (name = ?1) DESC LIMIT 1",
        [name],
        |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
    )
    .map_err(|e| match e {
        rusqlite::Error::QueryReturnedNoRows => {
            AppError::Invalid(format!("Unknown table or view: '{name}'"))
        }
        other => AppError::Sqlite(other),
    })
}

fn table_columns(conn: &Connection, table: &str) -> AppResult<Vec<ColumnInfo>> {
    let mut stmt = conn.prepare(
        "SELECT cid, name, type, \"notnull\", dflt_value, pk FROM pragma_table_info(?1)",
    )?;
    let cols = stmt
        .query_map([table], |r| {
            Ok(ColumnInfo {
                cid: r.get(0)?,
                name: r.get(1)?,
                data_type: r.get(2)?,
                not_null: r.get::<_, i64>(3)? != 0,
                default_value: r.get(4)?,
                pk: r.get(5)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(cols)
}

fn table_foreign_keys(conn: &Connection, table: &str) -> AppResult<Vec<ForeignKey>> {
    let mut stmt = conn.prepare(
        "SELECT id, seq, \"table\", \"from\", \"to\", on_update, on_delete \
         FROM pragma_foreign_key_list(?1)",
    )?;
    let fks = stmt
        .query_map([table], |r| {
            Ok(ForeignKey {
                id: r.get(0)?,
                seq: r.get(1)?,
                table: r.get(2)?,
                from: r.get(3)?,
                to: r.get(4)?,
                on_update: r.get(5)?,
                on_delete: r.get(6)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(fks)
}

pub fn describe_table(conn: &Connection, name: &str) -> AppResult<TableInfo> {
    let (canonical, kind) = resolve_object(conn, name)?;
    let sql: Option<String> = conn.query_row(
        "SELECT sql FROM sqlite_master WHERE name = ?1 AND type IN ('table','view')",
        [&canonical],
        |r| r.get(0),
    )?;
    Ok(TableInfo {
        columns: table_columns(conn, &canonical)?,
        foreign_keys: if kind == "table" {
            table_foreign_keys(conn, &canonical)?
        } else {
            Vec::new()
        },
        name: canonical,
        kind,
        sql,
    })
}

pub fn list_objects(conn: &Connection) -> AppResult<Vec<ObjectRef>> {
    let mut stmt = conn.prepare(
        "SELECT name, type FROM sqlite_master \
         WHERE type IN ('table','view') AND substr(name, 1, 7) <> 'sqlite_' \
         ORDER BY type, name COLLATE NOCASE",
    )?;
    let rows = stmt
        .query_map([], |r| {
            Ok(ObjectRef {
                name: r.get(0)?,
                kind: r.get(1)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

pub fn get_schema(conn: &Connection) -> AppResult<Schema> {
    let mut tables = Vec::new();
    let mut views = Vec::new();
    for obj in list_objects(conn)? {
        let info = describe_table(conn, &obj.name)?;
        if info.kind == "view" {
            views.push(info);
        } else {
            tables.push(info);
        }
    }

    let mut stmt = conn.prepare(
        "SELECT name, tbl_name, sql FROM sqlite_master \
         WHERE type = 'index' AND substr(name, 1, 7) <> 'sqlite_' \
         ORDER BY tbl_name COLLATE NOCASE, name COLLATE NOCASE",
    )?;
    let indexes = stmt
        .query_map([], |r| {
            let sql: Option<String> = r.get(2)?;
            let unique = sql
                .as_deref()
                .map(|s| {
                    s.trim_start()
                        .to_ascii_uppercase()
                        .starts_with("CREATE UNIQUE")
                })
                .unwrap_or(false);
            Ok(IndexInfo {
                name: r.get(0)?,
                table: r.get(1)?,
                unique,
                sql,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;

    Ok(Schema {
        tables,
        views,
        indexes,
    })
}

// ---------------------------------------------------------------------------
// Value conversion
// ---------------------------------------------------------------------------

pub fn value_to_json(v: ValueRef<'_>) -> Value {
    match v {
        ValueRef::Null => Value::Null,
        ValueRef::Integer(i) => {
            if i.unsigned_abs() > MAX_SAFE_INT {
                Value::String(i.to_string())
            } else {
                Value::from(i)
            }
        }
        ValueRef::Real(f) => serde_json::Number::from_f64(f)
            .map(Value::Number)
            .unwrap_or(Value::Null),
        ValueRef::Text(t) => Value::String(String::from_utf8_lossy(t).into_owned()),
        ValueRef::Blob(b) => Value::String(format!("<BLOB: {} bytes>", b.len())),
    }
}

fn collect_rows(
    stmt: &mut Statement<'_>,
    cap: usize,
) -> AppResult<(Vec<String>, Vec<Vec<Value>>, bool)> {
    let columns: Vec<String> = stmt.column_names().map(String::from).collect();
    let n = columns.len();
    let mut rows = stmt.query([])?;
    let mut out = Vec::new();
    let mut truncated = false;
    while let Some(row) = rows.next()? {
        if out.len() >= cap {
            truncated = true;
            break;
        }
        let mut r = Vec::with_capacity(n);
        for i in 0..n {
            r.push(value_to_json(row.get_ref(i)?));
        }
        out.push(r);
    }
    Ok((columns, out, truncated))
}

// ---------------------------------------------------------------------------
// Table browsing
// ---------------------------------------------------------------------------

pub fn get_table_data(
    conn: &Connection,
    table: &str,
    limit: usize,
    offset: usize,
    order_by: Option<&str>,
    order_dir: Option<&str>,
) -> AppResult<TableData> {
    let (canonical, _) = resolve_object(conn, table)?;
    let quoted = quote_ident(&canonical);
    let columns = table_columns(conn, &canonical)?;

    let mut sql = format!("SELECT * FROM {quoted}");
    if let Some(col) = order_by.filter(|c| !c.is_empty()) {
        let col = columns
            .iter()
            .find(|c| c.name == col)
            .or_else(|| columns.iter().find(|c| c.name.eq_ignore_ascii_case(col)))
            .ok_or_else(|| AppError::Invalid(format!("Unknown column: '{col}'")))?;
        let dir = match order_dir.map(|d| d.to_ascii_uppercase()).as_deref() {
            None | Some("") | Some("ASC") => "ASC",
            Some("DESC") => "DESC",
            Some(other) => {
                return Err(AppError::Invalid(format!(
                    "Invalid sort direction: '{other}'"
                )))
            }
        };
        sql.push_str(&format!(" ORDER BY {} {dir}", quote_ident(&col.name)));
    }
    sql.push_str(" LIMIT ?1 OFFSET ?2");

    let limit = limit.clamp(1, MAX_PAGE_SIZE);
    let mut stmt = conn.prepare(&sql)?;
    let column_names: Vec<String> = stmt.column_names().map(String::from).collect();
    let n = column_names.len();
    let mut rows_iter = stmt.query([limit as i64, offset as i64])?;
    let mut rows = Vec::new();
    while let Some(row) = rows_iter.next()? {
        let mut r = Vec::with_capacity(n);
        for i in 0..n {
            r.push(value_to_json(row.get_ref(i)?));
        }
        rows.push(r);
    }

    let total_rows: i64 =
        conn.query_row(&format!("SELECT COUNT(*) FROM {quoted}"), [], |r| r.get(0))?;

    Ok(TableData {
        columns: column_names,
        rows,
        total_rows,
    })
}

// ---------------------------------------------------------------------------
// Arbitrary SQL (UI editor): unrestricted, it is the user's own session
// ---------------------------------------------------------------------------

pub fn run_sql(conn: &Connection, sql: &str) -> AppResult<QueryResult> {
    let start = Instant::now();
    let mut result = QueryResult {
        columns: Vec::new(),
        rows: Vec::new(),
        rows_affected: 0,
        execution_time_ms: 0.0,
        truncated: false,
        returns_rows: false,
    };

    let mut batch = rusqlite::Batch::new(conn, sql);
    let mut ran_any = false;
    while let Some(mut stmt) = batch.next()? {
        ran_any = true;
        let writes = !stmt.readonly();
        if stmt.column_count() > 0 {
            let (columns, rows, truncated) = collect_rows(&mut stmt, UI_MAX_ROWS)?;
            result.columns = columns;
            result.rows = rows;
            result.truncated = truncated;
            result.returns_rows = true;
            if writes {
                result.rows_affected += conn.changes() as usize;
            }
        } else {
            result.rows_affected += stmt.execute([])?;
        }
    }
    if !ran_any {
        return Err(AppError::Invalid("Empty SQL statement".into()));
    }
    result.execution_time_ms = elapsed_ms(start);
    Ok(result)
}

fn elapsed_ms(start: Instant) -> f64 {
    (start.elapsed().as_secs_f64() * 1000.0 * 100.0).round() / 100.0
}

// ---------------------------------------------------------------------------
// Guarded SQL (MCP): enforced by SQLite itself, not by looking at keywords
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    /// Only reads. Used by `read_query`.
    ReadOnly,
    /// Reads plus INSERT/UPDATE/DELETE. Used by `write_query`.
    ReadWrite,
}

#[derive(Debug, Clone, Copy)]
pub struct GuardOpts {
    pub default_rows: usize,
    pub max_rows: usize,
    pub timeout: Duration,
}

impl Default for GuardOpts {
    fn default() -> Self {
        Self {
            default_rows: MCP_DEFAULT_ROWS,
            max_rows: MCP_MAX_ROWS,
            timeout: MCP_TIMEOUT,
        }
    }
}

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
            if function_name.eq_ignore_ascii_case("load_extension") {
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
    if msg.contains("not authorized") {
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

/// Runs one statement under the MCP safety rules. The authorizer and the deadline are
/// installed only for the duration of the call (the caller holds the state lock), so the
/// UI's own queries are never restricted.
pub fn run_guarded(
    conn: &mut Connection,
    sql: &str,
    access: Access,
    opts: GuardOpts,
) -> AppResult<QueryResult> {
    if let Err(e) = install_guard(conn, access, opts.timeout) {
        remove_guard(conn);
        return Err(e);
    }
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        run_guarded_inner(conn, sql, access, opts)
    }));
    remove_guard(conn);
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

    let mut result = QueryResult {
        columns: Vec::new(),
        rows: Vec::new(),
        rows_affected: 0,
        execution_time_ms: 0.0,
        truncated: false,
        returns_rows: false,
    };

    if stmt.column_count() > 0 {
        let (columns, rows, truncated) = collect_rows(&mut stmt, cap).map_err(|e| match e {
            AppError::Sqlite(inner) => map(inner),
            other => other,
        })?;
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
pub fn has_limit_keyword(sql: &str) -> bool {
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
    use super::*;

    fn fixture() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT NOT NULL, score REAL, avatar BLOB, note TEXT DEFAULT 'x');
             CREATE TABLE orders (id INTEGER PRIMARY KEY, user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE, total INTEGER);
             CREATE UNIQUE INDEX idx_users_name ON users(name);
             CREATE VIEW big_orders AS SELECT * FROM orders WHERE total > 100;
             INSERT INTO users (id, name, score, avatar) VALUES (1,'ann',1.5,x'0102'),(2,'bob',NULL,NULL),(3,'cy',3.0,NULL);
             INSERT INTO orders (user_id, total) VALUES (1,50),(1,500),(2,1000);",
        )
        .unwrap();
        conn
    }

    fn many_rows(n: usize) -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(&format!(
            "CREATE TABLE t (n INTEGER);
             WITH RECURSIVE c(x) AS (SELECT 1 UNION ALL SELECT x+1 FROM c WHERE x < {n})
             INSERT INTO t SELECT x FROM c;"
        ))
        .unwrap();
        conn
    }

    #[test]
    fn open_reports_metadata_and_rejects_non_databases() {
        let dir = tempfile::tempdir().unwrap();
        let good = dir.path().join("a.db");
        Connection::open(&good)
            .unwrap()
            .execute_batch("CREATE TABLE t(x);")
            .unwrap();
        let (_, info) = open(good.to_str().unwrap()).unwrap();
        assert_eq!(info.file_name, "a.db");
        assert!(info.file_size > 0);
        assert!(!info.sqlite_version.is_empty());

        let bad = dir.path().join("b.db");
        std::fs::write(
            &bad,
            "this is definitely not sqlite, just plain text padding....",
        )
        .unwrap();
        assert!(open(bad.to_str().unwrap()).is_err());

        let missing = dir.path().join("nope.db");
        assert!(open(missing.to_str().unwrap()).is_err());
        assert!(!missing.exists(), "opening must never create a file");
    }

    #[test]
    fn schema_lists_tables_views_indexes_keys() {
        let conn = fixture();
        let s = get_schema(&conn).unwrap();
        assert_eq!(
            s.tables.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(),
            ["orders", "users"]
        );
        assert_eq!(s.views.len(), 1);
        assert_eq!(s.views[0].name, "big_orders");
        let users = s.tables.iter().find(|t| t.name == "users").unwrap();
        assert_eq!(users.columns.len(), 5);
        assert_eq!(users.columns[0].pk, 1);
        assert!(users.columns[1].not_null);
        assert_eq!(users.columns[4].default_value.as_deref(), Some("'x'"));
        let orders = s.tables.iter().find(|t| t.name == "orders").unwrap();
        assert_eq!(orders.foreign_keys.len(), 1);
        assert_eq!(orders.foreign_keys[0].table, "users");
        assert_eq!(orders.foreign_keys[0].on_delete, "CASCADE");
        assert_eq!(s.indexes.len(), 1);
        assert!(s.indexes[0].unique);
    }

    #[test]
    fn describe_is_case_insensitive_and_rejects_unknown() {
        let conn = fixture();
        assert_eq!(describe_table(&conn, "USERS").unwrap().name, "users");
        assert!(describe_table(&conn, "nope").is_err());
        assert!(describe_table(&conn, "users; DROP TABLE users").is_err());
    }

    #[test]
    fn converts_all_value_types() {
        let conn = fixture();
        let d = get_table_data(&conn, "users", 10, 0, Some("id"), None).unwrap();
        assert_eq!(d.total_rows, 3);
        assert_eq!(d.rows[0][1], Value::from("ann"));
        assert_eq!(d.rows[0][2], Value::from(1.5));
        assert_eq!(d.rows[0][3], Value::from("<BLOB: 2 bytes>"));
        assert_eq!(d.rows[1][2], Value::Null);
    }

    #[test]
    fn large_integers_become_strings_and_nan_becomes_null() {
        assert_eq!(
            value_to_json(ValueRef::Integer(i64::MAX)),
            Value::from(i64::MAX.to_string())
        );
        assert_eq!(
            value_to_json(ValueRef::Integer(9_007_199_254_740_991)),
            Value::from(9_007_199_254_740_991i64)
        );
        assert_eq!(value_to_json(ValueRef::Real(f64::NAN)), Value::Null);
        assert_eq!(value_to_json(ValueRef::Real(f64::INFINITY)), Value::Null);
    }

    #[test]
    fn pagination_and_sorting() {
        let conn = fixture();
        let d = get_table_data(&conn, "users", 2, 1, Some("name"), Some("desc")).unwrap();
        assert_eq!(d.total_rows, 3);
        assert_eq!(d.rows.len(), 2);
        assert_eq!(d.rows[0][1], Value::from("bob"));
        assert_eq!(d.rows[1][1], Value::from("ann"));
        let v = get_table_data(&conn, "big_orders", 10, 0, None, None).unwrap();
        assert_eq!(v.total_rows, 2);
    }

    #[test]
    fn table_data_rejects_injection() {
        let conn = fixture();
        assert!(get_table_data(&conn, "users; DROP TABLE users", 10, 0, None, None).is_err());
        assert!(get_table_data(&conn, "users", 10, 0, Some("id; DROP TABLE users"), None).is_err());
        assert!(get_table_data(
            &conn,
            "users",
            10,
            0,
            Some("id"),
            Some("ASC; DROP TABLE users")
        )
        .is_err());
        assert!(get_table_data(&conn, "users", 10, 0, Some("\" OR 1=1 --"), None).is_err());
        assert_eq!(
            list_objects(&conn).unwrap().len(),
            3,
            "tables must be intact"
        );
    }

    #[test]
    fn identifiers_are_quoted() {
        assert_eq!(quote_ident("a\"b"), "\"a\"\"b\"");
    }

    #[test]
    fn run_sql_select_and_dml() {
        let conn = fixture();
        let r = run_sql(&conn, "SELECT id, name FROM users ORDER BY id").unwrap();
        assert!(r.returns_rows);
        assert_eq!(r.columns, ["id", "name"]);
        assert_eq!(r.rows.len(), 3);
        assert!(!r.truncated);

        let r = run_sql(&conn, "UPDATE users SET score = 9 WHERE id <= 2").unwrap();
        assert!(!r.returns_rows);
        assert_eq!(r.rows_affected, 2);

        let r = run_sql(
            &conn,
            "INSERT INTO users (name) VALUES ('dee') RETURNING id, name",
        )
        .unwrap();
        assert!(r.returns_rows);
        assert_eq!(r.rows.len(), 1);
        assert_eq!(r.rows_affected, 1);

        let r = run_sql(&conn, "PRAGMA table_info(users)").unwrap();
        assert!(r.returns_rows);
        assert_eq!(r.rows.len(), 5);

        let r = run_sql(&conn, "EXPLAIN SELECT 1").unwrap();
        assert!(r.returns_rows);

        let r = run_sql(&conn, "CREATE TABLE z (a); DROP TABLE z;").unwrap();
        assert!(!r.returns_rows);

        assert!(run_sql(&conn, "SELEC nope").is_err());
        assert!(run_sql(&conn, "   ").is_err());
    }

    #[test]
    fn run_sql_multi_statement_returns_last_result_set() {
        let conn = fixture();
        let r = run_sql(
            &conn,
            "INSERT INTO users (name) VALUES ('e'); SELECT COUNT(*) AS c FROM users;",
        )
        .unwrap();
        assert_eq!(r.columns, ["c"]);
        assert_eq!(r.rows[0][0], Value::from(4));
        assert_eq!(r.rows_affected, 1);
    }

    #[test]
    fn run_sql_truncates_at_5000() {
        let conn = many_rows(UI_MAX_ROWS + 10);
        let r = run_sql(&conn, "SELECT n FROM t").unwrap();
        assert_eq!(r.rows.len(), UI_MAX_ROWS);
        assert!(r.truncated);
        let r = run_sql(&conn, "SELECT n FROM t LIMIT 5000").unwrap();
        assert_eq!(r.rows.len(), UI_MAX_ROWS);
        assert!(!r.truncated);
    }

    // -- guarded ----------------------------------------------------------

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
        assert_eq!(list_objects(&conn).unwrap().len(), 3);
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

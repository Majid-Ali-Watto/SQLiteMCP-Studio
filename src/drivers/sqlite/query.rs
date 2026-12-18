//! Running SQL typed in the app's editor (unrestricted: it is the user's own session), plus
//! the row reading shared with the guarded path.

use crate::domain::limits::UI_MAX_ROWS;
use crate::domain::{value, QueryResult};
use crate::error::{AppError, AppResult};
use fallible_iterator::FallibleIterator;
use rusqlite::types::ValueRef;
use rusqlite::{Connection, Row, Statement};
use serde_json::Value;
use std::time::Instant;

pub(super) fn value_to_json(v: ValueRef<'_>) -> Value {
    match v {
        ValueRef::Null => Value::Null,
        ValueRef::Integer(i) => value::integer(i),
        ValueRef::Real(f) => value::real(f),
        ValueRef::Text(t) => value::text(t),
        ValueRef::Blob(b) => value::blob(b.len()),
    }
}

/// The first `n` columns of a row as JSON.
pub(super) fn row_to_json(row: &Row<'_>, n: usize) -> rusqlite::Result<Vec<Value>> {
    (0..n).map(|i| row.get_ref(i).map(value_to_json)).collect()
}

/// Reads up to `cap` rows; `truncated` tells whether more were available.
pub(super) fn collect_rows(
    stmt: &mut Statement<'_>,
    cap: usize,
) -> rusqlite::Result<(Vec<String>, Vec<Vec<Value>>, bool)> {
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
        out.push(row_to_json(row, n)?);
    }
    Ok((columns, out, truncated))
}

pub(super) fn elapsed_ms(start: Instant) -> f64 {
    (start.elapsed().as_secs_f64() * 1000.0 * 100.0).round() / 100.0
}

/// Runs every statement in `sql`; the last result set (if any) is returned.
pub(super) fn run_sql(conn: &Connection, sql: &str) -> AppResult<QueryResult> {
    let start = Instant::now();
    let mut result = QueryResult::empty();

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

#[cfg(test)]
mod tests {
    use super::super::test_support::{fixture, many_rows};
    use super::*;

    #[test]
    fn converts_all_value_types() {
        let conn = fixture();
        let r = run_sql(
            &conn,
            "SELECT id, name, score, avatar FROM users ORDER BY id",
        )
        .unwrap();
        assert_eq!(r.rows[0][1], Value::from("ann"));
        assert_eq!(r.rows[0][2], Value::from(1.5));
        assert_eq!(r.rows[0][3], Value::from("<BLOB: 2 bytes>"));
        assert_eq!(r.rows[1][2], Value::Null);
        let r = run_sql(&conn, "SELECT 9223372036854775807").unwrap();
        assert_eq!(r.rows[0][0], Value::from("9223372036854775807"));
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
    fn run_sql_truncates_at_the_ui_cap() {
        let conn = many_rows(UI_MAX_ROWS + 10);
        let r = run_sql(&conn, "SELECT n FROM t").unwrap();
        assert_eq!(r.rows.len(), UI_MAX_ROWS);
        assert!(r.truncated);
        let r = run_sql(&conn, &format!("SELECT n FROM t LIMIT {UI_MAX_ROWS}")).unwrap();
        assert_eq!(r.rows.len(), UI_MAX_ROWS);
        assert!(!r.truncated);
    }
}

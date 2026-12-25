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

/// Size limits for rows returned to an MCP client. The UI passes none.
#[derive(Clone, Copy)]
pub(super) struct Budget {
    /// Characters kept from each TEXT cell.
    pub cell_chars: usize,
    /// Approximate bytes of row data; rows that would exceed it are dropped.
    pub bytes: usize,
}

pub(super) fn value_to_json(v: ValueRef<'_>, cell_chars: Option<usize>) -> Value {
    match v {
        ValueRef::Null => Value::Null,
        ValueRef::Integer(i) => value::integer(i),
        ValueRef::Real(f) => value::real(f),
        ValueRef::Text(t) => match cell_chars {
            Some(max) => value::text_capped(t, max),
            None => value::text(t),
        },
        ValueRef::Blob(b) => value::blob(b.len()),
    }
}

/// The first `n` columns of a row as JSON.
pub(super) fn row_to_json(
    row: &Row<'_>,
    n: usize,
    cell_chars: Option<usize>,
) -> rusqlite::Result<Vec<Value>> {
    (0..n)
        .map(|i| row.get_ref(i).map(|v| value_to_json(v, cell_chars)))
        .collect()
}

/// Approximate size of one JSON cell, for the byte budget.
fn cell_bytes(v: &Value) -> usize {
    match v {
        Value::String(s) => s.len(),
        _ => 8,
    }
}

/// Reads up to `cap` rows; `truncated` tells whether more were available. With a `budget`,
/// cells are cut and reading stops before the row that would exceed the byte budget.
pub(super) fn collect_rows(
    stmt: &mut Statement<'_>,
    cap: usize,
    budget: Option<Budget>,
) -> rusqlite::Result<(Vec<String>, Vec<Vec<Value>>, bool)> {
    let columns: Vec<String> = stmt.column_names().map(String::from).collect();
    let n = columns.len();
    // The MCP output repeats every column name as a key in each row object, so those bytes count.
    let key_bytes: usize = columns.iter().map(|c| c.len() + 6).sum();
    let mut rows = stmt.query([])?;
    let mut out = Vec::new();
    let mut truncated = false;
    let mut used = 0usize;
    while let Some(row) = rows.next()? {
        if out.len() >= cap {
            truncated = true;
            break;
        }
        let values = row_to_json(row, n, budget.map(|b| b.cell_chars))?;
        if let Some(b) = budget {
            let size = key_bytes + values.iter().map(cell_bytes).sum::<usize>();
            if used + size > b.bytes {
                truncated = true;
                break;
            }
            used += size;
        }
        out.push(values);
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
            let (columns, rows, truncated) = collect_rows(&mut stmt, UI_MAX_ROWS, None)?;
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

/// Streams the last result set of `sql` when every statement in it only reads (see
/// `Database::scan_query`). The statements before it are checked but not run again.
pub(super) fn scan_query(
    conn: &Connection,
    sql: &str,
    columns: &[String],
    each_row: &mut dyn FnMut(&[Value]) -> AppResult<()>,
) -> AppResult<bool> {
    let mut batch = rusqlite::Batch::new(conn, sql);
    let mut last = None;
    loop {
        match batch.next() {
            Ok(Some(stmt)) if !stmt.readonly() => return Ok(false),
            Ok(Some(stmt)) if stmt.column_count() > 0 => last = Some(stmt),
            Ok(Some(_)) => {}
            Ok(None) => break,
            // For example a CREATE TABLE that already ran.
            Err(_) => return Ok(false),
        }
    }
    let Some(mut stmt) = last.filter(|s| s.column_names().eq(columns)) else {
        return Ok(false);
    };
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        each_row(&row_to_json(row, columns.len(), None)?)?;
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::super::test_support::{fixture, many_rows};
    use super::*;

    #[test]
    fn budget_cuts_cells_and_stops_rows() {
        let conn = fixture();
        conn.execute("UPDATE users SET note = ?1", [&"n".repeat(50)])
            .unwrap();
        let mut stmt = conn.prepare("SELECT note FROM users").unwrap();
        let budget = Budget {
            cell_chars: 10,
            bytes: 1_000,
        };
        let (_, rows, truncated) = collect_rows(&mut stmt, 100, Some(budget)).unwrap();
        assert_eq!(rows.len(), 3);
        assert!(!truncated);
        assert_eq!(rows[0][0], Value::from("nnnnnnnnnn… (50 chars)"));

        let mut stmt = conn.prepare("SELECT note FROM users").unwrap();
        // One row is 24 bytes of cell plus 10 bytes of the "note" key.
        let tight = Budget {
            cell_chars: 10,
            bytes: 40,
        };
        let (_, rows, truncated) = collect_rows(&mut stmt, 100, Some(tight)).unwrap();
        assert_eq!(rows.len(), 1, "the second row would exceed the budget");
        assert!(truncated);
    }

    #[test]
    fn budget_counts_the_column_names_repeated_in_every_row() {
        let conn = Connection::open_in_memory().unwrap();
        let cols: Vec<String> = (0..10)
            .map(|i| format!("\"{}{i}\" INTEGER", "c".repeat(40)))
            .collect();
        conn.execute_batch(&format!(
            "CREATE TABLE w ({}); INSERT INTO w VALUES (1,1,1,1,1,1,1,1,1,1); \
             INSERT INTO w VALUES (1,1,1,1,1,1,1,1,1,1);",
            cols.join(", ")
        ))
        .unwrap();
        let mut stmt = conn.prepare("SELECT * FROM w").unwrap();
        let budget = Budget {
            cell_chars: 10,
            bytes: 1_000,
        };
        // Cells are 80 bytes a row, but each row object also carries ~540 bytes of keys.
        let (_, rows, truncated) = collect_rows(&mut stmt, 100, Some(budget)).unwrap();
        assert_eq!(rows.len(), 1);
        assert!(truncated);
    }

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

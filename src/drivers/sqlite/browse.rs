//! Reading whole tables: the data browser's pages (sort, search, paging) and full scans for
//! export.

use super::query::row_to_json;
use super::schema::{quote_ident, resolve_object, table_columns};
use crate::domain::limits::MAX_PAGE_SIZE;
use crate::domain::{SortDir, TableData, TableQuery};
use crate::error::{AppError, AppResult};
use rusqlite::{Connection, ToSql};
use serde_json::Value;

/// `%text%` for LIKE, with the wildcard characters in the text taken literally.
fn like_pattern(text: &str) -> String {
    let mut p = String::with_capacity(text.len() + 2);
    p.push('%');
    for c in text.chars() {
        if matches!(c, '%' | '_' | '\\') {
            p.push('\\');
        }
        p.push(c);
    }
    p.push('%');
    p
}

pub(super) fn table_data(conn: &Connection, q: &TableQuery) -> AppResult<TableData> {
    let (canonical, _) = resolve_object(conn, &q.table)?;
    let quoted = quote_ident(&canonical);
    let columns = table_columns(conn, &canonical)?;

    // Rows where any column contains the text. Column names come from table_info and are quoted;
    // the text itself is a bound parameter.
    let pattern = q
        .search
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(like_pattern);
    let filter = if pattern.is_some() {
        let tests: Vec<String> = columns
            .iter()
            .map(|c| format!("CAST({} AS TEXT) LIKE ?1 ESCAPE '\\'", quote_ident(&c.name)))
            .collect();
        format!(" WHERE {}", tests.join(" OR "))
    } else {
        String::new()
    };
    let bound: Vec<&dyn ToSql> = pattern.iter().map(|p| p as &dyn ToSql).collect();

    let mut sql = format!("SELECT * FROM {quoted}{filter}");
    if let Some((col, dir)) = q.order_by.as_ref().filter(|(c, _)| !c.is_empty()) {
        let col = columns
            .iter()
            .find(|c| &c.name == col)
            .or_else(|| columns.iter().find(|c| c.name.eq_ignore_ascii_case(col)))
            .ok_or_else(|| AppError::Invalid(format!("Unknown column: '{col}'")))?;
        let dir = match dir {
            SortDir::Asc => "ASC",
            SortDir::Desc => "DESC",
        };
        sql.push_str(&format!(" ORDER BY {} {dir}", quote_ident(&col.name)));
    }
    sql.push_str(&format!(
        " LIMIT ?{} OFFSET ?{}",
        bound.len() + 1,
        bound.len() + 2
    ));

    let limit = q.limit.clamp(1, MAX_PAGE_SIZE) as i64;
    let offset = q.offset as i64;
    let mut stmt = conn.prepare(&sql)?;
    let column_names: Vec<String> = stmt.column_names().map(String::from).collect();
    let mut params = bound.clone();
    params.push(&limit);
    params.push(&offset);
    let mut rows_iter = stmt.query(params.as_slice())?;
    let mut rows = Vec::new();
    while let Some(row) = rows_iter.next()? {
        rows.push(row_to_json(row, column_names.len(), None)?);
    }

    let total_rows: i64 = conn.query_row(
        &format!("SELECT COUNT(*) FROM {quoted}{filter}"),
        bound.as_slice(),
        |r| r.get(0),
    )?;

    Ok(TableData {
        columns: column_names,
        rows,
        total_rows,
    })
}

pub(super) fn scan_table(
    conn: &Connection,
    table: &str,
    each_row: &mut dyn FnMut(&[Value]) -> AppResult<()>,
) -> AppResult<()> {
    let (canonical, _) = resolve_object(conn, table)?;
    let mut stmt = conn.prepare(&format!("SELECT * FROM {}", quote_ident(&canonical)))?;
    let n = stmt.column_count();
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        each_row(&row_to_json(row, n, None)?)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::test_support::{fixture, object_count};
    use super::*;

    fn page(
        conn: &Connection,
        table: &str,
        limit: usize,
        offset: usize,
        order: Option<(&str, SortDir)>,
        search: Option<&str>,
    ) -> AppResult<TableData> {
        table_data(
            conn,
            &TableQuery {
                order_by: order.map(|(c, d)| (c.to_string(), d)),
                search: search.map(String::from),
                ..TableQuery::page(table, limit, offset)
            },
        )
    }

    #[test]
    fn pagination_and_sorting() {
        let conn = fixture();
        let d = page(&conn, "users", 2, 1, Some(("name", SortDir::Desc)), None).unwrap();
        assert_eq!(d.total_rows, 3);
        assert_eq!(d.rows.len(), 2);
        assert_eq!(d.rows[0][1], Value::from("bob"));
        assert_eq!(d.rows[1][1], Value::from("ann"));
        let v = page(&conn, "big_orders", 10, 0, None, None).unwrap();
        assert_eq!(v.total_rows, 2);
    }

    #[test]
    fn table_data_rejects_injection() {
        let conn = fixture();
        assert!(page(&conn, "users; DROP TABLE users", 10, 0, None, None).is_err());
        assert!(page(
            &conn,
            "users",
            10,
            0,
            Some(("id; DROP TABLE users", SortDir::Asc)),
            None
        )
        .is_err());
        assert!(page(
            &conn,
            "users",
            10,
            0,
            Some(("\" OR 1=1 --", SortDir::Asc)),
            None
        )
        .is_err());
        assert_eq!(object_count(&conn), 3, "tables must be intact");
    }

    #[test]
    fn search_filters_rows_across_all_columns_and_counts_matches() {
        let conn = fixture();
        let hit = |q: &str| page(&conn, "users", 10, 0, None, Some(q)).unwrap();
        let d = hit("AN");
        assert_eq!(d.total_rows, 1, "case-insensitive substring");
        assert_eq!(d.rows[0][1], Value::from("ann"));
        assert_eq!(hit("1.5").total_rows, 1, "numbers are searched as text");
        assert_eq!(hit("x").total_rows, 3, "the default note column matches");
        assert_eq!(hit("zzz").rows.len(), 0);
        assert_eq!(hit("   ").total_rows, 3, "blank search means no filter");
        // Paging and sorting still work on the filtered set.
        let p = page(
            &conn,
            "users",
            1,
            1,
            Some(("name", SortDir::Desc)),
            Some("x"),
        )
        .unwrap();
        assert_eq!((p.total_rows, p.rows.len()), (3, 1));
        assert_eq!(p.rows[0][1], Value::from("bob"));
    }

    #[test]
    fn search_treats_wildcards_and_quotes_literally() {
        let conn = fixture();
        conn.execute("INSERT INTO users (id, name) VALUES (9, '100%_sure\\')", [])
            .unwrap();
        let hit = |q: &str| {
            page(&conn, "users", 10, 0, None, Some(q))
                .unwrap()
                .total_rows
        };
        assert_eq!(hit("%"), 1, "a lone % must not match everything");
        assert_eq!(hit("_"), 1);
        assert_eq!(hit("\\"), 1);
        assert_eq!(hit("'; DROP TABLE users; --"), 0);
        assert_eq!(object_count(&conn), 3);
    }

    #[test]
    fn scan_visits_every_row_of_tables_and_views() {
        let conn = fixture();
        let mut seen = Vec::new();
        scan_table(&conn, "BIG_ORDERS", &mut |row| {
            seen.push(row.to_vec());
            Ok(())
        })
        .unwrap();
        assert_eq!(seen.len(), 2);
        assert_eq!(seen[0][2], Value::from(500));
        assert!(scan_table(&conn, "nope", &mut |_| Ok(())).is_err());
    }
}

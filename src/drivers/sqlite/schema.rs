//! Catalog lookups: tables, views, columns, keys, indexes. Also the identifier helpers every
//! other SQL builder in this driver relies on.

use crate::domain::{ColumnInfo, ForeignKey, IndexInfo, ObjectRef, Schema, TableInfo};
use crate::error::{AppError, AppResult};
use rusqlite::Connection;

pub(super) fn quote_ident(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

/// Returns the canonical (stored) name and kind of a table or view, matching
/// case-insensitively. This is the gate every user-supplied table name passes through.
pub(super) fn resolve_object(conn: &Connection, name: &str) -> AppResult<(String, String)> {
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

/// Columns of a table or view, by its canonical name.
pub(super) fn table_columns(conn: &Connection, table: &str) -> AppResult<Vec<ColumnInfo>> {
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

pub(super) fn describe_table(conn: &Connection, name: &str) -> AppResult<TableInfo> {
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

pub(super) fn list_objects(conn: &Connection) -> AppResult<Vec<ObjectRef>> {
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

fn list_indexes(conn: &Connection) -> AppResult<Vec<IndexInfo>> {
    let mut stmt = conn.prepare(
        "SELECT name, tbl_name, sql FROM sqlite_master \
         WHERE type = 'index' AND substr(name, 1, 7) <> 'sqlite_' \
         ORDER BY tbl_name COLLATE NOCASE, name COLLATE NOCASE",
    )?;
    let indexes = stmt
        .query_map([], |r| {
            let sql: Option<String> = r.get(2)?;
            let unique = sql.as_deref().is_some_and(|s| {
                s.trim_start()
                    .to_ascii_uppercase()
                    .starts_with("CREATE UNIQUE")
            });
            Ok(IndexInfo {
                name: r.get(0)?,
                table: r.get(1)?,
                unique,
                sql,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(indexes)
}

pub(super) fn get_schema(conn: &Connection) -> AppResult<Schema> {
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
    Ok(Schema {
        tables,
        views,
        indexes: list_indexes(conn)?,
    })
}

#[cfg(test)]
mod tests {
    use super::super::test_support::fixture;
    use super::*;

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
    fn identifiers_are_quoted() {
        assert_eq!(quote_ident("a\"b"), "\"a\"\"b\"");
    }
}

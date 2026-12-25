//! Schema changes and upkeep started from the sidebar: rename, empty and drop objects,
//! statement templates for the SQL editor, integrity check, optimize, vacuum.

use super::schema::{describe_table, quote_ident, resolve_object};
use crate::domain::{Maintenance, ObjectKind, Snippet, TableInfo};
use crate::error::{AppError, AppResult};
use rusqlite::Connection;

/// Problems listed at most by the integrity check.
const MAX_PROBLEMS: i64 = 20;

fn is_internal(name: &str) -> bool {
    name.get(..7)
        .is_some_and(|p| p.eq_ignore_ascii_case("sqlite_"))
}

/// The stored name of a user table (not a view or internal table).
fn user_table(conn: &Connection, table: &str) -> AppResult<String> {
    let (name, kind) = resolve_object(conn, table)?;
    if kind != "table" {
        return Err(AppError::Invalid(format!(
            "'{name}' is a view, not a table"
        )));
    }
    if is_internal(&name) {
        return Err(AppError::Invalid(format!("'{name}' is internal to SQLite")));
    }
    Ok(name)
}

pub(super) fn rename_table(conn: &Connection, table: &str, new_name: &str) -> AppResult<()> {
    let name = user_table(conn, table)?;
    let new_name = new_name.trim();
    if new_name.is_empty() {
        return Err(AppError::Invalid("The new name is empty".into()));
    }
    if is_internal(new_name) {
        return Err(AppError::Invalid(
            "Names starting with 'sqlite_' are reserved".into(),
        ));
    }
    if new_name == name {
        return Ok(());
    }
    conn.execute(
        &format!(
            "ALTER TABLE {} RENAME TO {}",
            quote_ident(&name),
            quote_ident(new_name)
        ),
        [],
    )?;
    Ok(())
}

pub(super) fn empty_table(conn: &Connection, table: &str) -> AppResult<usize> {
    let name = user_table(conn, table)?;
    Ok(conn.execute(&format!("DELETE FROM {}", quote_ident(&name)), [])?)
}

pub(super) fn drop_object(conn: &Connection, kind: ObjectKind, name: &str) -> AppResult<()> {
    let (keyword, ty) = match kind {
        ObjectKind::Table => ("TABLE", "table"),
        ObjectKind::View => ("VIEW", "view"),
        ObjectKind::Index => ("INDEX", "index"),
    };
    let stored: String = conn
        .query_row(
            "SELECT name FROM sqlite_master WHERE type = ?1 AND name = ?2 COLLATE NOCASE \
             ORDER BY (name = ?2) DESC LIMIT 1",
            [ty, name],
            |r| r.get(0),
        )
        .map_err(|e| match e {
            rusqlite::Error::QueryReturnedNoRows => {
                AppError::Invalid(format!("Unknown {ty}: '{name}'"))
            }
            other => AppError::Sqlite(other),
        })?;
    if is_internal(&stored) {
        return Err(AppError::Invalid(format!(
            "'{stored}' is internal to SQLite"
        )));
    }
    conn.execute(&format!("DROP {keyword} {}", quote_ident(&stored)), [])?;
    Ok(())
}

fn column_list(info: &TableInfo) -> String {
    info.columns
        .iter()
        .map(|c| quote_ident(&c.name))
        .collect::<Vec<_>>()
        .join(", ")
}

/// `"a" = ?` for each primary-key column, or `rowid = ?` when there is none.
fn key_condition(info: &TableInfo) -> String {
    let pk = info.primary_key();
    if pk.is_empty() {
        return "rowid = ?".into();
    }
    pk.iter()
        .map(|c| format!("{} = ?", quote_ident(&c.name)))
        .collect::<Vec<_>>()
        .join(" AND ")
}

pub(super) fn snippet(conn: &Connection, table: &str, kind: Snippet) -> AppResult<String> {
    let info = describe_table(conn, table)?;
    let t = quote_ident(&info.name);
    if info.kind != "table" && kind != Snippet::Select {
        return Err(AppError::Invalid(format!(
            "'{}' is a view; only SELECT applies",
            info.name
        )));
    }
    Ok(match kind {
        Snippet::Select => format!("SELECT {}\nFROM {t}\nLIMIT 100;", column_list(&info)),
        Snippet::Insert => {
            let slots = vec!["?"; info.columns.len()].join(", ");
            format!(
                "-- Replace each ? with a value\nINSERT INTO {t} ({})\nVALUES ({slots});",
                column_list(&info)
            )
        }
        Snippet::Update => {
            let pk: Vec<&str> = info.primary_key().iter().map(|c| c.name.as_str()).collect();
            // A table whose columns are all key columns gets every column in SET.
            let non_key: Vec<_> = info
                .columns
                .iter()
                .filter(|c| !pk.contains(&c.name.as_str()))
                .collect();
            let set_columns = if non_key.is_empty() {
                info.columns.iter().collect()
            } else {
                non_key
            };
            let set = set_columns
                .into_iter()
                .map(|c| format!("{} = ?", quote_ident(&c.name)))
                .collect::<Vec<_>>()
                .join(",\n    ");
            format!(
                "-- Replace each ? with a value\nUPDATE {t}\nSET {set}\nWHERE {};",
                key_condition(&info)
            )
        }
        Snippet::Delete => format!(
            "-- Replace each ? with a value\nDELETE FROM {t}\nWHERE {};",
            key_condition(&info)
        ),
    })
}

pub(super) fn maintain(conn: &Connection, op: Maintenance) -> AppResult<String> {
    match op {
        Maintenance::IntegrityCheck => {
            let mut stmt = conn.prepare("SELECT * FROM pragma_integrity_check(?1)")?;
            let rows = stmt
                .query_map([MAX_PROBLEMS], |r| r.get::<_, String>(0))?
                .collect::<Result<Vec<_>, _>>()?;
            if rows.len() == 1 && rows[0] == "ok" {
                Ok("Integrity check passed: no problems found.".into())
            } else {
                Err(AppError::Invalid(format!(
                    "Integrity check found problems:\n{}",
                    rows.join("\n")
                )))
            }
        }
        Maintenance::Optimize => {
            conn.execute_batch("ANALYZE; PRAGMA optimize;")?;
            Ok("Statistics updated (ANALYZE).".into())
        }
        Maintenance::Vacuum => {
            let pages = |c: &Connection| -> AppResult<i64> {
                Ok(
                    c.query_row("SELECT page_count FROM pragma_page_count()", [], |r| {
                        r.get(0)
                    })?,
                )
            };
            let before = pages(conn)?;
            conn.execute_batch("VACUUM")?;
            let after = pages(conn)?;
            Ok(format!(
                "Vacuum done: {before} → {after} pages ({} freed).",
                before.saturating_sub(after)
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::test_support::{fixture, object_count};
    use super::*;

    fn count(conn: &Connection, sql: &str) -> i64 {
        conn.query_row(sql, [], |r| r.get(0)).unwrap()
    }

    #[test]
    fn renames_tables_only() {
        let conn = fixture();
        rename_table(&conn, "USERS", "people").unwrap();
        assert_eq!(count(&conn, "SELECT COUNT(*) FROM people"), 3);
        rename_table(&conn, "people", "we\"ird name").unwrap();
        assert_eq!(count(&conn, "SELECT COUNT(*) FROM \"we\"\"ird name\""), 3);
        assert!(rename_table(&conn, "big_orders", "x").is_err());
        assert!(rename_table(&conn, "orders", "  ").is_err());
        assert!(rename_table(&conn, "orders", "sqlite_x").is_err());
        assert!(rename_table(&conn, "nope", "x").is_err());
        // An existing name is refused by SQLite itself.
        assert!(rename_table(&conn, "orders", "big_orders").is_err());
    }

    #[test]
    fn empties_and_drops() {
        let conn = fixture();
        assert_eq!(empty_table(&conn, "orders").unwrap(), 3);
        assert_eq!(count(&conn, "SELECT COUNT(*) FROM orders"), 0);
        assert!(empty_table(&conn, "big_orders").is_err());

        let before = object_count(&conn);
        assert!(drop_object(&conn, ObjectKind::Table, "big_orders").is_err());
        assert!(drop_object(&conn, ObjectKind::View, "users; DROP TABLE users").is_err());
        assert!(drop_object(&conn, ObjectKind::Table, "sqlite_master").is_err());
        assert_eq!(object_count(&conn), before);
        drop_object(&conn, ObjectKind::Index, "IDX_USERS_NAME").unwrap();
        drop_object(&conn, ObjectKind::View, "big_orders").unwrap();
        drop_object(&conn, ObjectKind::Table, "orders").unwrap();
        assert_eq!(object_count(&conn), before - 2);
        assert_eq!(
            count(
                &conn,
                "SELECT COUNT(*) FROM sqlite_master WHERE type='index'"
            ),
            0
        );
    }

    #[test]
    fn snippets_quote_names_and_use_the_key() {
        let conn = fixture();
        assert_eq!(
            snippet(&conn, "users", Snippet::Select).unwrap(),
            "SELECT \"id\", \"name\", \"score\", \"avatar\", \"note\"\nFROM \"users\"\nLIMIT 100;"
        );
        let update = snippet(&conn, "users", Snippet::Update).unwrap();
        assert!(update.contains("SET \"name\" = ?"));
        assert!(update.ends_with("WHERE \"id\" = ?;"));
        assert!(snippet(&conn, "users", Snippet::Insert)
            .unwrap()
            .contains("VALUES (?, ?, ?, ?, ?);"));
        assert!(snippet(&conn, "big_orders", Snippet::Select).is_ok());
        assert!(snippet(&conn, "big_orders", Snippet::Delete).is_err());
        conn.execute_batch("CREATE TABLE nokey (a)").unwrap();
        assert!(snippet(&conn, "nokey", Snippet::Delete)
            .unwrap()
            .ends_with("WHERE rowid = ?;"));
        // A link table whose columns are all key columns still gets a complete SET.
        conn.execute_batch("CREATE TABLE link (a, b, PRIMARY KEY (a, b))")
            .unwrap();
        let link_update = snippet(&conn, "link", Snippet::Update).unwrap();
        assert!(
            link_update.contains("SET \"a\" = ?,\n    \"b\" = ?"),
            "{link_update}"
        );
        conn.prepare(&link_update).unwrap();
        // Every template parses (with its placeholders) as the statement it claims to be.
        for kind in [
            Snippet::Select,
            Snippet::Insert,
            Snippet::Update,
            Snippet::Delete,
        ] {
            conn.prepare(&snippet(&conn, "users", kind).unwrap())
                .unwrap();
        }
    }

    #[test]
    fn maintenance_runs() {
        let conn = fixture();
        assert!(maintain(&conn, Maintenance::IntegrityCheck)
            .unwrap()
            .contains("passed"));
        maintain(&conn, Maintenance::Optimize).unwrap();
        assert!(maintain(&conn, Maintenance::Vacuum)
            .unwrap()
            .starts_with("Vacuum done"));
    }
}

//! Row editing from the data browser: change a cell, add a row, delete a row.

use super::schema::{describe_table, quote_ident};
use crate::domain::{KeyPart, TableInfo};
use crate::error::{AppError, AppResult};
use rusqlite::types::Value as Sql;
use rusqlite::{Connection, ToSql};
use serde_json::Value;

fn json_to_sql(v: &Value) -> AppResult<Sql> {
    match v {
        Value::Null => Ok(Sql::Null),
        Value::String(s) => Ok(Sql::Text(s.clone())),
        Value::Number(n) => Ok(n
            .as_i64()
            .map(Sql::Integer)
            .or_else(|| n.as_f64().map(Sql::Real))
            .unwrap_or(Sql::Null)),
        _ => Err(AppError::Invalid("Unsupported key value".into())),
    }
}

/// A table (not a view) found in the catalog.
fn writable_table(conn: &Connection, table: &str) -> AppResult<TableInfo> {
    let info = describe_table(conn, table)?;
    if info.kind != "table" {
        return Err(AppError::Invalid("Views cannot be edited".into()));
    }
    Ok(info)
}

/// The `WHERE` condition (parameters `?1..?n`) and values that pick one row by its primary
/// key. The key columns come from the table itself, never from the caller.
fn key_match(info: &TableInfo, key: &[KeyPart]) -> AppResult<(String, Vec<Sql>)> {
    let pk = info.primary_key();
    if pk.is_empty() {
        return Err(AppError::Invalid(format!(
            "'{}' has no primary key, so its rows cannot be edited safely",
            info.name
        )));
    }
    if key.len() != pk.len() {
        return Err(AppError::Invalid(
            "The row key must list every primary-key column".into(),
        ));
    }
    let params = pk
        .iter()
        .map(|c| {
            key.iter()
                .find(|k| k.column == c.name)
                .ok_or_else(|| AppError::Invalid(format!("Missing key value for '{}'", c.name)))
                .and_then(|part| json_to_sql(&part.value))
        })
        .collect::<AppResult<Vec<_>>>()?;
    let condition = pk
        .iter()
        .enumerate()
        .map(|(i, c)| format!("{} IS ?{}", quote_ident(&c.name), i + 1))
        .collect::<Vec<_>>()
        .join(" AND ");
    Ok((condition, params))
}

/// Runs `work` inside a savepoint: kept when it succeeds, undone when it fails. RELEASE is the
/// commit when no transaction is open; if that commit fails (SQLITE_BUSY), SQLite keeps the
/// transaction open, so the failure is rolled back as well.
fn in_savepoint<T>(conn: &Connection, work: impl FnOnce() -> AppResult<T>) -> AppResult<T> {
    let opens_transaction = conn.is_autocommit();
    conn.execute_batch("SAVEPOINT row_edit")?;
    let outcome = work().and_then(|value| {
        conn.execute_batch("RELEASE row_edit")?;
        Ok(value)
    });
    if outcome.is_err() {
        let _ = conn.execute_batch("ROLLBACK TO row_edit; RELEASE row_edit");
        // The RELEASE above can fail again, leaving an empty transaction that we opened.
        if opens_transaction && !conn.is_autocommit() {
            let _ = conn.execute_batch("ROLLBACK");
        }
    }
    outcome
}

const ROW_GONE: &str =
    "The row was not found. It may have been changed or deleted; refresh and try again.";

/// Sets one cell of one row. The row is found by the table's primary key, which is checked
/// against the table itself (not trusted from the caller). `value` is bound as text (`None` is
/// NULL) and SQLite applies the column's affinity, exactly as an `INSERT` would. Exactly one
/// row must match, BLOB cells are never overwritten, and a failure changes nothing.
pub(super) fn update_cell(
    conn: &Connection,
    table: &str,
    key: &[KeyPart],
    column: &str,
    value: Option<&str>,
) -> AppResult<()> {
    let info = writable_table(conn, table)?;
    let target = info
        .columns
        .iter()
        .find(|c| c.name == column)
        .ok_or_else(|| AppError::Invalid(format!("Unknown column: '{column}'")))?;
    let (condition, key_params) = key_match(&info, key)?;
    let quoted = quote_ident(&info.name);
    let col = quote_ident(&target.name);
    let key_refs: Vec<&dyn ToSql> = key_params.iter().map(|p| p as &dyn ToSql).collect();

    in_savepoint(conn, || {
        let types = conn
            .prepare(&format!(
                "SELECT typeof({col}) FROM {quoted} WHERE {condition}"
            ))?
            .query_map(key_refs.as_slice(), |r| r.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        match types.as_slice() {
            [] => return Err(AppError::Invalid(ROW_GONE.into())),
            [t] if t == "blob" => {
                return Err(AppError::Invalid("BLOB cells cannot be edited".into()))
            }
            [_] => {}
            _ => {
                return Err(AppError::Invalid(
                    "The key matches more than one row; nothing was changed".into(),
                ))
            }
        }
        let new_value = value.map_or(Sql::Null, |v| Sql::Text(v.to_string()));
        let mut params = key_refs.clone();
        params.push(&new_value);
        conn.execute(
            &format!(
                "UPDATE {quoted} SET {col} = ?{} WHERE {condition}",
                key_params.len() + 1
            ),
            params.as_slice(),
        )?;
        Ok(())
    })
}

/// Deletes the one row matching the primary key; anything else changes nothing.
pub(super) fn delete_row(conn: &Connection, table: &str, key: &[KeyPart]) -> AppResult<()> {
    let info = writable_table(conn, table)?;
    let (condition, params) = key_match(&info, key)?;
    let sql = format!("DELETE FROM {} WHERE {condition}", quote_ident(&info.name));
    in_savepoint(conn, || {
        match conn.execute(&sql, rusqlite::params_from_iter(params.iter()))? {
            0 => Err(AppError::Invalid(ROW_GONE.into())),
            1 => Ok(()),
            _ => Err(AppError::Invalid(
                "The key matches more than one row; nothing was deleted".into(),
            )),
        }
    })
}

/// Adds a row. Column names are checked against the table; values are bound as text (`None`
/// is NULL) so SQLite applies each column's affinity. Columns left out get their defaults.
pub(super) fn insert_row(
    conn: &Connection,
    table: &str,
    values: &[(String, Option<String>)],
) -> AppResult<()> {
    let info = writable_table(conn, table)?;
    let mut columns = Vec::with_capacity(values.len());
    for (name, _) in values {
        let col = info
            .columns
            .iter()
            .find(|c| &c.name == name)
            .ok_or_else(|| AppError::Invalid(format!("Unknown column: '{name}'")))?;
        if columns.contains(&col.name.as_str()) {
            return Err(AppError::Invalid(format!("Column '{name}' is given twice")));
        }
        columns.push(col.name.as_str());
    }
    let quoted = quote_ident(&info.name);
    if columns.is_empty() {
        conn.execute(&format!("INSERT INTO {quoted} DEFAULT VALUES"), [])?;
        return Ok(());
    }
    let names = columns
        .iter()
        .map(|c| quote_ident(c))
        .collect::<Vec<_>>()
        .join(", ");
    let slots = (1..=columns.len())
        .map(|i| format!("?{i}"))
        .collect::<Vec<_>>()
        .join(", ");
    let params: Vec<Sql> = values
        .iter()
        .map(|(_, v)| v.as_ref().map_or(Sql::Null, |t| Sql::Text(t.clone())))
        .collect();
    conn.execute(
        &format!("INSERT INTO {quoted} ({names}) VALUES ({slots})"),
        rusqlite::params_from_iter(params.iter()),
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::query::value_to_json;
    use super::super::test_support::fixture;
    use super::*;

    fn key(column: &str, value: Value) -> Vec<KeyPart> {
        vec![KeyPart {
            column: column.into(),
            value,
        }]
    }

    fn cell(conn: &Connection, sql: &str) -> Value {
        conn.query_row(sql, [], |r| Ok(value_to_json(r.get_ref(0)?, None)))
            .unwrap()
    }

    #[test]
    fn edits_one_cell_found_by_primary_key() {
        let conn = fixture();
        update_cell(
            &conn,
            "USERS",
            &key("id", Value::from(2)),
            "name",
            Some("bobby"),
        )
        .unwrap();
        assert_eq!(
            cell(&conn, "SELECT name FROM users WHERE id=2"),
            Value::from("bobby")
        );
        assert_eq!(
            cell(&conn, "SELECT name FROM users WHERE id=1"),
            Value::from("ann")
        );

        // Text typed into a REAL column is converted by SQLite, like an INSERT would.
        update_cell(
            &conn,
            "users",
            &key("id", Value::from(2)),
            "score",
            Some("4.5"),
        )
        .unwrap();
        assert_eq!(
            cell(&conn, "SELECT score FROM users WHERE id=2"),
            Value::from(4.5)
        );
        update_cell(&conn, "users", &key("id", Value::from(1)), "score", None).unwrap();
        assert_eq!(
            cell(&conn, "SELECT score FROM users WHERE id=1"),
            Value::Null
        );
        update_cell(&conn, "users", &key("id", Value::from(1)), "note", Some("")).unwrap();
        assert_eq!(
            cell(&conn, "SELECT note FROM users WHERE id=1"),
            Value::from("")
        );
        // A big integer key arrives as a string and still finds its row.
        conn.execute(
            "INSERT INTO users (id, name) VALUES (9007199254740993, 'big')",
            [],
        )
        .unwrap();
        update_cell(
            &conn,
            "users",
            &key("id", Value::from("9007199254740993")),
            "name",
            Some("huge"),
        )
        .unwrap();
        assert_eq!(
            cell(&conn, "SELECT name FROM users WHERE id=9007199254740993"),
            Value::from("huge")
        );
    }

    #[test]
    fn composite_keys_must_be_complete() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE m (a INTEGER, b TEXT, v TEXT, PRIMARY KEY (b, a));
             INSERT INTO m VALUES (1,'x','one'),(1,'y','two');",
        )
        .unwrap();
        let both = vec![
            KeyPart {
                column: "a".into(),
                value: Value::from(1),
            },
            KeyPart {
                column: "b".into(),
                value: Value::from("y"),
            },
        ];
        update_cell(&conn, "m", &both, "v", Some("TWO")).unwrap();
        assert_eq!(
            cell(&conn, "SELECT v FROM m WHERE b='y'"),
            Value::from("TWO")
        );
        assert_eq!(
            cell(&conn, "SELECT v FROM m WHERE b='x'"),
            Value::from("one")
        );
        assert!(update_cell(&conn, "m", &key("a", Value::from(1)), "v", Some("!")).is_err());
        assert_eq!(
            cell(&conn, "SELECT COUNT(*) FROM m WHERE v='!'"),
            Value::from(0)
        );
    }

    #[test]
    fn refuses_what_cannot_be_edited_safely() {
        let conn = fixture();
        conn.execute_batch("CREATE TABLE nokey (a TEXT); INSERT INTO nokey VALUES ('x');")
            .unwrap();
        let k = key("id", Value::from(1));
        let err = |t: &str, k: &[KeyPart], c: &str| {
            update_cell(&conn, t, k, c, Some("z"))
                .unwrap_err()
                .to_string()
        };
        assert!(err("nokey", &key("a", Value::from("x")), "a").contains("no primary key"));
        assert!(err("big_orders", &k, "total").contains("Views"));
        assert!(err("users", &k, "avatar").contains("BLOB"));
        assert!(err("users", &k, "nope").contains("Unknown column"));
        assert!(err("users", &key("id", Value::from(99)), "name").contains("not found"));
        assert!(err("users", &key("name", Value::from("ann")), "note").contains("Missing key"));
        assert!(err("users", &k, "name\" = 'x' --").contains("Unknown column"));
        assert!(err("users; DROP TABLE users", &k, "name").contains("Unknown table"));
        assert!(update_cell(
            &conn,
            "users",
            &key("id", serde_json::json!([1])),
            "name",
            None
        )
        .is_err());
        assert_eq!(
            cell(&conn, "SELECT name FROM users WHERE id=1"),
            Value::from("ann")
        );
        assert_eq!(
            cell(&conn, "SELECT COUNT(*) FROM nokey WHERE a='z'"),
            Value::from(0)
        );
    }

    #[test]
    fn a_rejected_edit_changes_nothing_and_leaves_no_savepoint() {
        let conn = fixture();
        // name is NOT NULL.
        assert!(update_cell(&conn, "users", &key("id", Value::from(1)), "name", None).is_err());
        assert_eq!(
            cell(&conn, "SELECT name FROM users WHERE id=1"),
            Value::from("ann")
        );
        // The savepoint is gone, so a normal transaction still works afterwards.
        conn.execute_batch("BEGIN; COMMIT;").unwrap();
        update_cell(
            &conn,
            "users",
            &key("id", Value::from(1)),
            "name",
            Some("anna"),
        )
        .unwrap();
    }

    #[test]
    fn a_commit_refused_by_another_reader_leaves_no_open_transaction() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("busy.db");
        Connection::open(&path)
            .unwrap()
            .execute_batch("CREATE TABLE t (id INTEGER PRIMARY KEY, name TEXT); INSERT INTO t VALUES (1, 'a');")
            .unwrap();
        let conn = Connection::open(&path).unwrap();
        conn.busy_timeout(std::time::Duration::ZERO).unwrap();
        // Another connection holds a read transaction, so this commit cannot get its lock.
        let reader = Connection::open(&path).unwrap();
        reader
            .execute_batch("BEGIN; SELECT COUNT(*) FROM t")
            .unwrap();
        reader
            .query_row("SELECT COUNT(*) FROM t", [], |r| r.get::<_, i64>(0))
            .unwrap();

        let key = vec![KeyPart {
            column: "id".into(),
            value: Value::from(1),
        }];
        assert!(update_cell(&conn, "t", &key, "name", Some("b")).is_err());
        assert!(
            conn.is_autocommit(),
            "the failed edit must not stay pending in an open transaction"
        );
        reader.execute_batch("COMMIT").unwrap();
        let name: String = conn
            .query_row("SELECT name FROM t WHERE id = 1", [], |r| r.get(0))
            .unwrap();
        assert_eq!(name, "a");
    }

    #[test]
    fn deletes_exactly_the_keyed_row() {
        let conn = fixture();
        delete_row(&conn, "users", &key("id", Value::from(3))).unwrap();
        assert_eq!(cell(&conn, "SELECT COUNT(*) FROM users"), Value::from(2));
        assert!(delete_row(&conn, "users", &key("id", Value::from(3)))
            .unwrap_err()
            .to_string()
            .contains("not found"));
        assert!(delete_row(&conn, "big_orders", &key("id", Value::from(1))).is_err());
        conn.execute_batch("CREATE TABLE nokey (a TEXT); INSERT INTO nokey VALUES ('x');")
            .unwrap();
        assert!(delete_row(&conn, "nokey", &key("a", Value::from("x")))
            .unwrap_err()
            .to_string()
            .contains("no primary key"));
        assert_eq!(cell(&conn, "SELECT COUNT(*) FROM nokey"), Value::from(1));
        // The savepoint is released either way.
        conn.execute_batch("BEGIN; COMMIT;").unwrap();
    }

    #[test]
    fn inserts_with_affinity_and_defaults() {
        let conn = fixture();
        insert_row(
            &conn,
            "users",
            &[
                ("id".into(), Some("10".into())),
                ("name".into(), Some("dee".into())),
                ("score".into(), Some("2.5".into())),
                ("avatar".into(), None),
            ],
        )
        .unwrap();
        assert_eq!(
            cell(&conn, "SELECT score FROM users WHERE id=10"),
            Value::from(2.5)
        );
        assert_eq!(
            cell(&conn, "SELECT note FROM users WHERE id=10"),
            Value::from("x")
        );
        // NOT NULL is enforced by SQLite and nothing is added.
        assert!(insert_row(&conn, "users", &[("id".into(), Some("11".into()))]).is_err());
        assert!(insert_row(&conn, "users", &[("nope".into(), None)]).is_err());
        assert!(insert_row(
            &conn,
            "users",
            &[
                ("name".into(), Some("a".into())),
                ("name".into(), Some("b".into()))
            ]
        )
        .is_err());
        assert!(insert_row(&conn, "big_orders", &[]).is_err());
        assert_eq!(cell(&conn, "SELECT COUNT(*) FROM users"), Value::from(4));
        insert_row(&conn, "orders", &[("user_id".into(), Some("1".into()))]).unwrap();
        conn.execute_batch("CREATE TABLE d (x DEFAULT 7)").unwrap();
        insert_row(&conn, "d", &[]).unwrap();
        assert_eq!(cell(&conn, "SELECT x FROM d"), Value::from(7));
    }
}

//! MCP resources: read-only context that the client application chooses to load (the model does
//! not call them, unlike tools).
//!
//! - `sqlite://{database}/schema`: every table, view and index of a database with its `CREATE`
//!   statement. Listed once per shared database.
//! - `sqlite://{database}/tables/{table}`: one table or view, the same JSON as `describe_table`.
//!
//! Names in a URI are percent-encoded. Databases are reached only through
//! `AppState::resolve_mcp_db`, so a hidden database is "not found" like one that does not exist.

use super::rpc::{RpcError, ERR_INTERNAL, ERR_INVALID_PARAMS};
use super::tools::{table_json, DATA_NOTE};
use super::McpCtx;
use crate::error::AppError;
use crate::state::lock;
use percent_encoding::{percent_decode_str, utf8_percent_encode, AsciiSet, NON_ALPHANUMERIC};
use serde_json::{json, Value};

/// MCP's error code for a resource that does not exist.
pub(super) const ERR_RESOURCE_NOT_FOUND: i64 = -32002;
const SCHEME: &str = "sqlite://";
const MIME: &str = "application/json";
/// Characters left as they are in a URI segment (RFC 3986 unreserved).
const SEGMENT: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'_')
    .remove(b'.')
    .remove(b'~');

/// What a resource URI points at.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Target {
    Schema { database: String },
    Table { database: String, table: String },
}

impl Target {
    pub(super) fn uri(&self) -> String {
        let enc = |s: &str| utf8_percent_encode(s, SEGMENT).to_string();
        match self {
            Target::Schema { database } => format!("{SCHEME}{}/schema", enc(database)),
            Target::Table { database, table } => {
                format!("{SCHEME}{}/tables/{}", enc(database), enc(table))
            }
        }
    }

    pub(super) fn parse(uri: &str) -> Option<Target> {
        let decode = |s: &str| {
            percent_decode_str(s)
                .decode_utf8()
                .ok()
                .map(|d| d.into_owned())
                .filter(|d| !d.is_empty())
        };
        let parts: Vec<&str> = uri.strip_prefix(SCHEME)?.split('/').collect();
        match parts.as_slice() {
            [db, "schema"] => Some(Target::Schema {
                database: decode(db)?,
            }),
            [db, "tables", table] => Some(Target::Table {
                database: decode(db)?,
                table: decode(table)?,
            }),
            _ => None,
        }
    }
}

/// Runs database work off the async runtime: the state lock may wait for a running query.
pub(super) async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, RpcError> + Send + 'static,
) -> Result<T, RpcError> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|e| (ERR_INTERNAL, format!("Task failed: {e}")))?
}

/// The `resources/list` payload: one schema resource per shared database.
pub(super) async fn list(ctx: &McpCtx) -> Result<Value, RpcError> {
    let ctx = ctx.clone();
    blocking(move || {
        let guard = lock(&ctx.state);
        let resources: Vec<Value> = guard
            .dbs
            .iter()
            .filter(|d| d.mcp_exposed)
            .map(|d| {
                json!({
                    "uri": Target::Schema { database: d.alias.clone() }.uri(),
                    "name": format!("{}-schema", d.alias),
                    "title": format!("Schema of {}", d.alias),
                    "description": format!(
                        "Tables, views and indexes of the database '{}' with their CREATE statements.",
                        d.alias
                    ),
                    "mimeType": MIME,
                })
            })
            .collect();
        Ok(json!({ "resources": resources }))
    })
    .await
}

/// The `resources/templates/list` payload.
pub(super) fn templates() -> Value {
    json!({ "resourceTemplates": [
        {
            "uriTemplate": format!("{SCHEME}{{database}}/schema"),
            "name": "database-schema",
            "title": "Database schema",
            "description": "Tables, views and indexes of a database (a name from list_databases) with their CREATE statements.",
            "mimeType": MIME,
        },
        {
            "uriTemplate": format!("{SCHEME}{{database}}/tables/{{table}}"),
            "name": "table",
            "title": "Table or view",
            "description": "Columns, types, primary and foreign keys of one table or view, like describe_table.",
            "mimeType": MIME,
        },
    ]})
}

/// Handles `resources/read`.
pub(super) async fn read(ctx: &McpCtx, params: &Value) -> Result<Value, RpcError> {
    let uri = params
        .get("uri")
        .and_then(Value::as_str)
        .ok_or((ERR_INVALID_PARAMS, "Missing resource uri".to_string()))?
        .to_string();
    let target = Target::parse(&uri).ok_or_else(|| not_found(&uri))?;
    let ctx = ctx.clone();
    let text = blocking(move || content(&ctx, &target)).await?;
    Ok(json!({ "contents": [{ "uri": uri, "mimeType": MIME, "text": text.to_string() }] }))
}

/// The JSON a resource holds. Also embedded by prompts.
pub(super) fn content(ctx: &McpCtx, target: &Target) -> Result<Value, RpcError> {
    let mut guard = lock(&ctx.state);
    match target {
        Target::Schema { database } => {
            let db = guard.resolve_mcp_db(Some(database)).map_err(rpc_error)?;
            let schema = db.conn.schema().map_err(rpc_error)?;
            let object = |t: &crate::domain::TableInfo| json!({ "name": t.name, "sql": t.sql });
            Ok(json!({
                "note": DATA_NOTE,
                "database": db.alias,
                "tables": schema.tables.iter().map(object).collect::<Vec<_>>(),
                "views": schema.views.iter().map(object).collect::<Vec<_>>(),
                "indexes": schema.indexes.iter().map(|i| json!({
                    "name": i.name, "table": i.table, "sql": i.sql,
                })).collect::<Vec<_>>(),
            }))
        }
        Target::Table { database, table } => {
            let db = guard.resolve_mcp_db(Some(database)).map_err(rpc_error)?;
            let info = db.conn.describe(table).map_err(rpc_error)?;
            Ok(table_json(&db.alias, &info))
        }
    }
}

fn not_found(uri: &str) -> RpcError {
    (
        ERR_RESOURCE_NOT_FOUND,
        format!("Resource not found: {uri}. Use sqlite://<database>/schema or sqlite://<database>/tables/<table>."),
    )
}

/// An unknown database or table is "not found"; anything else is an internal error.
pub(super) fn rpc_error(e: AppError) -> RpcError {
    match e {
        AppError::Invalid(_) | AppError::NoDatabase => (ERR_RESOURCE_NOT_FOUND, e.to_string()),
        other => (ERR_INTERNAL, other.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uris_round_trip_with_odd_names() {
        for target in [
            Target::Schema {
                database: "app".into(),
            },
            Target::Table {
                database: "my db-2".into(),
                table: "order/items ü".into(),
            },
        ] {
            assert_eq!(Target::parse(&target.uri()), Some(target));
        }
        assert_eq!(
            Target::Table {
                database: "a b".into(),
                table: "x/y".into()
            }
            .uri(),
            "sqlite://a%20b/tables/x%2Fy"
        );
    }

    #[test]
    fn malformed_uris_are_rejected() {
        for uri in [
            "",
            "file:///etc/passwd",
            "sqlite://",
            "sqlite://app",
            "sqlite://app/other",
            "sqlite:///schema",
            "sqlite://app/tables/",
            "sqlite://app/tables/t/extra",
            "sqlite://%FF/schema",
        ] {
            assert_eq!(Target::parse(uri), None, "{uri}");
        }
    }
}

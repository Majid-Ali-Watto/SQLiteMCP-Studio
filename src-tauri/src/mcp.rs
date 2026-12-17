//! Embedded MCP server: JSON-RPC 2.0 over Streamable HTTP (`POST /mcp`).

use crate::db::{self, Access, GuardOpts, QueryResult};
use crate::error::AppError;
use crate::state::{lock, McpRuntime, McpStatus, SharedState};
use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Request, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Serialize;
use serde_json::{json, Map, Value};
use std::sync::Arc;
use subtle::ConstantTimeEq;

const SUPPORTED_PROTOCOLS: [&str; 3] = ["2025-06-18", "2025-03-26", "2024-11-05"];
const MAX_BODY_BYTES: usize = 1024 * 1024;

const ERR_PARSE: i64 = -32700;
const ERR_INVALID_REQUEST: i64 = -32600;
const ERR_METHOD_NOT_FOUND: i64 = -32601;
const ERR_INVALID_PARAMS: i64 = -32602;
const ERR_INTERNAL: i64 = -32603;
const ERR_DISABLED: i64 = -32000;

/// Reported to the app after a successful `write_query`.
#[derive(Debug, Clone, Serialize)]
pub struct McpWrite {
    pub database: String,
    pub sql: String,
    pub rows_affected: usize,
}

#[derive(Clone)]
pub struct McpCtx {
    pub state: SharedState,
    pub runtime: McpRuntime,
    pub on_write: Arc<dyn Fn(McpWrite) + Send + Sync>,
}

pub fn build_router(ctx: McpCtx) -> Router {
    let protected = Router::new()
        .route("/mcp", post(rpc))
        .layer(DefaultBodyLimit::max(MAX_BODY_BYTES))
        .layer(middleware::from_fn_with_state(ctx.clone(), guard));
    Router::new()
        .route("/health", get(|| async { Json(json!({ "status": "ok" })) }))
        .merge(protected)
        .with_state(ctx)
}

/// Binds the listener and serves until the process exits. Reports failures via `runtime.status`.
pub async fn serve(ctx: McpCtx) {
    let runtime = ctx.runtime.clone();
    let addr = ("127.0.0.1", runtime.port);
    let listener = match tokio::net::TcpListener::bind(addr).await {
        Ok(l) => l,
        Err(e) => {
            runtime.set_status(McpStatus::Failed(format!(
                "Cannot listen on 127.0.0.1:{} ({e}). Is another instance running?",
                runtime.port
            )));
            return;
        }
    };
    runtime.set_status(McpStatus::Running);
    if let Err(e) = axum::serve(listener, build_router(ctx)).await {
        runtime.set_status(McpStatus::Failed(format!("MCP server stopped: {e}")));
    }
}

// ---------------------------------------------------------------------------
// Middleware: Host / Origin / bearer token / enabled flag
// ---------------------------------------------------------------------------

fn host_is_loopback(host: &str, port: u16) -> bool {
    let host = host.to_ascii_lowercase();
    [
        format!("127.0.0.1:{port}"),
        format!("localhost:{port}"),
        format!("[::1]:{port}"),
    ]
    .contains(&host)
}

fn origin_is_loopback(origin: &str) -> bool {
    let rest = match origin
        .strip_prefix("http://")
        .or_else(|| origin.strip_prefix("https://"))
    {
        Some(r) => r,
        None => return false,
    };
    let authority = rest.split('/').next().unwrap_or("");
    let host = if let Some(stripped) = authority.strip_prefix('[') {
        // IPv6 literal: [::1] or [::1]:port
        stripped.split(']').next().unwrap_or("").to_string()
    } else {
        authority.split(':').next().unwrap_or("").to_string()
    };
    matches!(
        host.to_ascii_lowercase().as_str(),
        "127.0.0.1" | "localhost" | "::1"
    )
}

fn bearer_token(headers: &HeaderMap) -> Option<&str> {
    let value = headers.get(header::AUTHORIZATION)?.to_str().ok()?;
    let (scheme, token) = value.split_once(' ')?;
    scheme.eq_ignore_ascii_case("bearer").then(|| token.trim())
}

fn rpc_error_body(id: Value, code: i64, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

async fn guard(State(ctx): State<McpCtx>, req: Request, next: Next) -> Response {
    let headers = req.headers();

    let host_ok = headers
        .get(header::HOST)
        .and_then(|h| h.to_str().ok())
        .map(|h| host_is_loopback(h, ctx.runtime.port))
        .unwrap_or(false);
    let origin_ok = match headers.get(header::ORIGIN) {
        None => true,
        Some(o) => o.to_str().map(origin_is_loopback).unwrap_or(false),
    };
    if !host_ok || !origin_ok {
        return (
            StatusCode::FORBIDDEN,
            "Forbidden: invalid Host or Origin header",
        )
            .into_response();
    }

    let expected = ctx.runtime.token();
    let authorized = bearer_token(headers)
        .map(|given| bool::from(given.as_bytes().ct_eq(expected.as_bytes())))
        .unwrap_or(false);
    if !authorized {
        return (
            StatusCode::UNAUTHORIZED,
            [(header::WWW_AUTHENTICATE, "Bearer")],
            "Unauthorized: missing or invalid bearer token",
        )
            .into_response();
    }

    if !lock(&ctx.state).mcp_enabled {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(rpc_error_body(
                Value::Null,
                ERR_DISABLED,
                "MCP server is disabled in SQLiteMCP Studio",
            )),
        )
            .into_response();
    }

    next.run(req).await
}

// ---------------------------------------------------------------------------
// JSON-RPC
// ---------------------------------------------------------------------------

async fn rpc(State(ctx): State<McpCtx>, body: Bytes) -> Response {
    let parsed: Value = match serde_json::from_slice(&body) {
        Ok(v) => v,
        Err(e) => {
            return Json(rpc_error_body(
                Value::Null,
                ERR_PARSE,
                &format!("Parse error: {e}"),
            ))
            .into_response()
        }
    };

    match parsed {
        Value::Array(items) => {
            if items.is_empty() {
                return Json(rpc_error_body(
                    Value::Null,
                    ERR_INVALID_REQUEST,
                    "Empty batch",
                ))
                .into_response();
            }
            let mut responses = Vec::new();
            for item in &items {
                if let Some(r) = dispatch(&ctx, item).await {
                    responses.push(r);
                }
            }
            if responses.is_empty() {
                StatusCode::ACCEPTED.into_response()
            } else {
                Json(Value::Array(responses)).into_response()
            }
        }
        single => match dispatch(&ctx, &single).await {
            Some(r) => Json(r).into_response(),
            None => StatusCode::ACCEPTED.into_response(),
        },
    }
}

/// Handles one JSON-RPC message. Returns `None` for notifications and client responses.
async fn dispatch(ctx: &McpCtx, msg: &Value) -> Option<Value> {
    let obj = match msg.as_object() {
        Some(o) => o,
        None => {
            return Some(rpc_error_body(
                Value::Null,
                ERR_INVALID_REQUEST,
                "Request must be an object",
            ))
        }
    };
    let method = match obj.get("method").and_then(Value::as_str) {
        Some(m) => m,
        // A response from the client (has result/error, no method): nothing to do.
        None if obj.contains_key("result") || obj.contains_key("error") => return None,
        None => {
            return Some(rpc_error_body(
                obj.get("id").cloned().unwrap_or(Value::Null),
                ERR_INVALID_REQUEST,
                "Missing method",
            ))
        }
    };
    // No id means notification: never answer.
    let id = obj.get("id")?.clone();
    let params = obj.get("params").cloned().unwrap_or(Value::Null);

    let outcome = match method {
        "initialize" => Ok(initialize_result(&params)),
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({ "tools": tool_definitions() })),
        "tools/call" => handle_tool_call(ctx, &params).await,
        other => Err((ERR_METHOD_NOT_FOUND, format!("Method not found: {other}"))),
    };

    Some(match outcome {
        Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
        Err((code, message)) => rpc_error_body(id, code, &message),
    })
}

fn initialize_result(params: &Value) -> Value {
    let requested = params.get("protocolVersion").and_then(Value::as_str);
    let version = requested
        .filter(|v| SUPPORTED_PROTOCOLS.contains(v))
        .unwrap_or(SUPPORTED_PROTOCOLS[0]);
    json!({
        "protocolVersion": version,
        "capabilities": { "tools": { "listChanged": false } },
        "serverInfo": { "name": "sqlite-viewer", "version": env!("CARGO_PKG_VERSION") },
        "instructions": "Query SQLite databases opened in SQLiteMCP Studio. Call list_databases first; \
            when more than one database is available pass its name as the 'database' argument. \
            Then use list_tables and describe_table. write_query only works for databases where the user enabled Read-Write."
    })
}

fn tool_definitions() -> Value {
    let database = json!({
        "type": "string",
        "description": "Database name from list_databases. Optional when only one database is available."
    });
    json!([
        {
            "name": "list_databases",
            "description": "List the databases the user has made available to MCP clients, with their names and whether writing is allowed.",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
        },
        {
            "name": "list_tables",
            "description": "List all tables and views in a database.",
            "inputSchema": {
                "type": "object",
                "properties": { "database": database },
                "additionalProperties": false
            }
        },
        {
            "name": "describe_table",
            "description": "Describe a table or view: columns, types, primary keys and foreign keys.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "database": database,
                    "table_name": { "type": "string", "description": "Name of the table or view" }
                },
                "required": ["table_name"],
                "additionalProperties": false
            }
        },
        {
            "name": "read_query",
            "description": "Run one read-only SQL statement (SELECT, WITH ... SELECT, EXPLAIN). \
                Returns at most 200 rows unless the query has its own LIMIT (hard maximum 1000).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "database": database,
                    "sql": { "type": "string", "description": "A single SELECT statement" }
                },
                "required": ["sql"],
                "additionalProperties": false
            }
        },
        {
            "name": "write_query",
            "description": "Run one INSERT, UPDATE or DELETE statement. Fails unless the user enabled Read-Write for that database in SQLiteMCP Studio. DDL is not allowed.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "database": database,
                    "sql": { "type": "string", "description": "A single INSERT, UPDATE or DELETE statement" }
                },
                "required": ["sql"],
                "additionalProperties": false
            }
        }
    ])
}

async fn handle_tool_call(ctx: &McpCtx, params: &Value) -> Result<Value, (i64, String)> {
    let name = params
        .get("name")
        .and_then(Value::as_str)
        .ok_or((ERR_INVALID_PARAMS, "Missing tool name".to_string()))?
        .to_string();
    let args = params
        .get("arguments")
        .cloned()
        .unwrap_or_else(|| json!({}));
    if !args.is_object() {
        return Err((ERR_INVALID_PARAMS, "arguments must be an object".into()));
    }
    if ![
        "list_databases",
        "list_tables",
        "describe_table",
        "read_query",
        "write_query",
    ]
    .contains(&name.as_str())
    {
        return Err((ERR_INVALID_PARAMS, format!("Unknown tool: {name}")));
    }

    let state = ctx.state.clone();
    let on_write = ctx.on_write.clone();
    let output =
        tokio::task::spawn_blocking(move || call_tool(&state, &name, &args, on_write.as_ref()))
            .await
            .map_err(|e| (ERR_INTERNAL, format!("Tool task failed: {e}")))?;

    Ok(match output {
        Ok(value) => tool_result(&value, false),
        Err(e) => tool_result(&Value::String(e.to_string()), true),
    })
}

fn tool_result(value: &Value, is_error: bool) -> Value {
    let text = match value {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    };
    json!({ "content": [{ "type": "text", "text": text }], "isError": is_error })
}

fn string_arg<'a>(args: &'a Value, key: &str) -> Result<&'a str, AppError> {
    args.get(key)
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| AppError::Invalid(format!("Missing required string argument '{key}'")))
}

/// Runs a tool against the shared state. Blocking: call from `spawn_blocking`.
pub fn call_tool(
    state: &SharedState,
    name: &str,
    args: &Value,
    on_write: &(dyn Fn(McpWrite) + Send + Sync),
) -> Result<Value, AppError> {
    let database = args.get("database").and_then(Value::as_str);
    match name {
        "list_databases" => {
            let guard = lock(state);
            let databases: Vec<Value> = guard
                .dbs
                .iter()
                .filter(|d| d.mcp_exposed)
                .map(|d| {
                    json!({
                        "name": d.alias,
                        "path": d.path,
                        "writable": !d.mcp_read_only,
                    })
                })
                .collect();
            Ok(json!({ "databases": databases }))
        }
        "list_tables" => {
            let mut guard = lock(state);
            let db = guard.resolve_mcp_db(database)?;
            Ok(json!({ "database": db.alias, "tables": db::list_objects(&db.conn)? }))
        }
        "describe_table" => {
            let table = string_arg(args, "table_name")?;
            let mut guard = lock(state);
            let db = guard.resolve_mcp_db(database)?;
            let info = db::describe_table(&db.conn, table)?;
            let primary_key: Vec<&str> = {
                let mut pk: Vec<_> = info.columns.iter().filter(|c| c.pk > 0).collect();
                pk.sort_by_key(|c| c.pk);
                pk.into_iter().map(|c| c.name.as_str()).collect()
            };
            Ok(json!({
                "database": db.alias,
                "name": info.name,
                "type": info.kind,
                "columns": info.columns.iter().map(|c| json!({
                    "name": c.name,
                    "type": c.data_type,
                    "not_null": c.not_null,
                    "default": c.default_value,
                    "primary_key": c.pk > 0,
                })).collect::<Vec<_>>(),
                "primary_key": primary_key,
                "foreign_keys": info.foreign_keys.iter().map(|f| json!({
                    "from": f.from,
                    "table": f.table,
                    "to": f.to,
                    "on_update": f.on_update,
                    "on_delete": f.on_delete,
                })).collect::<Vec<_>>(),
                "sql": info.sql,
            }))
        }
        "read_query" => {
            let sql = string_arg(args, "sql")?;
            let mut guard = lock(state);
            let db = guard.resolve_mcp_db(database)?;
            let result =
                db::run_guarded(&mut db.conn, sql, Access::ReadOnly, GuardOpts::default())?;
            let mut out = rows_json(&result);
            out["database"] = json!(db.alias);
            Ok(out)
        }
        "write_query" => {
            let sql = string_arg(args, "sql")?;
            let (alias, result) = {
                let mut guard = lock(state);
                let db = guard.resolve_mcp_db(database)?;
                if db.mcp_read_only {
                    return Err(AppError::Denied(format!(
                        "Write access is disabled for database '{}'. Enable Read-Write for it in SQLiteMCP Studio's status bar to allow write_query.",
                        db.alias
                    )));
                }
                let result =
                    db::run_guarded(&mut db.conn, sql, Access::ReadWrite, GuardOpts::default())?;
                (db.alias.clone(), result)
            };
            on_write(McpWrite {
                database: alias.clone(),
                sql: sql.to_string(),
                rows_affected: result.rows_affected,
            });
            let mut out = json!({ "database": alias, "rows_affected": result.rows_affected });
            if result.returns_rows {
                out["returning"] = rows_json(&result);
            }
            Ok(out)
        }
        other => Err(AppError::Invalid(format!("Unknown tool: {other}"))),
    }
}

/// Rows as objects keyed by column name (duplicate names get `_2`, `_3`, ... suffixes).
fn rows_json(result: &QueryResult) -> Value {
    let mut keys: Vec<String> = Vec::with_capacity(result.columns.len());
    for col in &result.columns {
        let mut key = col.clone();
        let mut n = 2;
        while keys.contains(&key) {
            key = format!("{col}_{n}");
            n += 1;
        }
        keys.push(key);
    }
    let rows: Vec<Value> = result
        .rows
        .iter()
        .map(|row| {
            let mut m = Map::new();
            for (k, v) in keys.iter().zip(row) {
                m.insert(k.clone(), v.clone());
            }
            Value::Object(m)
        })
        .collect();
    json!({
        "columns": result.columns,
        "rows": rows,
        "row_count": result.rows.len(),
        "truncated": result.truncated,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::new_shared_state;
    use axum::body::Body;
    use axum::http::Request as HttpRequest;
    use http_body_util::BodyExt;
    use std::sync::Mutex;
    use tower::ServiceExt;

    const TOKEN: &str = "test-token-0123456789abcdef0123456789abcdef";
    const PORT: u16 = 3333;

    struct Harness {
        router: Router,
        state: SharedState,
        writes: Arc<Mutex<Vec<McpWrite>>>,
    }

    fn users_db() -> rusqlite::Connection {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT NOT NULL);
             CREATE TABLE posts (id INTEGER PRIMARY KEY, user_id INTEGER REFERENCES users(id), title TEXT);
             INSERT INTO users (name) VALUES ('ann'), ('bob');",
        )
        .unwrap();
        conn
    }

    /// One database, "main", exposed and read-only.
    fn harness() -> Harness {
        let state = new_shared_state();
        lock(&state).add_db(users_db(), "/projects/main.db".into());
        let writes = Arc::new(Mutex::new(Vec::new()));
        let sink = writes.clone();
        let ctx = McpCtx {
            state: state.clone(),
            runtime: McpRuntime::with_token(
                PORT,
                TOKEN.into(),
                std::env::temp_dir().join("unused-token"),
            ),
            on_write: Arc::new(move |w| sink.lock().unwrap().push(w)),
        };
        Harness {
            router: build_router(ctx),
            state,
            writes,
        }
    }

    fn user_count(h: &Harness, index: usize) -> i64 {
        lock(&h.state).dbs[index]
            .conn
            .query_row("SELECT COUNT(*) FROM users", [], |r| r.get(0))
            .unwrap()
    }

    fn post_req(
        host: &str,
        token: Option<&str>,
        origin: Option<&str>,
        body: &str,
    ) -> HttpRequest<Body> {
        let mut b = HttpRequest::builder()
            .method("POST")
            .uri("/mcp")
            .header("host", host)
            .header("content-type", "application/json");
        if let Some(t) = token {
            b = b.header("authorization", format!("Bearer {t}"));
        }
        if let Some(o) = origin {
            b = b.header("origin", o);
        }
        b.body(Body::from(body.to_string())).unwrap()
    }

    async fn send(h: &Harness, req: HttpRequest<Body>) -> (StatusCode, Value) {
        let resp = h.router.clone().oneshot(req).await.unwrap();
        let status = resp.status();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        let value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        (status, value)
    }

    async fn rpc_call(h: &Harness, method: &str, params: Value) -> (StatusCode, Value) {
        let body =
            json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params }).to_string();
        send(h, post_req("127.0.0.1:3333", Some(TOKEN), None, &body)).await
    }

    async fn tool(h: &Harness, name: &str, args: Value) -> Value {
        let (status, v) =
            rpc_call(h, "tools/call", json!({ "name": name, "arguments": args })).await;
        assert_eq!(status, StatusCode::OK);
        v["result"].clone()
    }

    fn text(result: &Value) -> String {
        result["content"][0]["text"].as_str().unwrap().to_string()
    }

    // -- auth -------------------------------------------------------------

    #[tokio::test]
    async fn rejects_missing_or_wrong_token() {
        let h = harness();
        let body = r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#;
        let (s, _) = send(&h, post_req("127.0.0.1:3333", None, None, body)).await;
        assert_eq!(s, StatusCode::UNAUTHORIZED);
        let (s, _) = send(&h, post_req("127.0.0.1:3333", Some("wrong"), None, body)).await;
        assert_eq!(s, StatusCode::UNAUTHORIZED);
        let (s, _) = send(&h, post_req("127.0.0.1:3333", Some(TOKEN), None, body)).await;
        assert_eq!(s, StatusCode::OK);
    }

    #[tokio::test]
    async fn rejects_foreign_host_and_origin() {
        let h = harness();
        let body = r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#;
        for host in [
            "evil.example.com",
            "evil.example.com:3333",
            "127.0.0.1:9999",
            "127.0.0.1",
        ] {
            let (s, _) = send(&h, post_req(host, Some(TOKEN), None, body)).await;
            assert_eq!(s, StatusCode::FORBIDDEN, "host {host}");
        }
        for origin in [
            "https://evil.example.com",
            "http://localhost.evil.com",
            "null",
            "tauri://localhost",
        ] {
            let (s, _) = send(
                &h,
                post_req("127.0.0.1:3333", Some(TOKEN), Some(origin), body),
            )
            .await;
            assert_eq!(s, StatusCode::FORBIDDEN, "origin {origin}");
        }
        for origin in [
            "http://localhost:5173",
            "http://127.0.0.1:3333",
            "http://[::1]:8080",
        ] {
            let (s, _) = send(
                &h,
                post_req("localhost:3333", Some(TOKEN), Some(origin), body),
            )
            .await;
            assert_eq!(s, StatusCode::OK, "origin {origin}");
        }
    }

    #[tokio::test]
    async fn disabled_server_returns_503_after_auth() {
        let h = harness();
        lock(&h.state).mcp_enabled = false;
        let body = r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#;
        let (s, v) = send(&h, post_req("127.0.0.1:3333", Some(TOKEN), None, body)).await;
        assert_eq!(s, StatusCode::SERVICE_UNAVAILABLE);
        assert!(v["error"]["message"].as_str().unwrap().contains("disabled"));
        let (s, _) = send(&h, post_req("127.0.0.1:3333", None, None, body)).await;
        assert_eq!(
            s,
            StatusCode::UNAUTHORIZED,
            "unauthenticated callers learn nothing"
        );
    }

    #[tokio::test]
    async fn get_mcp_is_not_allowed_and_health_is_open() {
        let h = harness();
        let req = HttpRequest::builder()
            .method("GET")
            .uri("/mcp")
            .header("host", "127.0.0.1:3333")
            .header("authorization", format!("Bearer {TOKEN}"))
            .body(Body::empty())
            .unwrap();
        let (s, _) = send(&h, req).await;
        assert_eq!(s, StatusCode::METHOD_NOT_ALLOWED);
        let req = HttpRequest::builder()
            .uri("/health")
            .body(Body::empty())
            .unwrap();
        let (s, v) = send(&h, req).await;
        assert_eq!(s, StatusCode::OK);
        assert_eq!(v["status"], "ok");
    }

    // -- protocol ---------------------------------------------------------

    #[tokio::test]
    async fn initialize_ping_and_list() {
        let h = harness();
        let (_, v) = rpc_call(&h, "initialize", json!({ "protocolVersion": "2025-03-26" })).await;
        assert_eq!(v["result"]["protocolVersion"], "2025-03-26");
        assert_eq!(v["result"]["serverInfo"]["name"], "sqlite-viewer");
        let (_, v) = rpc_call(&h, "initialize", json!({ "protocolVersion": "1999-01-01" })).await;
        assert_eq!(v["result"]["protocolVersion"], SUPPORTED_PROTOCOLS[0]);
        let (_, v) = rpc_call(&h, "ping", Value::Null).await;
        assert_eq!(v["result"], json!({}));
        let (_, v) = rpc_call(&h, "tools/list", Value::Null).await;
        let names: Vec<_> = v["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["name"].as_str().unwrap().to_string())
            .collect();
        assert_eq!(
            names,
            [
                "list_databases",
                "list_tables",
                "describe_table",
                "read_query",
                "write_query"
            ]
        );
        let (_, v) = rpc_call(&h, "bogus/method", Value::Null).await;
        assert_eq!(v["error"]["code"], ERR_METHOD_NOT_FOUND);
    }

    #[tokio::test]
    async fn notifications_get_202_and_bad_json_gets_parse_error() {
        let h = harness();
        let body = r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#;
        let (s, _) = send(&h, post_req("127.0.0.1:3333", Some(TOKEN), None, body)).await;
        assert_eq!(s, StatusCode::ACCEPTED);
        let (s, v) = send(&h, post_req("127.0.0.1:3333", Some(TOKEN), None, "{nope")).await;
        assert_eq!(s, StatusCode::OK);
        assert_eq!(v["error"]["code"], ERR_PARSE);
    }

    #[tokio::test]
    async fn batches_are_supported() {
        let h = harness();
        let body = r#"[{"jsonrpc":"2.0","id":1,"method":"ping"},{"jsonrpc":"2.0","method":"notifications/initialized"},{"jsonrpc":"2.0","id":2,"method":"ping"}]"#;
        let (s, v) = send(&h, post_req("127.0.0.1:3333", Some(TOKEN), None, body)).await;
        assert_eq!(s, StatusCode::OK);
        assert_eq!(v.as_array().unwrap().len(), 2);
    }

    // -- tools ------------------------------------------------------------

    #[tokio::test]
    async fn list_and_describe() {
        let h = harness();
        let r = tool(&h, "list_tables", json!({})).await;
        assert_eq!(r["isError"], false);
        let t: Value = serde_json::from_str(&text(&r)).unwrap();
        assert_eq!(t["tables"].as_array().unwrap().len(), 2);

        let r = tool(&h, "describe_table", json!({ "table_name": "POSTS" })).await;
        let t: Value = serde_json::from_str(&text(&r)).unwrap();
        assert_eq!(t["name"], "posts");
        assert_eq!(t["primary_key"], json!(["id"]));
        assert_eq!(t["foreign_keys"][0]["table"], "users");
        assert_eq!(t["columns"].as_array().unwrap().len(), 3);

        let r = tool(&h, "describe_table", json!({ "table_name": "ghost" })).await;
        assert_eq!(r["isError"], true);
        let r = tool(&h, "describe_table", json!({})).await;
        assert_eq!(r["isError"], true);
    }

    #[tokio::test]
    async fn read_query_returns_objects_and_blocks_writes() {
        let h = harness();
        let r = tool(
            &h,
            "read_query",
            json!({ "sql": "SELECT id, name FROM users ORDER BY id" }),
        )
        .await;
        assert_eq!(r["isError"], false);
        let t: Value = serde_json::from_str(&text(&r)).unwrap();
        assert_eq!(t["rows"][0], json!({ "id": 1, "name": "ann" }));
        assert_eq!(t["row_count"], 2);
        assert_eq!(t["truncated"], false);

        for sql in [
            "DELETE FROM users",
            "DROP TABLE users",
            "PRAGMA user_version = 4",
            "ATTACH ':memory:' AS x",
            "SELECT 1; SELECT 2",
        ] {
            let r = tool(&h, "read_query", json!({ "sql": sql })).await;
            assert_eq!(r["isError"], true, "{sql}");
        }
        assert_eq!(user_count(&h, 0), 2);
    }

    #[tokio::test]
    async fn write_query_is_denied_in_read_only_mode() {
        let h = harness();
        assert!(lock(&h.state).dbs[0].mcp_read_only);
        let r = tool(
            &h,
            "write_query",
            json!({ "sql": "INSERT INTO users (name) VALUES ('eve')" }),
        )
        .await;
        assert_eq!(r["isError"], true);
        assert!(text(&r).contains("Read-Write"), "{}", text(&r));
        assert!(
            h.writes.lock().unwrap().is_empty(),
            "no event on denied write"
        );
        assert_eq!(user_count(&h, 0), 2);
    }

    #[tokio::test]
    async fn write_query_works_in_read_write_mode_and_notifies() {
        let h = harness();
        lock(&h.state).dbs[0].mcp_read_only = false;
        let r = tool(
            &h,
            "write_query",
            json!({ "sql": "INSERT INTO users (name) VALUES ('eve')" }),
        )
        .await;
        assert_eq!(r["isError"], false, "{}", text(&r));
        let t: Value = serde_json::from_str(&text(&r)).unwrap();
        assert_eq!(t["rows_affected"], 1);
        {
            let w = h.writes.lock().unwrap();
            assert_eq!(w.len(), 1);
            assert_eq!(w[0].rows_affected, 1);
        }

        let r = tool(
            &h,
            "write_query",
            json!({ "sql": "UPDATE users SET name = 'x' WHERE id = 1 RETURNING id, name" }),
        )
        .await;
        let t: Value = serde_json::from_str(&text(&r)).unwrap();
        assert_eq!(t["returning"]["rows"][0], json!({ "id": 1, "name": "x" }));

        for sql in [
            "DROP TABLE users",
            "CREATE TABLE z (a)",
            "SELECT * FROM users",
            "PRAGMA user_version = 9",
            "ATTACH ':memory:' AS x",
            "INSERT INTO users (name) VALUES ('a'); DROP TABLE users",
        ] {
            let r = tool(&h, "write_query", json!({ "sql": sql })).await;
            assert_eq!(r["isError"], true, "{sql}");
        }
        assert_eq!(
            h.writes.lock().unwrap().len(),
            2,
            "failed writes emit nothing"
        );
    }

    #[tokio::test]
    async fn no_database_open_is_a_tool_error() {
        let h = harness();
        lock(&h.state).dbs.clear();
        let r = tool(&h, "list_tables", json!({})).await;
        assert_eq!(r["isError"], true);
        assert!(text(&r).contains("No database"), "{}", text(&r));
    }

    // -- several databases, per-database access -----------------------------

    /// "main" (exposed, read-only), "team" (exposed, read-write), "secret" (hidden).
    fn multi_harness() -> Harness {
        let h = harness();
        {
            let mut s = lock(&h.state);
            let team = s.add_db(users_db(), "/projects/team.db".into());
            s.set_db_mcp(team, true, false).unwrap();
            let secret = s.add_db(users_db(), "/projects/secret.db".into());
            s.set_db_mcp(secret, false, false).unwrap();
        }
        h
    }

    #[tokio::test]
    async fn list_databases_shows_only_exposed_ones() {
        let h = multi_harness();
        let r = tool(&h, "list_databases", json!({})).await;
        let t: Value = serde_json::from_str(&text(&r)).unwrap();
        let dbs = t["databases"].as_array().unwrap();
        assert_eq!(dbs.len(), 2);
        assert_eq!(
            dbs[0],
            json!({ "name": "main", "path": "/projects/main.db", "writable": false })
        );
        assert_eq!(dbs[1]["name"], "team");
        assert_eq!(dbs[1]["writable"], true);
        assert!(
            !text(&r).contains("secret"),
            "hidden databases never appear"
        );
    }

    #[tokio::test]
    async fn several_databases_require_a_name() {
        let h = multi_harness();
        let r = tool(&h, "list_tables", json!({})).await;
        assert_eq!(r["isError"], true);
        assert!(
            text(&r).contains("main") && text(&r).contains("team"),
            "{}",
            text(&r)
        );

        let r = tool(&h, "list_tables", json!({ "database": "TEAM" })).await;
        assert_eq!(r["isError"], false, "{}", text(&r));
        let t: Value = serde_json::from_str(&text(&r)).unwrap();
        assert_eq!(t["database"], "team");
    }

    #[tokio::test]
    async fn hidden_database_is_unreachable_by_every_tool() {
        let h = multi_harness();
        for (name, args) in [
            ("list_tables", json!({ "database": "secret" })),
            (
                "describe_table",
                json!({ "database": "secret", "table_name": "users" }),
            ),
            (
                "read_query",
                json!({ "database": "secret", "sql": "SELECT * FROM users" }),
            ),
            (
                "write_query",
                json!({ "database": "secret", "sql": "DELETE FROM users" }),
            ),
            (
                "read_query",
                json!({ "database": "/projects/secret.db", "sql": "SELECT 1" }),
            ),
        ] {
            let r = tool(&h, name, args).await;
            assert_eq!(r["isError"], true, "{name}");
            assert!(text(&r).contains("Unknown database"), "{}", text(&r));
            let available = text(&r)
                .split("Available databases:")
                .nth(1)
                .unwrap_or("")
                .to_string();
            assert!(
                !available.contains("secret"),
                "the list of available databases must not include hidden ones: {}",
                text(&r)
            );
        }
        assert_eq!(user_count(&h, 2), 2, "hidden data untouched");
    }

    #[tokio::test]
    async fn write_access_is_decided_per_database() {
        let h = multi_harness();
        let denied = tool(
            &h,
            "write_query",
            json!({ "database": "main", "sql": "INSERT INTO users (name) VALUES ('x')" }),
        )
        .await;
        assert_eq!(denied["isError"], true);
        assert!(text(&denied).contains("'main'"), "{}", text(&denied));

        let ok = tool(
            &h,
            "write_query",
            json!({ "database": "team", "sql": "INSERT INTO users (name) VALUES ('x')" }),
        )
        .await;
        assert_eq!(ok["isError"], false, "{}", text(&ok));
        assert_eq!(user_count(&h, 0), 2, "main unchanged");
        assert_eq!(user_count(&h, 1), 3, "team changed");
        let w = h.writes.lock().unwrap();
        assert_eq!(w.len(), 1);
        assert_eq!(w[0].database, "team");
    }

    #[tokio::test]
    async fn queries_hit_the_database_that_was_named() {
        let h = multi_harness();
        lock(&h.state).dbs[1]
            .conn
            .execute_batch("DELETE FROM users WHERE name = 'bob'")
            .unwrap();
        for (db, expected) in [("main", 2), ("team", 1)] {
            let r = tool(
                &h,
                "read_query",
                json!({ "database": db, "sql": "SELECT COUNT(*) AS n FROM users" }),
            )
            .await;
            let t: Value = serde_json::from_str(&text(&r)).unwrap();
            assert_eq!(t["rows"][0]["n"], expected, "{db}");
            assert_eq!(t["database"], db);
        }
    }

    #[tokio::test]
    async fn closing_or_hiding_the_only_database_makes_tools_fail_cleanly() {
        let h = harness();
        lock(&h.state).set_db_mcp(1, false, true).unwrap();
        let r = tool(&h, "list_tables", json!({})).await;
        assert_eq!(r["isError"], true);
        assert!(
            text(&r).contains("No database is available"),
            "{}",
            text(&r)
        );
        let r = tool(&h, "list_databases", json!({})).await;
        assert_eq!(r["isError"], false);
        assert_eq!(
            serde_json::from_str::<Value>(&text(&r)).unwrap()["databases"],
            json!([])
        );
    }

    #[tokio::test]
    async fn server_starts_on_a_real_port_and_reports_conflicts() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let make_ctx = || McpCtx {
            state: new_shared_state(),
            runtime: McpRuntime::with_token(
                port,
                TOKEN.into(),
                std::env::temp_dir().join("unused-token"),
            ),
            on_write: Arc::new(|_| {}),
        };

        let first = make_ctx();
        let first_runtime = first.runtime.clone();
        let task = tokio::spawn(serve(first));
        for _ in 0..100 {
            if first_runtime.status() == McpStatus::Running {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        assert_eq!(first_runtime.status(), McpStatus::Running);

        let second = make_ctx();
        let second_runtime = second.runtime.clone();
        serve(second).await;
        assert!(
            matches!(second_runtime.status(), McpStatus::Failed(m) if m.contains("Cannot listen")),
            "port conflict must be reported"
        );
        task.abort();
    }

    #[tokio::test]
    async fn unknown_tool_is_invalid_params() {
        let h = harness();
        let (_, v) = rpc_call(
            &h,
            "tools/call",
            json!({ "name": "drop_everything", "arguments": {} }),
        )
        .await;
        assert_eq!(v["error"]["code"], ERR_INVALID_PARAMS);
    }

    #[test]
    fn host_and_origin_helpers() {
        assert!(host_is_loopback("LOCALHOST:3333", 3333));
        assert!(!host_is_loopback("localhost:3334", 3333));
        assert!(origin_is_loopback("http://[::1]:5173"));
        assert!(!origin_is_loopback("http://127.0.0.1.evil.com"));
        assert!(!origin_is_loopback("ftp://localhost"));
    }

    #[test]
    fn duplicate_column_names_are_disambiguated() {
        let r = QueryResult {
            columns: vec!["a".into(), "a".into()],
            rows: vec![vec![json!(1), json!(2)]],
            rows_affected: 0,
            execution_time_ms: 0.0,
            truncated: false,
            returns_rows: true,
        };
        assert_eq!(rows_json(&r)["rows"][0], json!({ "a": 1, "a_2": 2 }));
    }
}

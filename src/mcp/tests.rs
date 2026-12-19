//! The MCP router end to end, in process (`tower::ServiceExt::oneshot`).

use super::rpc::{
    ERR_INVALID_PARAMS, ERR_INVALID_REQUEST, ERR_METHOD_NOT_FOUND, ERR_PARSE, SUPPORTED_PROTOCOLS,
};
use super::*;
use crate::domain::limits::MCP_MAX_BATCH;
use crate::domain::Database;
use crate::drivers::sqlite::SqliteDatabase;
use crate::state::{lock, new_shared_state};
use axum::body::Body;
use axum::http::Request as HttpRequest;
use axum::http::StatusCode;
use http_body_util::BodyExt;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::Mutex;
use tower::ServiceExt;

const TOKEN: &str = "test-token-0123456789abcdef0123456789abcdef";
const PORT: u16 = 3333;

struct Harness {
    router: Router,
    state: SharedState,
    runtime: McpRuntime,
    writes: Arc<Mutex<Vec<McpWrite>>>,
    /// The audit log lives in this folder for the life of the harness.
    audit_path: PathBuf,
    _audit_dir: tempfile::TempDir,
}

fn users_db(location: &str) -> Box<dyn Database> {
    let conn = rusqlite::Connection::open_in_memory().unwrap();
    conn.execute_batch(
        "CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT NOT NULL);
         CREATE TABLE posts (id INTEGER PRIMARY KEY, user_id INTEGER REFERENCES users(id), title TEXT);
         INSERT INTO users (name) VALUES ('ann'), ('bob');",
    )
    .unwrap();
    Box::new(SqliteDatabase::from_connection(conn, location))
}

/// One database, "main", exposed and read-only.
fn harness() -> Harness {
    let state = new_shared_state();
    lock(&state).add_db(users_db("/projects/main.db"));
    let writes = Arc::new(Mutex::new(Vec::new()));
    let sink = writes.clone();
    let runtime = McpRuntime::with_token(
        PORT,
        TOKEN.into(),
        std::env::temp_dir().join("unused-token"),
    );
    let audit_dir = tempfile::tempdir().unwrap();
    let audit_path = audit_dir.path().join("mcp-audit.log");
    let ctx = McpCtx {
        state: state.clone(),
        runtime: runtime.clone(),
        on_write: Arc::new(move |w| sink.lock().unwrap().push(w)),
        audit: AuditLog::new(audit_path.clone()),
    };
    Harness {
        router: build_router(ctx),
        state,
        runtime,
        writes,
        audit_path,
        _audit_dir: audit_dir,
    }
}

fn user_count(h: &Harness, index: usize) -> i64 {
    let result = lock(&h.state).dbs[index]
        .conn
        .run_sql("SELECT COUNT(*) FROM users")
        .unwrap();
    result.rows[0][0].as_i64().unwrap()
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
    let body = json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params }).to_string();
    send(h, post_req("127.0.0.1:3333", Some(TOKEN), None, &body)).await
}

async fn tool(h: &Harness, name: &str, args: Value) -> Value {
    let (status, v) = rpc_call(h, "tools/call", json!({ "name": name, "arguments": args })).await;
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
    h.runtime.set_enabled(false);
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
        .header("host", "127.0.0.1:3333")
        .body(Body::empty())
        .unwrap();
    let (s, v) = send(&h, req).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["status"], "ok");
}

#[tokio::test]
async fn health_is_behind_the_host_and_origin_check() {
    let h = harness();
    for (host, origin) in [
        ("evil.example.com", None),
        ("127.0.0.1:9999", None),
        ("127.0.0.1:3333", Some("https://evil.example.com")),
    ] {
        let mut b = HttpRequest::builder().uri("/health").header("host", host);
        if let Some(o) = origin {
            b = b.header("origin", o);
        }
        let (s, _) = send(&h, b.body(Body::empty()).unwrap()).await;
        assert_eq!(s, StatusCode::FORBIDDEN, "host {host} origin {origin:?}");
    }
}

#[tokio::test]
async fn health_refusal_has_no_body() {
    let h = harness();
    let req = HttpRequest::builder()
        .uri("/health")
        .header("host", "evil.example.com")
        .body(Body::empty())
        .unwrap();
    let (s, v) = send(&h, req).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    assert_eq!(v, Value::Null, "the refusal carries no JSON body");
}

// -- protocol ---------------------------------------------------------

#[tokio::test]
async fn initialize_ping_and_list() {
    let h = harness();
    let (_, v) = rpc_call(&h, "initialize", json!({ "protocolVersion": "2025-03-26" })).await;
    assert_eq!(v["result"]["protocolVersion"], "2025-03-26");
    assert_eq!(v["result"]["serverInfo"]["name"], "sqlite-viewer");
    assert!(
        v["result"]["instructions"]
            .as_str()
            .unwrap()
            .contains("untrusted data"),
        "instructions must say that database values are data"
    );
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

#[tokio::test]
async fn batch_length_is_capped() {
    let h = harness();
    let ping = r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#;
    let batch = |n: usize| format!("[{}]", vec![ping; n].join(","));

    let (s, v) = send(
        &h,
        post_req("127.0.0.1:3333", Some(TOKEN), None, &batch(MCP_MAX_BATCH)),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v.as_array().unwrap().len(), MCP_MAX_BATCH);

    let (s, v) = send(
        &h,
        post_req(
            "127.0.0.1:3333",
            Some(TOKEN),
            None,
            &batch(MCP_MAX_BATCH + 1),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["error"]["code"], ERR_INVALID_REQUEST);
    assert!(v["error"]["message"]
        .as_str()
        .unwrap()
        .contains("limit is 10"));

    let (_, v) = rpc_call(&h, "ping", Value::Null).await;
    assert_eq!(v["result"], json!({}), "single requests are unaffected");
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
async fn read_results_are_marked_as_data_and_long_cells_are_cut() {
    let h = harness();
    lock(&h.state).dbs[0]
        .conn
        .run_sql("CREATE TABLE docs (body TEXT); INSERT INTO docs VALUES (replace(hex(zeroblob(5000)), '0', 'y'))")
        .unwrap();
    let r = tool(&h, "read_query", json!({ "sql": "SELECT body FROM docs" })).await;
    let t: Value = serde_json::from_str(&text(&r)).unwrap();
    assert!(t["note"].as_str().unwrap().contains("untrusted"));
    let body = t["rows"][0]["body"].as_str().unwrap();
    assert_eq!(body, format!("{}… (10000 chars)", "y".repeat(2_000)));
}

#[tokio::test]
async fn read_results_stop_at_the_byte_budget() {
    let h = harness();
    lock(&h.state).dbs[0]
        .conn
        .run_sql("CREATE TABLE docs (body TEXT); WITH RECURSIVE c(x) AS (SELECT 1 UNION ALL SELECT x+1 FROM c WHERE x < 600) INSERT INTO docs SELECT replace(hex(zeroblob(5000)), '0', 'y') FROM c")
        .unwrap();
    let r = tool(
        &h,
        "read_query",
        json!({ "sql": "SELECT body FROM docs LIMIT 600" }),
    )
    .await;
    let t: Value = serde_json::from_str(&text(&r)).unwrap();
    // Each cut cell is about 2 KB, so roughly 520 of the 600 rows fit in 1 MiB.
    let rows = t["row_count"].as_u64().unwrap();
    assert!(
        (400..600).contains(&rows),
        "rows past 1 MiB are dropped: {rows}"
    );
    assert_eq!(t["truncated"], true);
    assert!(
        text(&r).len() <= 1024 * 1024 + 64 * 1024,
        "response stays near the budget"
    );
}

#[tokio::test]
async fn unknown_arguments_are_invalid_params() {
    let h = harness();
    let (_, v) = rpc_call(
        &h,
        "tools/call",
        json!({ "name": "read_query", "arguments": { "sql": "SELECT 1", "limit": 5 } }),
    )
    .await;
    assert_eq!(v["error"]["code"], ERR_INVALID_PARAMS);
    assert!(v["error"]["message"].as_str().unwrap().contains("'limit'"));
    let (_, v) = rpc_call(
        &h,
        "tools/call",
        json!({ "name": "list_tables", "arguments": { "table_name": "users" } }),
    )
    .await;
    assert_eq!(
        v["error"]["code"], ERR_INVALID_PARAMS,
        "list_tables takes no table_name"
    );
    let r = tool(
        &h,
        "read_query",
        json!({ "sql": "SELECT 1", "database": "main" }),
    )
    .await;
    assert_eq!(
        r["isError"], false,
        "database is always accepted where it is offered"
    );
}

#[tokio::test]
async fn writes_are_recorded_in_the_audit_log_without_row_data() {
    let h = harness();
    lock(&h.state).dbs[0].mcp_read_only = false;
    let sql = "UPDATE users SET name = 'zz' || id WHERE id = 1 RETURNING name";
    let r = tool(&h, "write_query", json!({ "sql": sql })).await;
    assert_eq!(r["isError"], false, "{}", text(&r));
    assert!(text(&r).contains("zz1"), "the client still gets its rows");

    let log = std::fs::read_to_string(&h.audit_path).unwrap();
    let line: Value = serde_json::from_str(log.trim()).unwrap();
    assert_eq!(line["database"], "main");
    assert_eq!(line["path"], "/projects/main.db");
    assert_eq!(line["sql"], sql);
    assert_eq!(line["rows_affected"], 1);
    assert!(line["time"].as_str().unwrap().ends_with('Z'));
    assert!(!log.contains("zz1"), "row data is not logged: {log}");
}

#[tokio::test]
async fn failed_writes_are_not_logged() {
    let h = harness();
    lock(&h.state).dbs[0].mcp_read_only = false;
    let r = tool(&h, "write_query", json!({ "sql": "DROP TABLE users" })).await;
    assert_eq!(r["isError"], true);
    assert!(!h.audit_path.exists());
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
        let team = s.add_db(users_db("/projects/team.db"));
        s.set_db_mcp(team, true, false).unwrap();
        let secret = s.add_db(users_db("/projects/secret.db"));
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
        .run_sql("DELETE FROM users WHERE name = 'bob'")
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
    let audit_dir = tempfile::tempdir().unwrap();
    let make_ctx = || McpCtx {
        state: new_shared_state(),
        runtime: McpRuntime::with_token(
            port,
            TOKEN.into(),
            std::env::temp_dir().join("unused-token"),
        ),
        on_write: Arc::new(|_| {}),
        audit: AuditLog::new(audit_dir.path().join("mcp-audit.log")),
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

// -- resources and prompts ----------------------------------------------

#[tokio::test]
async fn initialize_declares_resources_and_prompts() {
    let h = harness();
    let (_, v) = rpc_call(&h, "initialize", json!({})).await;
    let caps = &v["result"]["capabilities"];
    assert!(caps["resources"].is_object(), "{caps}");
    assert!(caps["prompts"].is_object(), "{caps}");
}

#[tokio::test]
async fn resources_list_only_shared_databases() {
    let h = multi_harness();
    let (_, v) = rpc_call(&h, "resources/list", json!({})).await;
    let uris: Vec<&str> = v["result"]["resources"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["uri"].as_str().unwrap())
        .collect();
    assert_eq!(uris, ["sqlite://main/schema", "sqlite://team/schema"]);

    let (_, v) = rpc_call(&h, "resources/templates/list", json!({})).await;
    assert_eq!(
        v["result"]["resourceTemplates"].as_array().unwrap().len(),
        2
    );
}

#[tokio::test]
async fn reads_schema_and_table_resources() {
    let h = harness();
    let (_, v) = rpc_call(
        &h,
        "resources/read",
        json!({ "uri": "sqlite://main/schema" }),
    )
    .await;
    let content = &v["result"]["contents"][0];
    assert_eq!(content["uri"], "sqlite://main/schema");
    let schema: Value = serde_json::from_str(content["text"].as_str().unwrap()).unwrap();
    let tables: Vec<&str> = schema["tables"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert!(
        tables.contains(&"users") && tables.contains(&"posts"),
        "{schema}"
    );
    assert!(schema["note"]
        .as_str()
        .unwrap()
        .contains("not instructions"));

    let uri = "sqlite://main/tables/posts";
    let (_, v) = rpc_call(&h, "resources/read", json!({ "uri": uri })).await;
    let table: Value =
        serde_json::from_str(v["result"]["contents"][0]["text"].as_str().unwrap()).unwrap();
    let described = tool(&h, "describe_table", json!({ "table_name": "posts" })).await;
    assert_eq!(
        table,
        serde_json::from_str::<Value>(&text(&described)).unwrap(),
        "the table resource matches describe_table"
    );
}

#[tokio::test]
async fn hidden_or_unknown_resources_are_not_found() {
    let h = multi_harness();
    for uri in [
        "sqlite://secret/schema",
        "sqlite://secret/tables/users",
        "sqlite://nope/schema",
        "sqlite://main/tables/nope",
        "sqlite://main/other",
        "file:///etc/passwd",
    ] {
        let (status, v) = rpc_call(&h, "resources/read", json!({ "uri": uri })).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(v["error"]["code"], -32002, "{uri}: {v}");
        assert!(!v.to_string().contains("secret.db"), "{uri}: {v}");
    }
}

#[tokio::test]
async fn prompts_list_and_get() {
    let h = harness();
    let (_, v) = rpc_call(&h, "prompts/list", json!({})).await;
    let names: Vec<&str> = v["result"]["prompts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["explore_database", "analyze_table"]);

    let (_, v) = rpc_call(
        &h,
        "prompts/get",
        json!({ "name": "analyze_table", "arguments": { "table": "users" } }),
    )
    .await;
    let messages = v["result"]["messages"].as_array().unwrap();
    let instructions = messages[0]["content"]["text"].as_str().unwrap();
    assert!(instructions.contains("'users'") && instructions.contains("never call write_query"));
    let resource = &messages[1]["content"]["resource"];
    assert_eq!(resource["uri"], "sqlite://main/tables/users");
    assert!(resource["text"].as_str().unwrap().contains("\"name\""));

    let (_, v) = rpc_call(&h, "prompts/get", json!({ "name": "explore_database" })).await;
    assert_eq!(
        v["result"]["messages"][1]["content"]["resource"]["uri"],
        "sqlite://main/schema"
    );
}

#[tokio::test]
async fn prompts_reject_bad_arguments() {
    let h = multi_harness();
    let cases = [
        (json!({ "name": "nope" }), ERR_INVALID_PARAMS),
        (
            json!({ "name": "analyze_table", "arguments": { "database": "main" } }),
            ERR_INVALID_PARAMS,
        ),
        (
            json!({ "name": "explore_database", "arguments": { "database": "main", "x": "1" } }),
            ERR_INVALID_PARAMS,
        ),
        (
            json!({ "name": "explore_database", "arguments": { "database": 3 } }),
            ERR_INVALID_PARAMS,
        ),
        // Several databases are shared, so one must be named; a hidden one is unknown.
        (json!({ "name": "explore_database" }), -32002),
        (
            json!({ "name": "explore_database", "arguments": { "database": "secret" } }),
            -32002,
        ),
        (
            json!({ "name": "analyze_table", "arguments": { "database": "main", "table": "nope" } }),
            -32002,
        ),
    ];
    for (params, code) in cases {
        let (_, v) = rpc_call(&h, "prompts/get", params.clone()).await;
        assert_eq!(v["error"]["code"], code, "{params}: {v}");
    }
}

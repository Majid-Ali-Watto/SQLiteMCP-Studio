//! Embedded MCP server: JSON-RPC 2.0 over Streamable HTTP (`POST /mcp`).
//!
//! - `auth`: Host / Origin, bearer-token and master-switch middleware
//! - `rpc`: JSON-RPC envelope, batching, protocol methods
//! - `tools`: the tool registry; one entry per tool
//! - `resources`: schema resources (`sqlite://{database}/schema`, `.../tables/{table}`)
//! - `prompts`: user-started workflows (`explore_database`, `analyze_table`)
//! - `audit`: the append-only log of MCP writes
//! - `runtime`: port, token and bind status

mod audit;
mod auth;
mod prompts;
mod resources;
mod rpc;
mod runtime;
#[cfg(test)]
mod tests;
mod tools;

pub use audit::{AuditLog, MAX_LOG_BYTES};
pub use runtime::{McpRuntime, McpStatus};

use crate::state::SharedState;
use axum::extract::DefaultBodyLimit;
use axum::middleware;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Serialize;
use serde_json::json;
use std::sync::Arc;

const MAX_BODY_BYTES: usize = 1024 * 1024;

/// Reported to the app after a successful `write_query`.
#[derive(Debug, Clone, Serialize)]
pub struct McpWrite {
    pub database: String,
    pub sql: String,
    pub rows_affected: usize,
}

/// Everything a request handler needs. Cheap to clone.
#[derive(Clone)]
pub struct McpCtx {
    pub state: SharedState,
    pub runtime: McpRuntime,
    pub on_write: Arc<dyn Fn(McpWrite) + Send + Sync>,
    /// Where successful MCP writes are recorded.
    pub audit: AuditLog,
}

pub fn build_router(ctx: McpCtx) -> Router {
    // /mcp: Host/Origin, then the token and master switch, then the body limit.
    let protected = Router::new()
        .route("/mcp", post(rpc::handle))
        .layer(DefaultBodyLimit::max(MAX_BODY_BYTES))
        .layer(middleware::from_fn_with_state(ctx.clone(), auth::authorize))
        .layer(middleware::from_fn_with_state(
            ctx.clone(),
            auth::host_origin,
        ));
    // /health: no token (it reveals nothing), but still Host/Origin checked.
    let health = Router::new()
        .route("/health", get(|| async { Json(json!({ "status": "ok" })) }))
        .layer(middleware::from_fn_with_state(
            ctx.clone(),
            auth::host_origin,
        ));
    health.merge(protected).with_state(ctx)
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

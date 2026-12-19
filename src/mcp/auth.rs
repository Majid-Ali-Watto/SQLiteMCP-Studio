//! Request gates. `host_origin` runs on every route: Host and Origin must be loopback (DNS
//! rebinding, CSRF). `authorize` runs on `/mcp` only: the bearer token must match (constant
//! time) and the server must be switched on. See docs/SECURITY.md.

use super::rpc::{error_body, ERR_DISABLED};
use super::McpCtx;
use axum::extract::{Request, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::Value;
use subtle::ConstantTimeEq;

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

pub(super) async fn host_origin(State(ctx): State<McpCtx>, req: Request, next: Next) -> Response {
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
    next.run(req).await
}

pub(super) async fn authorize(State(ctx): State<McpCtx>, req: Request, next: Next) -> Response {
    let headers = req.headers();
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

    if !ctx.runtime.is_enabled() {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(error_body(
                Value::Null,
                ERR_DISABLED,
                "MCP server is disabled in SQLiteMCP Studio",
            )),
        )
            .into_response();
    }

    next.run(req).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_and_origin_helpers() {
        assert!(host_is_loopback("LOCALHOST:3333", 3333));
        assert!(!host_is_loopback("localhost:3334", 3333));
        assert!(origin_is_loopback("http://[::1]:5173"));
        assert!(!origin_is_loopback("http://127.0.0.1.evil.com"));
        assert!(!origin_is_loopback("ftp://localhost"));
    }
}

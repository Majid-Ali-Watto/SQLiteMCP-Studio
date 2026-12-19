//! Limits that apply to every engine, so the UI and MCP clients see the same caps everywhere.

use std::time::Duration;

/// Row cap for the UI SQL editor.
pub const UI_MAX_ROWS: usize = 5_000;
/// Rows returned by an MCP `read_query` that has no `LIMIT`.
pub const MCP_DEFAULT_ROWS: usize = 200;
/// Hard cap for MCP queries, even with an explicit `LIMIT`.
pub const MCP_MAX_ROWS: usize = 1_000;
/// Time budget for one MCP query.
pub const MCP_TIMEOUT: Duration = Duration::from_secs(10);
/// Characters kept from a TEXT cell in an MCP result; longer text is cut with a marker.
pub const MCP_MAX_CELL_CHARS: usize = 2_000;
/// Bytes of row data in one MCP result. Rows that would exceed it are dropped and the result
/// is marked truncated.
pub const MCP_MAX_RESULT_BYTES: usize = 1024 * 1024;
/// SQLite's string and blob size limit while an MCP statement runs (the engine default is
/// 1 GB). Stops `zeroblob`, `printf` and friends from building giant values.
pub const MCP_MAX_VALUE_BYTES: i32 = 16 * 1024 * 1024;
/// Requests allowed in one JSON-RPC batch.
pub const MCP_MAX_BATCH: usize = 10;
/// Largest page the data browser may request.
pub const MAX_PAGE_SIZE: usize = 10_000;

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
/// Largest page the data browser may request.
pub const MAX_PAGE_SIZE: usize = 10_000;

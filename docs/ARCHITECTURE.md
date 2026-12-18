# Architecture

## Overview

```
┌──────────────────────── Tauri process ────────────────────────┐
│                                                                │
│  React UI (webview)  ──invoke──▶  Tauri commands ─┐            │
│        ▲                                          ▼            │
│        │ "db-updated" event            Arc<Mutex<AppState>>    │
│        │                                          ▲            │
│  app_handle.emit  ◀────────────  axum MCP server ─┘            │
│                                   127.0.0.1:3333/mcp           │
└────────────────────────────────────────────────▲───────────────┘
                                                 │ HTTP + bearer token
                                   Claude Code / Cursor / Claude Desktop (via mcp-remote)
```

The UI is rendered in Tauri's native webview (WebKitGTK / WebView2 / WKWebView). It is a desktop app, not a web app. The HTTP server exists only so external AI processes can reach the app.

## Shared state

```rust
pub struct OpenDb {
    pub id: u32,
    pub alias: String,        // unique name MCP clients use ("app", "app-2", ...)
    pub path: String,
    pub conn: rusqlite::Connection,
    pub mcp_exposed: bool,    // visible to MCP clients at all (remembered per path)
    pub mcp_read_only: bool,  // starts true; never remembered
}
pub struct AppState {
    pub dbs: Vec<OpenDb>,     // every open database
    pub mcp_enabled: bool,    // master switch for the whole server, default true
    /* private: next_id, AccessStore */
}
pub type SharedState = Arc<std::sync::Mutex<AppState>>;
```

- Created once in Tauri's `setup()`, registered with `app.manage(shared.clone())`, and cloned into the axum server task. Both sides operate on the same live connections.
- `rusqlite::Connection` is `Send` but not `Sync`; the `Mutex` provides exclusive access. Installing the authorizer needs `&mut Connection`, which the lock provides.
- The lock is never held across an `.await`. MCP handlers do DB work inside `spawn_blocking`.
- Any number of databases can be open. Opening a file that is already open returns the existing entry; closing drops (and closes) its connection.
- **MCP access is per database, with the server master switch on top.** A call reaches a database only if the server is enabled *and* that database is exposed. Hidden databases are not listed and answer "Unknown database" (they are never revealed). Read-Write is per database.
- `SettingsStore` (`db-access.json` in the app data dir) remembers which databases were open, in order, and reopens them at startup (files that no longer exist are dropped), plus the exposure per file path so an opt-out survives restarts. Read-Write is never stored. The first-version file format (a bare `{path: exposed}` map) is still read. New files default to exposed + read-only (`DEFAULT_EXPOSED`, `DEFAULT_READ_ONLY` in `state.rs`).
- The MCP server stays bound while "disabled"; each request checks `mcp_enabled` and returns `503` if off.

## Backend modules (`src-tauri/src/`)

| File | Responsibility |
|---|---|
| `lib.rs` | `run()`: plugins, `setup()` (create state, load the access store, open CLI-argument databases, load/generate token, spawn axum), register commands |
| `state.rs` | `AppState`/`OpenDb` (multi-database registry and MCP resolution), `AccessStore`, `McpRuntime` (port, token file, bind status) |
| `db.rs` | All SQLite logic: open, schema, paginated table data, run SQL, value conversion, identifier validation, read-only/write guards |
| `commands.rs` | `#[tauri::command]` wrappers: lock state, call `db.rs`, map errors |
| `mcp.rs` | axum router, auth/Origin middleware, JSON-RPC dispatch, tool implementations (calling `db.rs`) |
| `background.rs` | Keeps the process (and MCP server) alive without a window: hide-on-close, tray menu (Show / Start at login / Quit), `--hidden` start |
| `error.rs` | `AppError` (thiserror), `Serialize` as string |

### Tauri commands

| Command | Returns |
|---|---|
| `open_database(path)` | `{ id, alias, file_name, file_size, sqlite_version, path, mcp_exposed, mcp_read_only }` (existing entry if already open) |
| `close_database(db_id)` | nothing |
| `list_databases()` | all open databases, same shape (used on startup/reload and for CLI-opened files) |
| `get_schema(db_id)` | tables/views/indexes; per table `table_info` columns and `foreign_key_list` |
| `get_table_data(db_id, table, limit, offset, order_by?, order_dir?, search?)` | `{ columns, rows, total_rows }`; with `search`, only rows where any column contains the text, and `total_rows` counts those |
| `update_cell(db_id, table, key[], column, value?)` | nothing; sets one cell of a table row found by its primary key (`value` null = NULL) |
| `export_table(db_id, table, path, format)` | rows written; streams the whole table/view to a `.csv` / `.json` file |
| `export_rows(columns, rows, path, format)` | rows written; writes rows the UI already holds (SQL results) |
| `run_sql_query(db_id, sql)` | `{ columns, rows, rows_affected, execution_time_ms, truncated }` |
| `update_mcp_settings(enabled)` | master switch for the whole MCP server |
| `set_database_mcp(db_id, exposed, read_only)` | the updated database entry; persists `exposed` for that path |
| `get_mcp_info()` | `{ enabled, running, port, url, token, error? }` for the status bar and config snippet |
| `regenerate_mcp_token()` | the new token |

`run_sql_query` classifies a statement with `Statement::column_count() > 0` (SELECT, PRAGMA, EXPLAIN, `... RETURNING`) versus not (INSERT/UPDATE/DELETE/CREATE/DROP, reported via `rows_affected`). Rows are capped at 5,000; `truncated = true` if more existed.

### Value conversion

| `ValueRef` | JSON |
|---|---|
| `Null` | `null` |
| `Integer` | number (string if `abs > 2^53`) |
| `Real` | number (`null` if NaN/Inf) |
| `Text` | string (lossy UTF-8) |
| `Blob` | `"<BLOB: N bytes>"` |

## Data flow examples

**Browse a table:** click table → `get_table_data` (validates name and `order_by` against schema, quotes identifiers, runs `COUNT(*)` and `SELECT ... LIMIT ? OFFSET ?`; a search adds `CAST(col AS TEXT) LIKE ? ESCAPE '\'` for every column, with `%`, `_` and `\` in the text taken literally) → grid renders only visible rows.

**AI writes a row:** client `tools/call write_query {database, sql}` → auth + Host/Origin check → server enabled → the named database is resolved among *exposed* ones → its own `mcp_read_only` is checked → authorizer allows only INSERT/UPDATE/DELETE → executes → `db-updated` and `mcp-write` events (the latter carries the database name) → UI refetches the active database and shows a toast.

## Frontend (`src/`)

```
src/
  main.tsx, App.tsx
  lib/api.ts          typed wrappers around invoke(); the only place invoke is called
  lib/types.ts        shared TS types mirroring Rust structs
  hooks/              useToasts, useDragResize
  components/
    Toolbar.tsx           open button (multi-select), active path, refresh, drag-and-drop zone
    DatabaseList.tsx      open databases with their MCP access icon; switch / close
    SchemaExplorer.tsx    collapsible Tables/Views tree for the active database, PK badges
    DataBrowser.tsx       grid + pagination + sort
    DataGrid.tsx          TanStack Table + react-virtual (shared by browser and SQL results)
    CellInspector.tsx     right drawer; pretty-prints JSON, shows raw text
    SqlEditor.tsx         CodeMirror, Ctrl/Cmd+Enter, time badge, error banner (one instance per open database)
    StatusBar.tsx         row count, SQLite version
    McpControls.tsx       server ON/OFF, active database's Shared/Hidden + Read-Only/Read-Write switches, Copy MCP Config
```

- Sorting is server-side (changes `ORDER BY`), pagination is `LIMIT/OFFSET`.
- The SQL editor's result grid uses the same `DataGrid`.
- Drag-and-drop uses Tauri's window drag-drop event (gives real file paths; the HTML5 drop event does not).
- Layout: toolbar (top), sidebar (left, resizable), workspace (center, with inspector drawer on the right), status bar (bottom).

## Configuration

| Item | Default | Notes |
|---|---|---|
| MCP port | `3333` | override with `SQLITEMCP_PORT`; if bind fails the status bar shows "MCP: ERROR (port in use)" |
| Bind address | `127.0.0.1` | not configurable |
| Token | random 32 bytes, hex | stored in the app data dir (`mcp-token`, mode 600) |
| MCP server `enabled` | `true` | reset on every launch |
| Per database: exposed / read-only | `true` / `true` | exposed is remembered per file path (`db-access.json`); read-only resets every launch. The open list is remembered too |
| Background | on | closing the window hides it; the app keeps running in the tray and the MCP server stays up. Quit from the tray menu. A second launch shows the running window (single-instance) |
| Start at login | off | tray menu toggle; the login entry runs the app with `--hidden` (no window) |
| CLI arguments | none | `sqlitemcp-studio a.db b.db` opens those files at startup; `--hidden` starts without showing the window |

## Key decisions

1. Streamable HTTP only (`/mcp`); legacy SSE is deprecated and adds a second code path.
2. SQLite enforces read-only (`readonly()` + authorizer), not string checks.
3. Single shared connection for v1. Long-running queries block the other side; accepted trade-off, revisit if it hurts (see roadmap).
4. Read-Write is session-only so a restart always returns to the safe default.
5. MCP access is decided per database, not globally: projects differ in sensitivity. One MCP server serves all shared databases; clients pick one with the `database` argument.
6. Hidden databases are indistinguishable from nonexistent ones to MCP clients.

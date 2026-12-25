# Architecture

## Overview

```
┌───────────────────────────── one process ──────────────────────────────┐
│                                                                         │
│  egui window (ui/)  ──Backend jobs──▶  Arc<Mutex<AppState>>  ◀──┐       │
│        ▲                                (state/, domain/,       │       │
│        │ UiEvent::McpWrite               drivers/)              │       │
│        └──── Shell::notify ◀──────────── axum MCP server (mcp/) ┘       │
│                                          127.0.0.1:3333/mcp             │
│  shell/: tray (D-Bus), single instance, window lifecycle, autostart     │
└────────────────────────────────────────────────────────▲────────────────┘
                                                         │ HTTP + bearer token
                                   Claude Code / Cursor / Claude Desktop (via mcp-remote)
```

The UI is a native window drawn with egui on OpenGL: no webview, no JavaScript engine, no helper processes. The HTTP server exists only so external AI processes can reach the app.

## Shared state

```rust
pub struct OpenDb {
    pub id: u32,
    pub alias: String,           // unique name MCP clients use ("app", "app-2", ...)
    pub conn: Box<dyn Database>, // any engine; location() is the file path
    pub mcp_exposed: bool,       // visible to MCP clients at all (remembered per location)
    pub mcp_read_only: bool,     // starts true; never remembered
}
pub struct AppState {
    pub dbs: Vec<OpenDb>,        // every open database
    /* private: next_id, SettingsStore */
}
pub type SharedState = Arc<std::sync::Mutex<AppState>>;
```

- Created once in `shell::run` and cloned into the UI's `Backend` and the axum server task. Both sides operate on the same live connections.
- `Database` is `Send` but not `Sync`; the `Mutex` provides exclusive access, and every query method takes `&mut self` (most client libraries need it; SQLite's authorizer does).
- The lock is never held across an `.await`. MCP handlers do DB work inside `spawn_blocking`; the UI does all DB work on blocking worker threads too (`ui/backend.rs` returns a `Job` polled each frame), so a slow query never freezes the window.
- Any number of databases can be open. Opening a file that is already open returns the existing entry; closing drops (and closes) its connection.
- **MCP access is per database, with the server master switch on top.** A call reaches a database only if the server is enabled *and* that database is exposed. Hidden databases are not listed and answer "Unknown database" (they are never revealed). Read-Write is per database.
- `SettingsStore` (`db-access.json` in the app data dir) remembers which databases were open, in order, and reopens them at startup (files that no longer exist are dropped), plus the exposure per file path so an opt-out survives restarts. Read-Write is never stored. The first-version file format (a bare `{path: exposed}` map) is still read. New files default to exposed + read-only (`DEFAULT_EXPOSED`, `DEFAULT_READ_ONLY` in `state/mod.rs`).
- The MCP master switch lives in `McpRuntime` (an atomic, readable without the state lock). The server stays bound while "disabled"; each request checks it and returns `503` if off.

## Modules (`src/`)

Layered from the outside in; a layer only calls the ones below it.

```
main.rs / lib.rs       binary entry; module list, re-exports shell::run
shell/                 the desktop process
                       mod.rs: startup, tokio runtime (2 workers), MCP task, window loop, Shell handle
                       startup.rs: port from env, reopen remembered databases, CLI args, --hidden
                       tray.rs: StatusNotifierItem tray over D-Bus (Show / Start at login / Quit), Linux
                       single_instance.rs: Unix socket in $XDG_RUNTIME_DIR; a second launch shows the window
                       autostart.rs: ~/.config/autostart entry (Linux)   paths.rs: app data dir   icon.rs
ui/                    the window (people's front door)
                       mod.rs: Context, run_window (eframe), theme      app.rs: root, routes events
                       backend.rs: the only door to state/MCP runtime (background Jobs, file dialogs)
                       workspace.rs: open dbs, active db, schemas, selection (no drawing)
                       sidebar.rs  data_browser.rs  sql_editor.rs (+ sql_syntax.rs)  status_bar.rs
                       grid.rs (virtualized, right-click menu)  inspector.rs  exporter.rs  row_form.rs (Add row)
                       widgets.rs (toasts, Confirm, Prompt, ...)  format.rs
                       prefs.rs: ui-prefs.json (+ one-time import of the old webview prefs)
                       tests.rs: the real App driven headlessly against a temp-file database
mcp/                   axum MCP server (AI front door; thin)
                       mod.rs: router, serve, McpCtx      auth.rs: Host/Origin (all routes), token + master switch (/mcp)
                       rpc.rs: JSON-RPC envelope           tools.rs: tool registry + handlers
                       resources.rs: schema resources (sqlite://{db}/schema, /tables/{t})   prompts.rs: user-started prompts
                       audit.rs: append-only log of MCP writes (mcp-audit.log, rotated at 5 MiB)
                       runtime.rs: port, token file, bind status, master switch    tests.rs: router end to end
state/                 mod.rs: AppState / OpenDb registry, resolve_mcp_db
                       settings.rs: db-access.json (open list, exposure per location)
export.rs              CSV / JSON writers; export_table / export_query for any Database
domain/                engine-independent: model.rs (Schema, TableData, QueryResult, ...),
                       database.rs (the Database trait, Access, GuardOpts), limits.rs, value.rs (JSON rules)
drivers/               mod.rs: open(location) / create(location) pick the engine
  sqlite/              mod.rs: SqliteDatabase implements Database
                       open.rs (open safely, 1 MiB page cache, file info)  schema.rs (catalog, quote_ident)
                       browse.rs (pages, search, scan)   edit.rs (cell edit, insert row, delete row)
                       manage.rs (rename/empty/drop, SQL templates, integrity check, optimize, vacuum)
                       query.rs (editor SQL, value conversion)  guard.rs (MCP authorizer policy)
error.rs               AppError (thiserror)
```

`ui` and `mcp` depend on `domain` and `state` only, never on a driver. All SQL lives in `drivers/<engine>/`.

## Extending

**Another database engine** (e.g. PostgreSQL):
1. Add `drivers/<engine>/` with a type implementing `domain::Database`. Read the trait's contract: names validated against the engine's catalog and quoted, values bound, `run_guarded` enforced by the engine itself (read-only transaction / permissions / statement timeout), values converted with `domain::value`.
2. Route to it in `drivers::open` (by URI scheme or file type).
3. Return its name in `DbInfo.engine`. MCP tools, export and the UI need no change.
4. Add its threat notes to `docs/SECURITY.md`.

**An MCP tool:** add one `Tool` entry and its handler in `mcp/tools.rs`; reach databases only through `AppState::resolve_mcp_db`; document it in `docs/MCP.md`.

**An MCP resource or prompt:** a `Target` variant (URI, parsing, `content`) in `mcp/resources.rs`, or a `Prompt` entry and its text in `mcp/prompts.rs`. The same rule applies: databases only through `resolve_mcp_db` (done by `content`), and an unknown or hidden one is "not found". Prompts keep the work read-only and embed the resource they are about. Document it in `docs/MCP.md`.

**A context-menu action:** add a variant to the panel's event enum (`SidebarEvent`, `GridEvent`), draw the entry in that panel's menu function, and handle the event where its state lives (`app.rs` for confirmations and cross-panel actions). Schema changes and upkeep go through `Workspace::run_task`, which toasts the result and reloads the database. Destructive actions ask first with `Confirm`.

**A UI feature:** a method on `ui/backend.rs` that runs the work as a `Job` (database work goes through the `Database` trait), state and logic in the panel's struct (or `workspace.rs` when it concerns the open databases), drawing in the panel's `show`. Panels do not call each other; `app.rs` composes them and routes their events.

### UI ↔ backend

The window never blocks on the database. `Backend` methods (`open_database`, `create_database`, `schema`, `table_data`, `run_sql`, `update_cell`, `insert_row`, `delete_row`, `snippet`, `rename_table`, `empty_table`, `drop_object`, `maintain`, `export_table`, `export_query`, `export_rows`, `set_database_mcp`, `reveal`, file dialogs) run on a worker thread and return a `Job`; the panel polls it each frame and the worker wakes the window when it finishes. `mcp_info`, `set_mcp_enabled` and `regenerate_mcp_token` touch only `McpRuntime` (no state lock).

`run_sql` classifies a statement with `Statement::column_count() > 0` (SELECT, PRAGMA, EXPLAIN, `... RETURNING`) versus not (INSERT/UPDATE/DELETE/CREATE/DROP, reported via `rows_affected`). Rows are capped at 5,000; `truncated = true` if more existed.

### Value conversion

| `ValueRef` | JSON |
|---|---|
| `Null` | `null` |
| `Integer` | number (string if `abs > 2^53`) |
| `Real` | number (`null` if NaN/Inf) |
| `Text` | string (lossy UTF-8); in MCP results cut to 2,000 characters with a `… (M chars)` marker |
| `Blob` | `"<BLOB: N bytes>"` |

## Data flow examples

**Browse a table:** click table → `Backend::table_data` → `Database::table_data` (validates name and `order_by` against schema, quotes identifiers, runs `COUNT(*)` and `SELECT ... LIMIT ? OFFSET ?`; a search adds `CAST(col AS TEXT) LIKE ? ESCAPE '\'` for every column, with `%`, `_` and `\` in the text taken literally) → grid renders only visible rows.

**AI writes a row:** client `tools/call write_query {database, sql}` → auth + Host/Origin check → server enabled → the named database is resolved among *exposed* ones → its own `mcp_read_only` is checked → authorizer allows only INSERT/UPDATE/DELETE → executes → `on_write` → `Shell::notify(UiEvent::McpWrite)` (the toast is dropped if no window is open; the write is always in the audit log) → the window shows a toast and, after 150 ms of quiet, reloads the active database.

## Window and memory

- The window exists only while it is open. `shell::run` owns the main thread: it opens the window with `eframe::run_native` (`run_and_return`), and when the window closes it drops the UI (fonts, textures, widget state), calls `malloc_trim` so freed memory goes back to the OS, and waits for "show" from the tray or a second launch. On Linux the process keeps serving MCP from the tray; elsewhere closing the window quits.
- A window failure (missing display libraries, a GPU driver error, even a panic) is caught: the process keeps serving MCP.
- egui only repaints on input or when asked (`request_repaint_after` for debounces, toasts, a starting server), so an idle window uses no CPU.
- The OpenGL driver stays loaded after the first window closes unless the driver supports `EGL_KHR_display_reference` (glutin then terminates the display); it is reused by the next window, so this does not grow.
- The grid draws only visible rows and columns. Layout: toolbar (top), sidebar (left, resizable), tabs + workspace (center, inspector panel on the right), status bar (bottom). One SQL editor per open database, kept while it is open.
- UI preferences (page size, last database, tab, pane sizes, query history, saved queries) are in `ui-prefs.json` in the app data dir. On first start it imports what the webview version kept in WebKit localStorage.

## Configuration

| Item | Default | Notes |
|---|---|---|
| MCP port | `3333` | override with `SQLITEMCP_PORT`; if bind fails the status bar shows "MCP: ERROR (port in use)" |
| Bind address | `127.0.0.1` | not configurable |
| Token | random 32 bytes, hex | stored in the app data dir (`mcp-token`, mode 600) |
| MCP server `enabled` | `true` | reset on every launch |
| Per database: exposed / read-only | `true` / `true` | exposed is remembered per file path (`db-access.json`); read-only resets every launch. The open list is remembered too |
| Background | on (Linux) | closing the window destroys it; the app keeps running in the tray and the MCP server stays up. The tray or a second launch opens the window again; UI state reloads from the backend. Quit from the tray menu. A second launch shows the running window (single instance, socket in `$XDG_RUNTIME_DIR`). Without a tray (macOS, Windows) closing the window quits |
| SQLite page cache | 1 MiB per open database | `PRAGMA cache_size = -1024` (SQLite's default is 2 MiB) |
| Runtime threads | 2 async workers, up to 8 blocking | idle blocking threads exit after 5 s |
| Start at login | off | tray menu toggle; the login entry runs the app with `--hidden` (no window) |
| CLI arguments | none | `sqlitemcp-studio a.db b.db` opens those files at startup; `--hidden` starts without showing the window |

## Key decisions

1. Streamable HTTP only (`/mcp`); legacy SSE is deprecated and adds a second code path.
2. SQLite enforces read-only (`readonly()` + authorizer), not string checks.
3. Single shared connection for v1. Long-running queries block the other side; accepted trade-off, revisit if it hurts (see roadmap).
4. Read-Write is session-only so a restart always returns to the safe default.
5. MCP access is decided per database, not globally: projects differ in sensitivity. One MCP server serves all shared databases; clients pick one with the `database` argument.
6. Hidden databases are indistinguishable from nonexistent ones to MCP clients.

# Roadmap

Build order: backend first and testable without a UI, then the MCP server (verified with curl), then the frontend.

## Phase 0: Docs and scaffolding ✅ done
- README, CLAUDE.md, architecture/MCP/security docs.
- Scaffold Tauri v2 + Vite React-TS project; add Tailwind; configure `Cargo.toml` and `package.json`.
- **Done when:** `make dev` opens the app window.

## Phase 1: Core backend (`db.rs`, `state.rs`, `commands.rs`) ✅ done
- `AppState`, `open_database`, `get_schema`, `get_table_data`, `run_sql_query`, value conversion, identifier validation.
- Unit tests on a temp SQLite DB: all five value types, blob formatting, big integers, sort/pagination, injection attempts on `table`/`order_by`, the 5,000-row truncation flag, statement classification.
- **Done when:** `cargo test` and `cargo clippy -D warnings` pass.

## Phase 2: MCP server (`mcp.rs`) ✅ done
- axum on `127.0.0.1:3333`, token generation/storage, auth + Origin/Host middleware.
- JSON-RPC: `initialize`, `ping`, `tools/list`, `tools/call`; four tools; authorizer-based read/write guards; `db-updated` emit; `update_mcp_settings`, `get_mcp_info`, `regenerate_mcp_token`.
- Tests: auth failures, bad Origin/Host, read-only rejection of writes/PRAGMA/ATTACH/multi-statement, default `LIMIT 200`, disabled-server response.
- **Done when:** curl examples in [MCP.md](MCP.md) work, and Claude Code connects via `claude mcp add`.

## Phase 3: Frontend shell ✅ done
- Layout (toolbar, sidebar, workspace, status bar), `lib/api.ts`, types, dark theme.
- Open Database (dialog + drag-and-drop), file path, Refresh.
- Schema explorer with PK badges.
- **Done when:** open a DB, see the schema tree, click a table.

## Phase 4: Data browser and SQL editor ✅ done
- Virtualized `DataGrid`, server-side sort, pagination + page-size selector, cell inspector drawer.
- CodeMirror SQL editor, `Ctrl/Cmd+Enter`, time badge, error banner, truncated notice.
- **Done when:** a 1M-row table scrolls smoothly; SQL results render with the same grid.

## Phase 5: MCP controls and polish ✅ done
- Status bar: row count, SQLite version, `MCP: ON/OFF/ERROR`, Read-Only/Read-Write switch (confirm when enabling write), Copy MCP Config (Claude Code/Cursor and Claude Desktop variants), Regenerate token.
- `db-updated` listener refreshes schema and current view; toast/log entry for each MCP write.
- Error states: no DB open, port in use, invalid file.
- **Done when:** an AI write in Read-Write mode appears in the grid without manual refresh.

## Phase 5b: Multiple databases with per-database MCP access ✅ done
- Many databases open at once; database list in the sidebar, one SQL editor per database.
- MCP: `list_databases`, optional `database` argument on every tool, Hidden databases invisible, Read-Write per database; exposure remembered per path.

## Phase 5c: Tests, CI, Docker, license ✅ done
- 48 backend tests, 45 frontend tests (vitest + Testing Library), `scripts/e2e-smoke.sh`.
- GitHub Actions: frontend, backend (fmt, clippy, tests), macOS/Windows backend tests, headless e2e.
- `Dockerfile` + `docker-compose.yml` + `Makefile`: the whole project builds, tests and runs in Docker only (`make install`, `make dev`, ...), the window shown on the host screen. MIT `LICENSE`.

## Phase 6: Packaging and release (not started)
- App icons, `tauri build` bundles for Linux (deb/AppImage), macOS, Windows; CI build matrix.
- Manual test on at least Linux and one other OS.

## Phase 6b: Native UI ✅ done
- Tauri + React replaced by a native egui window in the same process as the MCP server: no webview or helper processes. Same features and texts; preferences and history imported from the webview version on first start.
- Window built only while open; `malloc_trim` after close; 1 MiB SQLite page cache; 2 async runtime workers.
- Measured on Linux (Intel Iris Xe, Wayland): tray only 10 MB RSS (was 438 MB, 60 MB after the Tauri tray fix), window open about 90 MB RSS / 32 MB private in one process (was about 400 MB plus three WebKit processes), after closing the window 84 MB / 28 MB (the GL driver stays loaded for the next window), 0% CPU when idle.
- `.deb` via cargo-deb, same package name and file layout as before.

## Phase 7: Beyond the MVP ✅ done
- Open databases are reopened at startup.
- Search across all columns of a table.
- Export a table or SQL result to CSV/JSON.
- Query history (last 50) and persisted preferences (page size, last active database, open tab, sidebar width, editor height), never the Read-Write flag.
- Inline cell editing (tables with a primary key) and saved named queries.

## Later
- Separate read connection (WAL) so long UI queries don't block MCP.
- Editing tables without a primary key (via `rowid`), multi-line/long text editing in the cell inspector, undo of the last edit.
- Saved queries per database.

## Acceptance checklist for v1
- [x] Every item in the original spec implemented; no `TODO`/placeholders.
- [x] `cargo clippy -D warnings` and `cargo test` (90 tests, including the UI driven headlessly) pass.
- [x] Threats in [SECURITY.md](SECURITY.md) covered by tests (auth, Host/Origin, read-only bypass attempts, injection, timeout, row caps).
- [x] Verified over real HTTP against the running app (curl): auth, Host/Origin rejection, all four tools, Read-Only denial, Read-Write write with toast and grid refresh, DDL blocked.
- [x] Headless e2e covers per-database access (a database hidden in an earlier session stays hidden).
- [ ] Verified with a real MCP client (Claude Code / Cursor) against the running app.
- [ ] CI green on macOS and Windows (only Linux was exercised locally).

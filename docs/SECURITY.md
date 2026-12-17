# Security model

The app exposes a database to other local processes over HTTP. Treat the MCP server as an attack surface.

## Threats and mitigations

| # | Threat | Mitigation |
|---|---|---|
| 1 | Malicious web page in the user's browser sends requests to `127.0.0.1:3333` (CSRF) | Bearer token required; browsers can't attach it cross-origin without a CORS preflight, which the server never approves. No CORS headers are sent. |
| 2 | DNS rebinding makes a hostile domain resolve to 127.0.0.1 | `Host` must be `127.0.0.1:<port>` or `localhost:<port>`; a present `Origin` must be loopback. Otherwise `403`. |
| 3 | Another local user/process on the machine calls the API | Bearer token (32 random bytes, hex), constant-time comparison. Token file in app data dir with mode `600`. Loopback bind only. |
| 4 | Token leaks (shared config, screenshot) | **Regenerate token** button invalidates it immediately. Token is never logged and never put in URLs. |
| 5 | AI (or prompt injection inside DB content) issues destructive SQL | Default Read-Only on every launch; Read-Write is session-only. `write_query` restricted to one INSERT/UPDATE/DELETE; no DDL, ATTACH, PRAGMA. UI shows a toast/log entry for each MCP write. |
| 6 | "Read-only" bypass via crafted SQL (CTE with writes, `PRAGMA`, `ATTACH`, multiple statements) | Enforced by SQLite: `Statement::readonly()` must be true **and** an authorizer denies everything except read ops during the call. Multiple statements rejected. Not based on the leading keyword. |
| 7 | SQL injection through `table` / `order_by` in `get_table_data` and `describe_table` | Names are checked against `sqlite_master` / `table_info` (exact match) and quoted as identifiers with `"` doubled. `order_dir` is matched to `ASC`/`DESC`. `limit`/`offset` and the search text are bound parameters (LIKE wildcards in the text are escaped). |
| 8 | Resource exhaustion (huge results, runaway query) | Hard row cap (5,000 UI, 200 default for MCP `read_query`, with a max); `sqlite3_progress_handler` interrupt after a 10 s budget for MCP calls; request body size limit on the HTTP server. |
| 10 | A sensitive project database is open next to others an AI client should see | Access is decided **per database**: Hidden databases are not listed and are rejected as `Unknown database` by every tool (the error never lists them). The opt-out is remembered per file path, so reopening the file later keeps it hidden. Read-Write is per database and never remembered. The master `MCP: OFF` switch overrides all. |
| 11 | The export commands are used to overwrite files outside the user's intent | `export_table` / `export_rows` only run from the app's own UI (not reachable over MCP). The path comes from the native save dialog and must end in `.csv` / `.json` matching the format, so system files like `~/.bashrc` cannot be targeted. Data is written to `<name>.part` and renamed into place, so a failed export never destroys an existing file. |
| 12 | Inline cell editing changes or corrupts the wrong data | `update_cell` is UI-only (not an MCP tool). Table and column are validated against `sqlite_master` / `table_info` and quoted; values and keys are bound parameters. The key must list exactly the table's primary-key columns (taken from `table_info`, not trusted from the UI); views and tables without a primary key are refused. Inside a savepoint it checks that exactly one row matches and that the cell is not a BLOB (the grid only shows a placeholder), then updates; any failure rolls back. The new value is bound as text and SQLite applies the column's affinity, like an `INSERT`. |
| 9 | Malicious database file (the file itself is untrusted input) | SQLite loaded without extension loading; `trusted_schema=OFF` so views/triggers in the file can't call unsafe functions. File opened by path chosen by the user only. |

## Authorizer policy

| Context | Allowed | Denied |
|---|---|---|
| `read_query` | `SELECT`, `READ`, `FUNCTION` (except `load_extension`), `RECURSIVE`, and read-only introspection pragmas (`table_info`, `table_xinfo`, `table_list`, `foreign_key_list`, `index_list`, `index_info`, `index_xinfo`, `database_list`, `collation_list`) | everything else (writes, DDL, `ATTACH`, other `PRAGMA`s, transactions) |
| `write_query` | the above plus `INSERT`, `UPDATE`, `DELETE` on non-`sqlite_*` tables | DDL, `ATTACH`, other `PRAGMA`s, transactions, writes to `sqlite_*` |
| UI SQL editor | everything | nothing. It is the user's own session, executing their own SQL. |

The authorizer is installed on the shared connection only for the duration of an MCP call (while holding the state lock) and removed afterward, even if the call panics, so the UI is unaffected.

## Defaults

- Bind: `127.0.0.1` only. Never `0.0.0.0`.
- MCP: server enabled; each newly opened database is shared and Read-Only (opt-outs are remembered per path, Read-Write never is). Flip `DEFAULT_EXPOSED` in `state.rs` for an opt-in model.
- No telemetry, no outbound network connections.
- Tauri capabilities are minimal: `core:default` and `dialog:default` only. No shell or fs plugin.
- Frontend CSP: `default-src 'self'`; no remote scripts.

## Out of scope (documented limitations)

- A process running as the same OS user can read the token file; that user can read the DB file anyway.
- The token travels over plain HTTP on loopback; there is no TLS.
- Anything the user types in the UI SQL editor runs unrestricted by design.

## Review checklist for changes

- [ ] New SQL built from input? Identifiers validated, values bound.
- [ ] New MCP tool? Auth/Origin middleware still covers it; authorizer policy defined; database resolved through `AppState::resolve_mcp_db` (never by indexing `dbs` directly) so hidden databases stay hidden.
- [ ] New Tauri command or plugin? Capability added deliberately and minimally.
- [ ] Anything logged? No tokens, no row data.

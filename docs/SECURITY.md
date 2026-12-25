# Security model

The app exposes a database to other local processes over HTTP. Treat the MCP server as an attack surface.

## Threats and mitigations

| # | Threat | Mitigation |
|---|---|---|
| 1 | Malicious web page in the user's browser sends requests to `127.0.0.1:3333` (CSRF) | Bearer token required; browsers can't attach it cross-origin without a CORS preflight, which the server never approves. No CORS headers are sent. |
| 2 | DNS rebinding makes a hostile domain resolve to 127.0.0.1 | `Host` must be `127.0.0.1:<port>` or `localhost:<port>`; a present `Origin` must be loopback. Otherwise `403`. Applies to every route, including `/health`. |
| 3 | Another local user/process on the machine calls the API | Bearer token (32 random bytes, hex), constant-time comparison. Token file in app data dir with mode `600`, re-applied every time the file is loaded (a copy made by an older version or by hand is fixed on the next start). Loopback bind only. |
| 4 | Token leaks (shared config, screenshot) | **Regenerate token** button invalidates it immediately. Token is never logged and never put in URLs. |
| 5 | AI (or prompt injection inside DB content) issues destructive SQL | Default Read-Only on every launch; Read-Write is session-only. `write_query` restricted to one INSERT/UPDATE/DELETE; no DDL, ATTACH, PRAGMA. Every successful MCP write is appended to the audit log `mcp-audit.log` (see below), whether or not the window is open; the open window also shows a toast. |
| 6 | "Read-only" bypass via crafted SQL (CTE with writes, `PRAGMA`, `ATTACH`, multiple statements) | Enforced by SQLite: `Statement::readonly()` must be true **and** an authorizer denies everything except read ops during the call. Multiple statements rejected. Not based on the leading keyword. |
| 7 | SQL injection through `table` / `order_by` in `get_table_data` and `describe_table` | Names are checked against `sqlite_master` / `table_info` (exact match) and quoted as identifiers with `"` doubled. `order_dir` is matched to `ASC`/`DESC`. `limit`/`offset` and the search text are bound parameters (LIKE wildcards in the text are escaped). |
| 8 | Resource exhaustion (huge results, runaway query) | Hard row cap (5,000 UI, 200 default for MCP `read_query`, 1,000 max). Each TEXT cell in an MCP result is cut to 2,000 characters with a `… (M chars)` marker; the rows of one result stop at about 1 MiB of data, counting the column names each row object repeats (`truncated: true`). While an MCP statement runs, SQLite's `SQLITE_LIMIT_LENGTH` is 16 MiB (restored afterwards, also on error), so `zeroblob`/`printf` cannot build giant values. `sqlite3_progress_handler` interrupt after a 10 s budget for MCP calls; request body size limit (1 MiB) on the HTTP server; a JSON-RPC batch holds at most 10 requests. |
| 15 | Prompt injection: a row value tells the AI to do something | Results are labelled as data: every result that carries database values has a `note` field saying they are untrusted data, the `initialize` instructions and the tool descriptions say the same, and the server never acts on row content. The server cannot stop a client from obeying text it has been told is data; clients should keep write tools behind approval (`write_query` is marked destructive). |
| 17 | Resources or prompts reveal a hidden database or read outside the catalog | `resources/read` and `prompts/get` resolve databases through `resolve_mcp_db` and tables through `describe` (validated against `sqlite_master`), like the tools; hidden, unknown and malformed all return the same `-32002` without naming hidden databases. URIs are parsed to a fixed shape (`sqlite://{db}/schema`, `sqlite://{db}/tables/{t}`) and never used as file paths. Both only read the catalog, so they need no authorizer. Prompt text tells the model to use `read_query` only and labels database content as data. |
| 16 | Tool arguments that are silently ignored (a client believes a limit was applied) | `additionalProperties: false` is enforced: an unknown argument fails with JSON-RPC `-32602` instead of being ignored. |
| 10 | A sensitive project database is open next to others an AI client should see | Access is decided **per database**: Hidden databases are not listed and are rejected as `Unknown database` by every tool (the error never lists them). The opt-out is remembered per file path, so reopening the file later keeps it hidden. Read-Write is per database and never remembered. The master `MCP: OFF` switch overrides all. |
| 11 | The export commands are used to overwrite files outside the user's intent | `export_table` / `export_query` / `export_rows` only run from the app's own UI (not reachable over MCP). The path comes from the native save dialog and must end in `.csv` / `.json` matching the format, so system files like `~/.bashrc` cannot be targeted. Data is written to `<name>.part` and renamed into place, so a failed export never destroys an existing file. |
| 12 | Inline cell editing changes or corrupts the wrong data | `update_cell` is UI-only (not an MCP tool). Table and column are validated against `sqlite_master` / `table_info` and quoted; values and keys are bound parameters. The key must list exactly the table's primary-key columns (taken from `table_info`, not trusted from the UI); views and tables without a primary key are refused. Inside a savepoint it checks that exactly one row matches and that the cell is not a BLOB (the grid only shows a placeholder), then updates; any failure rolls back. The new value is bound as text and SQLite applies the column's affinity, like an `INSERT`. |
| 13 | Row insert/delete, rename, empty, drop and upkeep from the UI damage data | All are UI-only `Database` methods (no MCP tool reaches them) and each destructive one asks for confirmation first. Names are resolved against `sqlite_master` (exact object type) and quoted; internal `sqlite_*` objects are refused. Insert binds every value as a parameter and checks column names against `table_info`. Delete uses the same primary-key matching as cell editing and, inside a savepoint, must delete exactly one row or nothing. SQL templates are text for the editor only; they are never run by the app. |
| 14 | "New database" overwrites an existing file | `drivers::create` refuses any path that exists; only an explicit create uses `SQLITE_OPEN_CREATE` (opening never creates). |
| 9 | Malicious database file (the file itself is untrusted input) | SQLite loaded without extension loading; `trusted_schema=OFF` so views/triggers in the file can't call unsafe functions. File opened by path chosen by the user only. |

## Authorizer policy

| Context | Allowed | Denied |
|---|---|---|
| `read_query` | `SELECT`, `READ`, `FUNCTION` (except `load_extension` and `fts3_tokenizer`, both denied by name), `RECURSIVE`, and read-only introspection pragmas (`table_info`, `table_xinfo`, `table_list`, `foreign_key_list`, `index_list`, `index_info`, `index_xinfo`, `database_list`, `collation_list`) | everything else (writes, DDL, `ATTACH`, other `PRAGMA`s, transactions, `VACUUM INTO`, which would write a file) |
| `write_query` | the above plus `INSERT`, `UPDATE`, `DELETE` on non-`sqlite_*` tables | DDL, `ATTACH`, other `PRAGMA`s, transactions, writes to `sqlite_*` |
| UI SQL editor | everything | nothing. It is the user's own session, executing their own SQL. |

The authorizer is installed on the shared connection only for the duration of an MCP call (while holding the state lock) and removed afterward, even if the call panics, so the UI is unaffected.

## MCP write audit log

- File: `mcp-audit.log` in the app data dir, created with mode `600`. One JSON line per successful `write_query`: `time` (UTC), `database` (name), `path`, `sql` (the statement text as sent) and `rows_affected`.
- No row data is logged: `RETURNING` rows, and values read by any tool, are not written.
- Append-only from the app's side. When the file reaches 5 MiB it is renamed to `mcp-audit.log.1`, replacing the previous one, so at most about 10 MiB is kept.
- Written from the MCP layer, so it happens whether or not the window is open. If the file cannot be written, the write still stands (it already happened) and the error goes to stderr.
- The SQL text can contain literal values the user typed or a client sent; treat the file as sensitive like the database itself.

The policy lives in `drivers/sqlite/guard.rs`.

## Other database engines

Engines are added under `drivers/` behind the `domain::Database` trait. Every driver must meet the same bar before it ships: identifiers validated against the engine's own catalog and quoted, values bound, and `run_guarded` enforced by the engine (for example a `READ ONLY` transaction, a restricted role, and a statement timeout), never by inspecting the SQL text. Credentials for server engines must not be logged, sent to MCP clients (`list_databases` shows the location), or stored in `db-access.json`. Add each engine's threats to the table above.

## Defaults

- Bind: `127.0.0.1` only. Never `0.0.0.0`.
- MCP: server enabled; each newly opened database is shared and Read-Only (opt-outs are remembered per path, Read-Write never is). Flip `DEFAULT_EXPOSED` in `state/mod.rs` for an opt-in model.
- No telemetry, no outbound network connections.
- The UI is native (egui): no webview, no JavaScript, nothing loaded from the network. It reaches databases only through `ui/backend.rs`, which calls the same `Database` trait as the MCP server.
- File dialogs go through the XDG desktop portal (D-Bus); the app opens only the paths the user picks, drops on the window, or passes on the command line.
- The single-instance socket lives in `$XDG_RUNTIME_DIR` (mode 700, owned by the user) and accepts only `show`; it cannot open files or change settings.
- A failure while opening the window is contained: the MCP server keeps running with the same access rules.

## Out of scope (documented limitations)

- A process running as the same OS user can read the token file; that user can read the DB file anyway.
- The token travels over plain HTTP on loopback; there is no TLS.
- Anything the user types in the UI SQL editor runs unrestricted by design.

## Review checklist for changes

- [ ] New SQL built from input? Only inside `drivers/<engine>/`; identifiers validated, values bound.
- [ ] New MCP tool, resource or prompt? Auth/Origin middleware still covers it; authorizer policy defined; database resolved through `AppState::resolve_mcp_db` (never by indexing `dbs` directly) so hidden databases stay hidden.
- [ ] New UI action that touches a database? Through `ui/backend.rs` and the `Database` trait only; nothing in the UI builds SQL from input.
- [ ] New input accepted from outside the process (socket, D-Bus, files)? Validated, and it cannot change MCP access.
- [ ] Anything logged? No tokens, no row data. MCP writes go to the audit log (SQL and counts only).

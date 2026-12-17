# CLAUDE.md

SQLiteMCP Studio: Tauri v2 + Rust + React/TypeScript SQLite viewer with an embedded MCP server. Read [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) before changing structure, and [docs/SECURITY.md](docs/SECURITY.md) before touching `mcp.rs` or any SQL-building code.

## Commands

`make` lists all tasks. Main ones: `make test` (vitest + cargo test), `make lint` (fmt + clippy -D warnings), `make dev`, `make e2e`.

**Toolchain note (this machine):** Node is available through nvm (`source ~/.nvm/nvm.sh && nvm use 24`), but Rust and the WebKitGTK headers are not installed on the host and there is no sudo. Use the Docker variants, which need only Docker: `make docker-test`, `make docker-lint`, `make docker-e2e`, `make docker-shell` (image `sqlitemcp-dev` from `./Dockerfile`, services in `docker-compose.yml`; cargo cache, build output and node_modules live in named volumes, not in the repo).

Tests: backend unit tests sit next to the code (`db.rs`, `state.rs`, `mcp.rs`); the MCP router is tested in-process with `tower::ServiceExt::oneshot`. Frontend tests are vitest + Testing Library in `src/**/*.test.tsx` (CodeMirror is stubbed in `App.test.tsx`; the virtualizer needs the size stubs in `src/test/setup.ts`). `scripts/e2e-smoke.sh` runs the real app headless and checks the MCP server over HTTP. CI runs all of it.

## Layout

- `src-tauri/src/`: `lib.rs` (setup, wiring), `state.rs` (`AppState`), `db.rs` (all SQLite logic), `commands.rs` (thin `#[tauri::command]` wrappers), `mcp.rs` (axum server), `error.rs`
- `src/`: `components/`, `hooks/`, `lib/api.ts` (only place that calls `invoke`), `lib/types.ts`

## Rules

- **One shared state:** `Arc<Mutex<AppState>>` (std `Mutex`) is created once in `setup()` and cloned into both Tauri (`.manage`) and the axum server. Never open a second connection to the user's DB for the same purpose.
- **Many databases, MCP access per database.** `AppState.dbs` holds every open database (`OpenDb`: its own `mcp_exposed` and `mcp_read_only`); `mcp_enabled` is the master switch. MCP code must get a database only through `AppState::resolve_mcp_db` so hidden databases stay invisible. Tauri commands take a `db_id`.
- **Never hold the lock across `.await`.** Run DB work in `tokio::task::spawn_blocking` (MCP) or sync commands; lock, work, drop.
- **`db.rs` owns SQL.** `commands.rs` and `mcp.rs` call into it; they do not build SQL themselves. This keeps UI and MCP behavior identical.
- **Never interpolate user input into SQL.** Values use bound parameters. Table and column names (can't be bound) must be validated against `sqlite_master` / `table_info`, then quoted as identifiers (`"` doubled).
- **Read-only is enforced by SQLite**, not by checking whether the text starts with `SELECT`: `Statement::readonly()` plus an authorizer installed for the duration of an MCP call. See SECURITY.md.
- **MCP defaults:** server enabled; each database exposed + read-only. Only the per-path *exposed* choice is persisted (`db-access.json`); Read-Write is never persisted.
- **MCP transport:** Streamable HTTP at `/mcp` only. No legacy SSE. Bearer token required on every request; `Origin`/`Host` validated.
- **Errors:** Rust functions return `Result<T, AppError>`; `AppError` serializes to a string for the frontend. No `unwrap()`/`expect()` on user-driven paths.
- **JSON values:** `Blob` becomes the string `<BLOB: N bytes>`; non-finite `Real` becomes `null`; integers beyond 2^53 are sent as strings so the JS side doesn't lose precision.
- **Frontend:** function components, hooks, strict TypeScript (`noImplicitAny`, no `any`). Tailwind utility classes, dark-mode first. Grids must stay virtualized.
- After a successful MCP write, emit `db-updated` (`app_handle.emit("db-updated", ())`); the frontend listens and refreshes schema/data.

## Done means

- No `TODO`/placeholder code; everything compiles.
- `make lint`, `make test` pass (or the `docker-` variants).
- New backend behavior has a test against an in-memory or temp-file SQLite DB; new UI behavior has a Testing Library test.
- Security-relevant changes update [docs/SECURITY.md](docs/SECURITY.md); tool changes update [docs/MCP.md](docs/MCP.md).

## Notes

- Product/app name: "SQLiteMCP Studio" (folder name). Package/crate identifiers use `sqlitemcp-studio` / `sqlitemcp_studio` (no spaces).
- The working directory path contains a space; quote it in shell commands.
- Decisions that need team/BA sign-off go to the AwaitDecision MCP app, not into markdown files here.

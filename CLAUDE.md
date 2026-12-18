# CLAUDE.md

SQLiteMCP Studio: a native Rust SQLite viewer (egui UI, no webview) with an embedded MCP server. Read [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) before changing structure, and [docs/SECURITY.md](docs/SECURITY.md) before touching `mcp/` or any SQL-building code (`drivers/`).

## Commands

**The project runs only in Docker.** Never run `cargo` on the host (this machine has no Rust and no sudo). Use `make` (see `make help`):

`make install` (one time), `make dev` (app on the host screen), `make test`, `make lint`, `make fmt`, `make e2e`, `make build`, `make bundle` (.deb via cargo-deb into `./out`), `make shell`.

All targets run services from `docker-compose.yml` in image `sqlitemcp-dev` (built from `./Dockerfile`; tools only, the repo is bind-mounted at `/work`). Cargo cache, build output and app data are named volumes. `dev` shares the host X11 socket, the host D-Bus session bus (tray, file dialogs) and the host network, so AI clients on the host reach the MCP server on `127.0.0.1:3333`.

Tests: unit tests sit next to the code (each `drivers/sqlite/*.rs`, `state/`, `mcp/`, `ui/*.rs`); the MCP router is tested in-process with `tower::ServiceExt::oneshot` in `mcp/tests.rs`; `ui/tests.rs` drives the real `App` headlessly (egui context, no screen) against a temp-file database. `scripts/e2e-smoke.sh` runs the real app on Xvfb and checks the MCP server over HTTP. CI runs all of it (plus macOS and Windows tests).

## Layout

Full map and "how to extend" recipes in [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md).

`src/`: `shell/` (process: startup, tray, single instance, window lifecycle), `ui/` (egui window; `backend.rs` is its only door to state/MCP runtime, `workspace.rs` holds open-database logic, one file per panel), `mcp/` (axum server; `tools.rs` is the tool registry), `state/` (`AppState`, settings file), `domain/` (engine-independent types and the `Database` trait), `drivers/<engine>/` (the only code that builds SQL; `sqlite/` today), `export.rs`, `error.rs`. Packaging metadata is in `Cargo.toml` (`[package.metadata.deb]`), desktop file and icons in `assets/`.

## Rules

- **One shared state:** `Arc<Mutex<AppState>>` (std `Mutex`) is created once in `shell::run` and cloned into the UI `Backend` and the axum server. Never open a second connection to the user's DB for the same purpose.
- **Many databases, MCP access per database.** `AppState.dbs` holds every open database (`OpenDb`: its own `mcp_exposed` and `mcp_read_only`); the master switch is `McpRuntime::is_enabled`. MCP code must get a database only through `AppState::resolve_mcp_db` so hidden databases stay invisible. UI actions take a `db_id`.
- **Never hold the lock across `.await`, never block the UI thread on it.** MCP does DB work in `spawn_blocking`; the UI goes through `ui/backend.rs`, which runs the work on a blocking worker and returns a `Job` polled each frame. Lock, work, drop.
- **Drivers own SQL.** `ui/` and `mcp/` talk to databases only through the `domain::Database` trait; they never build SQL or depend on a specific engine. This keeps UI and MCP behavior identical and lets new engines plug in under `drivers/`.
- **Never interpolate user input into SQL.** Values use bound parameters. Table and column names (can't be bound) must be validated against `sqlite_master` / `table_info`, then quoted as identifiers (`"` doubled).
- **Read-only is enforced by the engine**, not by checking whether the text starts with `SELECT`. SQLite: `Statement::readonly()` plus an authorizer installed for the duration of an MCP call (`drivers/sqlite/guard.rs`). Every driver's `run_guarded` must do the equivalent. See SECURITY.md.
- **MCP defaults:** server enabled; each database exposed + read-only. Persisted in `db-access.json`: the list of open databases (reopened at startup; missing files are dropped) and the per-path *exposed* choice. Read-Write is never persisted.
- **MCP transport:** Streamable HTTP at `/mcp` only. No legacy SSE. Bearer token required on every request; `Origin`/`Host` validated.
- **Errors:** Rust functions return `Result<T, AppError>`; the UI shows `AppError`'s text in a toast or banner. No `unwrap()`/`expect()` on user-driven paths.
- **JSON values:** `Blob` becomes the string `<BLOB: N bytes>`; non-finite `Real` becomes `null`; integers beyond 2^53 are sent as strings (MCP clients are often JavaScript).
- **UI:** state and logic live in the panel's struct or `workspace.rs`, drawing in its `show`; `ui/app.rs` only composes panels and routes their events; panels don't call each other. Grids stay virtualized (draw visible rows only). No continuous repaint: request a repaint only when something will change (`request_repaint_after` for timers). Icons are glyphs from egui's fonts (`ui/icons.rs`; a test checks each exists).
- **Memory:** the window exists only while open; nothing UI-related may be kept alive in `shell/` after it closes. A window failure must never stop the MCP server.
- After a successful MCP write, `on_write` calls `Shell::notify(UiEvent::McpWrite)`; the window shows a toast and refreshes.

## Done means

- No `TODO`/placeholder code; everything compiles.
- `make lint` and `make test` pass.
- New backend behavior has a test against an in-memory or temp-file SQLite DB; new UI behavior has a unit test of its logic or a test in `ui/tests.rs`.
- Security-relevant changes update [docs/SECURITY.md](docs/SECURITY.md); tool changes update [docs/MCP.md](docs/MCP.md).

## Notes

- Product/app name: "SQLiteMCP Studio" (folder name). Package/crate identifiers use `sqlitemcp-studio` / `sqlitemcp_studio` (no spaces); the .deb package is `sq-lite-mcp-studio` (kept from the Tauri builds so upgrades replace them).
- The working directory path contains a space; quote it in shell commands.
- Decisions that need team/BA sign-off go to the AwaitDecision MCP app, not into markdown files here.

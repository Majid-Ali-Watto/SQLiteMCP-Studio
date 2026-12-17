# SQLiteMCP Studio

A cross-platform desktop SQLite viewer with a built-in [Model Context Protocol](https://modelcontextprotocol.io) server. You browse and edit a database in the UI while AI clients (Claude Code, Cursor, Claude Desktop) query the **same live connection** over MCP. When an AI client writes, the grid refreshes automatically.

> **Status:** v0.1 implemented: backend, MCP server and UI are complete. 48 backend tests and 45 frontend tests pass, and CI also runs the real app headless and drives its MCP server (see [roadmap](docs/ROADMAP.md)).

## Features

- Open any number of `.db` / `.sqlite` files at once (file picker, drag-and-drop, or command-line arguments). SQLite is bundled, so nothing else needs installing.
- **MCP access per database:** each open database can be Shared or Hidden from AI clients, and Read-Only or Read-Write, independently. Hidden databases are invisible to MCP clients. Your Hidden choice is remembered per file; Read-Write never is.
- Schema explorer: tables, views, columns, types, primary-key badges, foreign keys.
- Data browser: virtualized grid, column sorting, pagination, cell inspector drawer (JSON/text).
- SQL editor: CodeMirror with SQL highlighting, `Ctrl/Cmd+Enter` to run, execution time, error banner, results capped at 5,000 rows.
- Embedded MCP server on `127.0.0.1:3333` (Streamable HTTP, bearer-token auth) with `list_tables`, `describe_table`, `read_query`, `write_query`.
- Status bar: row count, SQLite version, MCP on/off, Read-Only / Read-Write toggle, "Copy MCP Config".

## Tech stack

| Layer | Choice |
|---|---|
| Shell | Tauri v2 + `tauri-plugin-dialog` |
| Backend | Rust, `rusqlite` (`bundled`), `axum`, `tokio`, `serde_json` |
| Frontend | React + TypeScript (Vite), Tailwind CSS, TanStack Table + Virtual, CodeMirror 6 (`@uiw/react-codemirror`, `@codemirror/lang-sql`), `lucide-react` |

## Prerequisites

- Node.js 20+ and npm
- Rust (stable) via [rustup](https://rustup.rs)
- Tauri v2 system dependencies. On Debian/Ubuntu:
  ```bash
  sudo apt install build-essential curl wget file libxdo-dev libssl-dev \
    libwebkit2gtk-4.1-dev libayatana-appindicator3-dev librsvg2-dev
  ```
  macOS needs Xcode CLT; Windows needs the MSVC build tools and WebView2. See the [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/).

## Development

`make` lists every task. With the toolchain installed:

```bash
make install    # npm ci
make dev        # run the app with hot reload
make test       # frontend (vitest) + backend (cargo test)
make lint       # cargo fmt --check + clippy -D warnings
make bundle     # installable desktop app
```

With only Docker installed (toolchain image from the [Dockerfile](Dockerfile), see [docker-compose.yml](docker-compose.yml)):

```bash
make docker-test    # all tests        make docker-lint   # fmt + clippy
make docker-e2e     # run the app headless and drive its MCP server over HTTP
make docker-shell   # a shell inside the toolchain image
```

Open files at launch: `sqlitemcp-studio a.db b.db`.

CI ([.github/workflows/ci.yml](.github/workflows/ci.yml)) runs the same checks on every push and pull request, plus backend tests on macOS and Windows.

## Connecting an AI client

The app generates a random token on first launch. Click **Copy MCP Config** in the status bar to get a ready-made snippet:

```json
{
  "mcpServers": {
    "sqlite-viewer": {
      "url": "http://127.0.0.1:3333/mcp",
      "headers": { "Authorization": "Bearer <token>" }
    }
  }
}
```

- **Claude Code / Cursor:** paste the snippet into the MCP config (URL + headers are supported natively).
- **Claude Desktop:** it does not accept URL servers directly; the app offers a variant that uses `npx mcp-remote <url> --header "Authorization: Bearer <token>"`.

One MCP server serves every database you have shared. With several shared, clients pass a `database` name (from the `list_databases` tool) to pick one. Each database starts Read-Only on every launch. See [docs/MCP.md](docs/MCP.md) for the tool reference.

## Security in one paragraph

The MCP server binds to loopback only, requires a bearer token, validates `Origin`/`Host` (blocks browser CSRF and DNS rebinding), and enforces read-only mode with SQLite itself (`Statement::readonly()` plus an authorizer), not string matching. Full model in [docs/SECURITY.md](docs/SECURITY.md).

## Documentation

- [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md): components, shared state, data flow, project layout
- [docs/MCP.md](docs/MCP.md): protocol, tools, error handling, client setup
- [docs/SECURITY.md](docs/SECURITY.md): threat model and mitigations
- [docs/ROADMAP.md](docs/ROADMAP.md): build phases and acceptance criteria
- [CLAUDE.md](CLAUDE.md): conventions for AI-assisted development in this repo

## License

[MIT](LICENSE)

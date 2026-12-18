# SQLiteMCP Studio

A cross-platform desktop SQLite viewer with a built-in [Model Context Protocol](https://modelcontextprotocol.io) server. You browse and edit a database in the UI while AI clients (Claude Code, Cursor, Claude Desktop) query the **same live connection** over MCP. When an AI client writes, the grid refreshes automatically.

> **Status:** v0.1 implemented: backend, MCP server and UI are complete. 60 backend tests and 72 frontend tests pass, and CI also runs the real app headless and drives its MCP server (see [roadmap](docs/ROADMAP.md)).

## Features

- Open any number of `.db` / `.sqlite` files at once (file picker, drag-and-drop, or command-line arguments). SQLite is bundled, so nothing else needs installing.
- **MCP access per database:** each open database can be Shared or Hidden from AI clients, and Read-Only or Read-Write, independently. Hidden databases are invisible to MCP clients. Open databases are reopened when the app starts, and your Hidden choice is remembered per file; Read-Write never is.
- Schema explorer: tables, views, columns, types, primary-key badges, foreign keys.
- Data browser: virtualized grid, column sorting, pagination, search across all columns, cell inspector drawer (JSON/text).
- **Inline editing:** double-click a cell in a table that has a primary key, `Enter` saves, `Esc` cancels, a NULL button sets NULL. Views, tables without a primary key and BLOB cells are read-only.
- Export a whole table or view, or the current SQL result, to CSV or JSON.
- SQL editor: CodeMirror with SQL highlighting, `Ctrl/Cmd+Enter` runs the selected text (or everything when nothing is selected; with several statements only the last result is shown), execution time, error banner, results capped at 5,000 rows, query history and named saved queries.
- Embedded MCP server on `127.0.0.1:3333` (Streamable HTTP, bearer-token auth) with `list_tables`, `describe_table`, `read_query`, `write_query`.
- Remembers page size, the last active database, the open tab, sidebar width, editor height, query history and saved queries between launches.
- Status bar: row count, SQLite version, MCP on/off, Read-Only / Read-Write toggle, "Copy MCP Config".

## Download

**Linux (Debian/Ubuntu, 64-bit):** download the `.deb` from the [latest release](https://github.com/Majid-Ali-Watto/SQLiteMCP-Studio/releases/latest) and install it:

```bash
sudo apt install ./sqlitemcp-studio_0.1.0_amd64.deb
```

Then start **SQLiteMCP Studio** from your application menu, or run `sqlitemcp-studio` (optionally with database files as arguments). To remove it: `sudo apt remove sq-lite-mcp-studio`. There are no macOS or Windows builds yet.

## Quick start (build it yourself)

**Everything runs in Docker.** You do not install Rust, Node or any system library; only Docker with the Compose plugin. The desktop window opens on your own screen (Linux desktop, X11 or Wayland).

```bash
git clone https://github.com/Majid-Ali-Watto/SQLiteMCP-Studio.git
cd SQLiteMCP-Studio
make install   # one time: builds the toolchain image, installs npm packages, downloads Rust crates
make dev       # runs the app with hot reload (the first build compiles Rust, so it takes a few minutes)
```

In the window: **Open Database** (or drag `.db` / `.sqlite` files in). The file picker opens in your home folder, or next to the database you already have open, and shows your own bookmarks. Because the app runs in a container, the picker can only see the folder shared with it: your home folder by default, or whatever you pass as `make dev DB_DIR=/path/to/projects` (files outside it, such as another drive, are not visible). Pick each database's access in the status bar (**Shared/Hidden**, **Read-Only/Read-Write**), click **Copy MCP Config**, and paste it into your AI client:

- Claude Code: `claude mcp add --transport http sqlite-viewer http://127.0.0.1:3333/mcp --header "Authorization: Bearer <token>"` (the token is in the copied config).
- Cursor: paste the copied JSON into its MCP settings.
- Claude Desktop: use **Copy config for Claude Desktop** from the arrow next to the button.

The container shares your network, so AI clients on your machine reach the MCP server at `127.0.0.1:3333`. Use `SQLITEMCP_PORT=4444 make dev` if 3333 is taken.

Running the app window from Docker needs a Linux desktop. On macOS or Windows you can still build and test everything with `make test`, `make lint` and `make e2e`, but not show the window.

## Tech stack

| Layer | Choice |
|---|---|
| Shell | Tauri v2 + `tauri-plugin-dialog` |
| Backend | Rust, `rusqlite` (`bundled`), `axum`, `tokio`, `serde_json` |
| Frontend | React + TypeScript (Vite), Tailwind CSS, TanStack Table + Virtual, CodeMirror 6 (`@uiw/react-codemirror`, `@codemirror/lang-sql`), `lucide-react` |

## Development

`make help` lists everything. All of it runs in the `sqlitemcp-dev` toolchain image built from the [Dockerfile](Dockerfile) (Rust, Node, WebKitGTK and the other Tauri libraries, Xvfb for headless tests). It contains tools only, not the project: your checkout is mounted into it, and the Cargo cache, build output and `node_modules` live in Docker volumes, so the repo stays clean.

| Command | What it does |
|---|---|
| `make install` | One-time setup: builds the image, installs npm packages, downloads Rust crates |
| `make dev` | Runs the app with hot reload; the window opens on your screen |
| `make test` | Frontend (vitest) and backend (cargo test) tests |
| `make lint` | `cargo fmt --check` and `clippy -D warnings` |
| `make e2e` | Starts the real app headless and drives its MCP server over HTTP |
| `make build` | Typechecks and bundles the frontend |
| `make bundle` | Builds an installable `.deb` into `./out` |
| `make install-deb` | Builds the `.deb`, then installs it on this machine with `sudo apt install` (the only step that runs on the host) |
| `make install-built-deb` | Installs the `.deb` already in `./out`, without rebuilding |
| `make uninstall-deb` | Removes the installed app |
| `make shell` | A shell inside the toolchain container |
| `make image` | Rebuilds the image (only after editing the Dockerfile) |
| `make clean` | Deletes the volumes (cargo cache, build output, node_modules, app data incl. the MCP token) |

Do not run `npm` or `cargo` on the host; the supported setup is the container. [docker-compose.yml](docker-compose.yml) explains how the window and network are wired.

CI ([.github/workflows/ci.yml](.github/workflows/ci.yml)) runs the same checks on every push and pull request. It also builds and tests natively on macOS and Windows runners, which Docker cannot reproduce.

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

The MCP server runs inside the app, so the app must be running. Closing the window only hides it: the app stays in the system tray and the server keeps answering. Use the tray menu to show the window, turn on **Start at login** (starts hidden), or **Quit** (stops the server). On GNOME the tray icon needs the AppIndicator extension; without it, launching the app again shows the window.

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

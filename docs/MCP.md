# MCP server reference

## Endpoint

- `POST http://127.0.0.1:3333/mcp`: JSON-RPC 2.0, Streamable HTTP transport. Responses are plain `application/json` (no streaming needed).
- `GET /mcp`: `405 Method Not Allowed` (no server-initiated stream).
- `GET /health`: unauthenticated `200 {"status":"ok"}`, no data exposed (used by the status indicator).

Every request to `/mcp` must carry:

```
Authorization: Bearer <token>
Content-Type: application/json
```

Requests with a missing/wrong token get `401`. Requests whose `Origin` is present and not loopback, or whose `Host` is not `127.0.0.1:<port>` / `localhost:<port>`, get `403`. When MCP is switched off in the UI, `/mcp` returns `503` with a JSON-RPC error `"MCP server is disabled in SQLiteMCP Studio"`.

## Methods

| Method | Behavior |
|---|---|
| `initialize` | Returns `protocolVersion` (echoes the client's if supported, else the latest supported), `capabilities: { tools: { listChanged: false } }`, `serverInfo: { name: "sqlite-viewer", version }` and `instructions` (a short how-to for the model: call `list_databases` first) |
| `notifications/initialized` and other notifications | `202 Accepted`, empty body |
| `ping` | `{}` |
| `tools/list` | The five tools below. Each carries `annotations`: `readOnlyHint: true` on the four reading tools, `destructiveHint: true` on `write_query`, so clients can auto-approve reads |
| `tools/call` | Runs a tool |
| anything else | JSON-RPC error `-32601` |

Malformed JSON → `-32700`. Bad params → `-32602`. Tool failures (bad SQL, read-only violation, no database open) are **not** protocol errors: they return a normal result with `isError: true` and a text message the model can read and recover from.

## Databases and access

Several databases can be open in the app at once, and each has its own MCP access, set in the status bar:

| Setting | Meaning |
|---|---|
| **Shared / Hidden** | Hidden databases do not exist as far as MCP clients can tell: not listed, and any call naming them fails with `Unknown database`. Remembered per file path across restarts. |
| **Read-Only / Read-Write** | Read-Write lets `write_query` run on that database only. Always starts Read-Only. |

The server-level `MCP: ON/OFF` switch overrides everything (OFF → `503` for all databases).

Every database tool takes an optional `database` argument (the name from `list_databases`; names are unique, case-insensitive, derived from the file name: `app`, `app-2`, ...). If it is omitted: exactly one shared database → that one; none → an error; several → an error listing the available names, so clients must say which.

## Tools

### `list_databases`
No arguments. Returns the databases currently shared with MCP clients.

```json
{ "databases": [{ "name": "app", "path": "/projects/app/data.db", "writable": false }] }
```

### `list_tables`
| Argument | Type | Required |
|---|---|---|
| `database` | string | only when several are shared |

Returns names of all tables and views (excluding `sqlite_%` internals).

```json
{ "database": "app", "tables": [{ "name": "users", "type": "table" }, { "name": "active_users", "type": "view" }] }
```

### `describe_table`
| Argument | Type | Required |
|---|---|---|
| `table_name` | string | yes |
| `database` | string | only when several are shared |

Returns `columns` (name, type, not_null, default, primary_key), the ordered `primary_key` list, `foreign_keys` (from, table, to, on_update, on_delete) and the `sql` definition. The name is matched case-insensitively. Unknown name → `isError`.

### `read_query`
| Argument | Type | Required |
|---|---|---|
| `sql` | string | yes |
| `database` | string | only when several are shared |

- One statement only.
- Must be read-only per SQLite (`Statement::readonly()`), and runs under an authorizer that allows only read operations (no `ATTACH`, no writing PRAGMAs, no extension loading, no transactions). Read-only schema pragmas (`PRAGMA table_info(...)`, `pragma_table_info(...)`, `foreign_key_list`, `index_list`, ...) are allowed.
- Row cap: 200 rows when the SQL has no `LIMIT` keyword, otherwise at most 1,000. The server stops reading at the cap and sets `truncated: true`, instead of rewriting your SQL.
- A 10 second time limit applies; the query is interrupted after that.
- Returns `{ columns, rows, row_count, truncated }` where each row is an object keyed by column name (duplicate names get `_2`, `_3`, ...). Blobs appear as `<BLOB: N bytes>`.

### `write_query`
| Argument | Type | Required |
|---|---|---|
| `sql` | string | yes |
| `database` | string | only when several are shared |

- Allowed only when **Read-Write** is on *for that database*. Otherwise it returns `isError` with: `"Write access is disabled for database '<name>'. Enable Read-Write for it in SQLiteMCP Studio's status bar to allow write_query."`
- One `INSERT`, `UPDATE`, or `DELETE` statement. Authorizer denies DDL (`CREATE/DROP/ALTER`), `ATTACH`, and `PRAGMA`.
- Returns `{ rows_affected }` (plus `returning` rows for `... RETURNING`). On success the open window shows a toast with the SQL and refreshes the grid.

## Client setup

**Claude Code / Cursor** (URL + headers):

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

Claude Code CLI equivalent:

```bash
claude mcp add --transport http sqlite-viewer http://127.0.0.1:3333/mcp \
  --header "Authorization: Bearer <token>"
```

**Claude Desktop** (no native URL servers; bridge with `mcp-remote`):

```json
{
  "mcpServers": {
    "sqlite-viewer": {
      "command": "npx",
      "args": ["mcp-remote", "http://127.0.0.1:3333/mcp",
               "--header", "Authorization: Bearer <token>"]
    }
  }
}
```

The status bar's **Copy MCP Config** button copies the first form with the real port and token filled in. The token and port are shown only inside the app; **Regenerate token** in the MCP menu invalidates old configs.

## Testing manually

```bash
curl -s http://127.0.0.1:3333/mcp \
  -H "Authorization: Bearer $TOKEN" -H "Content-Type: application/json" \
  -d '{"jsonrpc":"2.0","id":1,"method":"tools/call",
       "params":{"name":"read_query","arguments":{"sql":"SELECT name FROM sqlite_master"}}}'
```

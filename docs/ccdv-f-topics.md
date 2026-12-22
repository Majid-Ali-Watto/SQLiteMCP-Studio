# Claude developer topics in SQLiteMCP Studio

This page maps the Claude Certified Developer – Foundations (CCDV-F) exam domains to the parts of SQLiteMCP Studio that apply them, with where each one is in the code.

SQLiteMCP Studio does not call the Claude API. It is an MCP server: Claude Code, Claude Desktop and other MCP clients connect to it at `http://127.0.0.1:3333/mcp` and use its tools, resources and prompts to read (and, when enabled, write) the SQLite databases the user has open. So the Claude topics here are about being an MCP server for Claude, plus the Claude Code files the project keeps in its repository.

## Exam domains and coverage

The domains and weights are from the blueprint in effect since 7 December 2026, as reported by third-party study guides ([studytech.ai](https://studytech.ai/blog/claude-certified-developer-foundations-exam-guide), [aicertguides.com](https://aicertguides.com/ccdv-f), [timolabs.dev](https://www.timolabs.dev/claude-certification-exam-changes)). Check Anthropic's official exam guide before relying on the exact figures.

Coverage is a judgment of how much of each domain this project exercises:

- **Strong**: the domain's main ideas are used in working code.
- **Partial**: some ideas are used and others are absent. The gaps are listed.
- **None**: nothing in the project applies to the domain.

| Domain | Exam weight | Coverage in SQLiteMCP Studio | What is missing |
|---|---|---|---|
| Applications and Integration | 20% | Partial | Serves MCP over HTTP for Claude clients. No Messages API or SDK calls, no streaming of model output. |
| Agents and Workflows | 17% | Partial | Offers user-started prompts (multi-step workflows) for clients. No agent loop, sessions or subagents in the app itself. |
| Prompt and Context Engineering | 15% | Strong | No prompt caching or token budgeting (no model calls). |
| Model Selection and Optimization | 12% | None | No model calls, so no model choice, usage or cost tracking. |
| Eval, Testing, and Debugging | 10% | Partial | Unit, in-process protocol, headless UI and end-to-end tests. No evals of Claude's output quality. |
| Tools and MCP | 10% | Strong | Defines tool schemas, resources and prompts. No sampling, no stdio transport, no client role. |
| Claude Code | 8% | Partial | Uses `CLAUDE.md` memory and a Stop hook. No skills, subagents, plugins or custom slash commands. |
| Security and Safety | 8% | Strong | No per-user accounts: one local bearer token protects the server. |

Counting Strong as the full weight, Partial as half and None as zero gives 60.5% of the exam's weight touched by this project:

20 × ½ + 17 × ½ + 15 + 12 × 0 + 10 × ½ + 10 + 8 × ½ + 8 = 10 + 8.5 + 15 + 0 + 5 + 10 + 4 + 8 = **60.5%**

## Topics and where they are used

| Topic | Domain | How SQLiteMCP Studio uses it | Where |
|---|---|---|---|
| Streamable HTTP transport | Applications and Integration | One `POST /mcp` endpoint returning plain JSON. `GET /mcp` gets 405, because there is no server-initiated stream. | [src/mcp/mod.rs](../src/mcp/mod.rs) (`build_router`), [src/mcp/rpc.rs](../src/mcp/rpc.rs) (`handle`) |
| JSON-RPC envelope and batches | Applications and Integration | Parses JSON-RPC 2.0, rejects empty batches, and caps a batch at 10 requests. | [src/mcp/rpc.rs](../src/mcp/rpc.rs) (`dispatch`, batch check at line 45), [src/domain/limits.rs](../src/domain/limits.rs) (`MCP_MAX_BATCH`) |
| Protocol handshake | Applications and Integration | `initialize` echoes a supported protocol version and declares the tools, resources and prompts capabilities. | [src/mcp/rpc.rs](../src/mcp/rpc.rs) (`initialize_result`) |
| Client setup for Claude | Applications and Integration | Documents the config for Claude Code (`claude mcp add --transport http`) and Claude Desktop (bridged with `mcp-remote`). The status bar copies the config. | [docs/MCP.md](MCP.md#client-setup) |
| Workflows as prompts | Agents and Workflows | `explore_database` and `analyze_table` are prompts the user starts on purpose. Each returns instructions plus the schema resource, so the client starts with context. | [src/mcp/prompts.rs](../src/mcp/prompts.rs) (`list` line 49, `get` line 67) |
| Server instructions | Prompt and Context Engineering | The `instructions` string in `initialize` tells the model to call `list_databases` first and to treat database values as data. | [src/mcp/rpc.rs](../src/mcp/rpc.rs) (line 135) |
| Untrusted-data labels | Prompt and Context Engineering | Tool descriptions and query results carry a note that database values are data, not instructions. | [src/mcp/tools.rs](../src/mcp/tools.rs) (`DATA_NOTE`, line 17) |
| Resources as context | Prompt and Context Engineering | `sqlite://{database}/schema` and `sqlite://{database}/tables/{table}` give the client schema JSON to load, so the model does not call tools for it. | [src/mcp/resources.rs](../src/mcp/resources.rs) (`list` line 80, `read` line 127) |
| Context budget | Prompt and Context Engineering | Row, cell and byte caps keep a query result small enough for the model's context: 200 rows by default, 1,000 at most, 2,000 characters per text cell, 1 MiB per result. | [src/domain/limits.rs](../src/domain/limits.rs), [src/drivers/sqlite/query.rs](../src/drivers/sqlite/query.rs) |
| Memory (CLAUDE.md) | Prompt and Context Engineering | The repository's `CLAUDE.md` gives Claude Code the project's commands, layout and rules. | [CLAUDE.md](../CLAUDE.md) |
| Tool definitions and annotations | Tools and MCP | Five tools, each with an input schema, `additionalProperties: false`, and `readOnlyHint` (reads) or `destructiveHint` (`write_query`). | [src/mcp/tools.rs](../src/mcp/tools.rs) (`definition` line 98, annotations lines 115–117) |
| Tool dispatch and errors | Tools and MCP | `tools/call` runs the named tool. Failures (bad SQL, read-only violation, no database) return `isError: true` with a message the model can act on. Undeclared arguments are `-32602`. | [src/mcp/tools.rs](../src/mcp/tools.rs) (`call` line 129, `tool_result` line 171) |
| Multi-database targeting | Tools and MCP | Each tool takes an optional `database` argument. A single shared database is picked automatically; several require a name. | [src/mcp/tools.rs](../src/mcp/tools.rs) (`database_arg` line 186), [src/state/mod.rs](../src/state/mod.rs) (`resolve_mcp_db` line 147) |
| Model Context Protocol (MCP) server | Tools and MCP | The whole app is an MCP server: tools, resources and prompts over JSON-RPC, served by axum. | [src/mcp/](../src/mcp/), [docs/MCP.md](MCP.md) |
| Testing against the protocol | Eval, Testing, and Debugging | The MCP router is tested in-process with `tower::ServiceExt::oneshot`, with 34 tests in one file. | [src/mcp/tests.rs](../src/mcp/tests.rs) |
| Testing the read-only guard | Eval, Testing, and Debugging | Tests check that reads pass and writes, DDL, `ATTACH` and the timeout are refused, and that the authorizer is removed afterwards. | [src/drivers/sqlite/guard.rs](../src/drivers/sqlite/guard.rs) (tests from line 250) |
| Headless UI tests | Eval, Testing, and Debugging | Drives the real app with an egui context and no screen, against a temporary database. | [src/ui/tests.rs](../src/ui/tests.rs) |
| End-to-end smoke test | Eval, Testing, and Debugging | Runs the real app on Xvfb and checks the MCP server over HTTP. | [scripts/e2e-smoke.sh](../scripts/e2e-smoke.sh) |
| CI | Eval, Testing, and Debugging | Runs `cargo fmt --check`, `clippy -D warnings`, `cargo test`, a build and the smoke test on Linux. | [.github/workflows/ci.yml](../.github/workflows/ci.yml) |
| Stop hook running tests | Claude Code | A Claude Code Stop hook runs the test suite before Claude can finish, when non-doc files have changed. A second stop in a row is allowed through, with a warning. | [.claude/settings.json](../.claude/settings.json), [.claude/hooks/stop-tests.sh](../.claude/hooks/stop-tests.sh) |
| Bearer token | Security and Safety | Every `/mcp` request needs the token, compared in constant time. The token file is made owner-only. | [src/mcp/auth.rs](../src/mcp/auth.rs) (`authorize` line 74, `ct_eq` line 78), [src/mcp/runtime.rs](../src/mcp/runtime.rs) (`restrict_to_owner` line 120) |
| Host and Origin checks | Security and Safety | Host and Origin must be loopback on every route, which blocks DNS rebinding and cross-site requests. | [src/mcp/auth.rs](../src/mcp/auth.rs) (`host_origin` line 52) |
| Engine-enforced read-only | Security and Safety | SQLite's authorizer and `readonly()` decide what a read or write may do, not a check on the SQL text. | [src/drivers/sqlite/guard.rs](../src/drivers/sqlite/guard.rs) (`policy` line 35, `install_guard` line 66, `run_guarded` line 105) |
| Per-database access | Security and Safety | Hidden databases are invisible to MCP clients. Read-Write is per database and is never saved. | [src/state/mod.rs](../src/state/mod.rs) (`resolve_mcp_db` line 147) |
| Bound parameters | Security and Safety | Row edits pass values as bound parameters. Table and column names are validated and quoted. | [src/drivers/sqlite/edit.rs](../src/drivers/sqlite/edit.rs) (`params_from_iter` line 140) |
| Query time limit | Security and Safety | Each MCP query has a 10-second budget, then SQLite is interrupted. | [src/domain/limits.rs](../src/domain/limits.rs) (`MCP_TIMEOUT` line 12), [src/drivers/sqlite/guard.rs](../src/drivers/sqlite/guard.rs) (`run_guarded`) |
| Audit log | Security and Safety | Each successful MCP write is appended to `mcp-audit.log` with its SQL and row count, not the row data. | [src/mcp/audit.rs](../src/mcp/audit.rs) (`record` line 48), [src/mcp/tools.rs](../src/mcp/tools.rs) (line 299) |

## Topics not used

- **Calling the Claude API or the Agent SDK.** The project makes no model calls, so there is no Messages API, streaming of model output, prompt caching or Batch API use.
- **Model choice, usage and cost.** Nothing picks a model or tracks tokens.
- **Agent loops and subagents.** The app runs no agent. Clients decide what to call.
- **Sampling and the client role.** The server never asks the client's model to generate anything.
- **Skills, plugins and custom slash commands** in Claude Code. The repository has only `CLAUDE.md` and one hook.
- **Structured output (`--json-schema`).** Tool results are JSON text, not a schema-constrained model output.
- **Evals of Claude's answers.** The tests check the server's behavior, not the quality of any model's replies.
- **Legacy SSE and stdio transports.** Only Streamable HTTP is served (see [docs/MCP.md](MCP.md)).

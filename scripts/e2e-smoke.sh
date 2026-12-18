#!/usr/bin/env bash
# End-to-end smoke test: launch the real app (window on a virtual display) with two databases
# and drive its MCP server over HTTP. Needs: python3, curl, Xvfb, and a built app binary.
#
#   cargo build && APP_BIN=path/to/sqlitemcp-studio scripts/e2e-smoke.sh
set -uo pipefail

APP_BIN="${APP_BIN:-${CARGO_TARGET_DIR:-target}/debug/sqlitemcp-studio}"
PORT="${SQLITEMCP_PORT:-38333}"
[ -x "$APP_BIN" ] || { echo "app binary not found: $APP_BIN" >&2; exit 2; }

WORK="$(mktemp -d)"
PIDS=()
cleanup() { for p in "${PIDS[@]}"; do kill "$p" 2>/dev/null; done; rm -rf "$WORK"; }
trap cleanup EXIT

export XDG_DATA_HOME="$WORK/data" XDG_CONFIG_HOME="$WORK/config" XDG_CACHE_HOME="$WORK/cache" HOME="$WORK/home"
export SQLITEMCP_PORT="$PORT" XDG_RUNTIME_DIR="$WORK/run"
mkdir -p "$XDG_DATA_HOME" "$HOME" && mkdir -m 700 "$XDG_RUNTIME_DIR"

# Two project databases; "hidden" has been opted out of MCP in a previous session.
python3 - "$WORK" <<'PY'
import sqlite3, sys, os
work = sys.argv[1]
for name in ("shared", "hidden"):
    c = sqlite3.connect(os.path.join(work, f"{name}.db"))
    c.executescript("CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT); INSERT INTO users (name) VALUES ('ann'), ('bob');")
    c.commit(); c.close()
PY
HIDDEN="$(realpath "$WORK/hidden.db")"
mkdir -p "$XDG_DATA_HOME/dev.sqlitemcp.studio"
printf '{"%s": false}' "$HIDDEN" > "$XDG_DATA_HOME/dev.sqlitemcp.studio/db-access.json"

if [ -z "${DISPLAY:-}" ]; then
  Xvfb :97 -screen 0 1280x800x24 >/dev/null 2>&1 & PIDS+=($!)
  export DISPLAY=:97
  sleep 2
fi
"$APP_BIN" "$WORK/shared.db" "$WORK/hidden.db" >"$WORK/app.log" 2>&1 & PIDS+=($!)

for _ in $(seq 1 60); do curl -fs "http://127.0.0.1:$PORT/health" >/dev/null 2>&1 && break; sleep 1; done
curl -fs "http://127.0.0.1:$PORT/health" >/dev/null || { echo "server did not start"; cat "$WORK/app.log"; exit 1; }

TOKEN="$(cat "$XDG_DATA_HOME/dev.sqlitemcp.studio/mcp-token")"
URL="http://127.0.0.1:$PORT/mcp"
FAILED=0
ok()   { echo "  ok   $1"; }
fail() { echo "  FAIL $1"; FAILED=1; }
expect_eq() { if [ "$2" = "$3" ]; then ok "$1"; else fail "$1 (expected '$3', got '$2')"; fi; }
expect_has() { if printf '%s' "$2" | grep -qF -- "$3"; then ok "$1"; else fail "$1 (missing '$3' in: $2)"; fi; }
expect_lacks() { if printf '%s' "$2" | grep -qF -- "$3"; then fail "$1 (found '$3' in: $2)"; else ok "$1"; fi; }

rpc() { curl -s -X POST "$URL" -H "Authorization: Bearer $TOKEN" -H 'Content-Type: application/json' -d "$1"; }
tool() { # tool <name> <arguments-json> -> tool result text
  rpc "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/call\",\"params\":{\"name\":\"$1\",\"arguments\":$2}}" |
    python3 -c 'import sys,json; r=json.load(sys.stdin)["result"]; print(("ERROR: " if r["isError"] else "")+r["content"][0]["text"])'
}
status() { curl -s -o /dev/null -w '%{http_code}' -X POST "$URL" -d '{}' -H 'Content-Type: application/json' "$@"; }

echo "window"
sleep 3  # the window opens after the MCP server is up
expect_lacks "the window opened" "$(cat "$WORK/app.log")" "Cannot open the window"
kill -0 "${PIDS[-1]}" 2>/dev/null && ok "the app is running" || fail "the app exited"

echo "auth"
expect_eq "no token is rejected" "$(status)" 401
expect_eq "wrong token is rejected" "$(status -H 'Authorization: Bearer nope')" 401
expect_eq "foreign Host is rejected" "$(status -H "Authorization: Bearer $TOKEN" -H 'Host: evil.example')" 403
expect_eq "foreign Origin is rejected" "$(status -H "Authorization: Bearer $TOKEN" -H 'Origin: https://evil.example')" 403

echo "databases"
DBS="$(tool list_databases '{}')"
expect_has "shared database is listed" "$DBS" '"name":"shared"'
expect_lacks "database opted out earlier stays hidden" "$DBS" hidden
expect_has "it starts read-only" "$DBS" '"writable":false'

echo "reading"
expect_has "list_tables" "$(tool list_tables '{}')" '"name":"users"'
expect_has "describe_table" "$(tool describe_table '{"table_name":"users"}')" '"primary_key":["id"]'
expect_has "read_query" "$(tool read_query '{"sql":"SELECT name FROM users ORDER BY id"}')" '"name":"ann"'
expect_has "named database works" "$(tool read_query '{"database":"shared","sql":"SELECT 1 AS one"}')" '"one":1'

echo "hidden database"
H="$(tool read_query '{"database":"hidden","sql":"SELECT * FROM users"}')"
expect_has "hidden database is unknown to clients" "$H" "Unknown database"
expect_lacks "its rows are not returned" "$H" ann

echo "read-only enforcement"
expect_has "write_query refused" "$(tool write_query '{"sql":"DELETE FROM users"}')" "Write access is disabled"
expect_has "DDL refused in read_query" "$(tool read_query '{"sql":"DROP TABLE users"}')" "ERROR"
expect_has "ATTACH refused" "$(tool read_query '{"sql":"ATTACH DATABASE \":memory:\" AS x"}')" "ERROR"
COUNT="$(python3 -c "import sqlite3,sys; print(sqlite3.connect(sys.argv[1]).execute('SELECT COUNT(*) FROM users').fetchone()[0])" "$WORK/shared.db")"
expect_eq "data on disk is untouched" "$COUNT" 2

[ "$FAILED" = 0 ] && echo "all checks passed" || { echo "SOME CHECKS FAILED"; echo "--- app log"; cat "$WORK/app.log"; }
exit "$FAILED"

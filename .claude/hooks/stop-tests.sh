#!/bin/bash
# Stop hook: block "done" while the test suite fails. Runs only when files other than docs have uncommitted changes.
TEST_CMD='make -s test'
input=$(cat)
cd "${CLAUDE_PROJECT_DIR:-.}" || exit 0
git status --porcelain | grep -vE '\.md$|^.. \.claude/' | grep -q . || exit 0
# tests run in Docker: skip (with a warning) rather than block when Docker is not running
if ! docker info >/dev/null 2>&1; then
    jq -n '{systemMessage: "Stop hook skipped the tests: Docker is not running."}'
    exit 0
fi
out=$(bash -c "$TEST_CMD" 2>&1) && exit 0
# drop blank and passing lines (✔ ✓ ok PASS) so the failures fit in 30 lines
fails=$(printf '%s\n' "$out" | grep -vE '^\s*$|^\s*(✔|✓|ok |PASS )' | tail -30)
summary=$(printf '%s\n' "$out" | grep -iE 'fail|error' | tail -1)
# Second stop in a row: let Claude stop (no loop), but tell the user.
if [ "$(printf '%s' "$input" | jq -r '.stop_hook_active // false')" = true ]; then
    jq -n --arg m "Tests still fail after one retry: ${summary:-see the test output}" '{systemMessage: $m}'
    exit 0
fi
printf 'The test suite fails (%s). Fix it (or report the failure plainly) before finishing:\n%s\n' "$TEST_CMD" "$fails" >&2
exit 2

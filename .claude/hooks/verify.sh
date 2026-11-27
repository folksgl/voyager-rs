#!/usr/bin/env bash
# Stop: the CLAUDE.md verify loop, fail-fast, short-format.
INPUT=$(cat)
[ "$(printf '%s' "$INPUT" | jq -r '.stop_hook_active // false')" = "true" ] && exit 0

cd "${CLAUDE_PROJECT_DIR:-.}" || exit 0

fail() {
  {
    printf '%s\n' "$2" | tail -40
    echo "Verify failed at: $1 — fix before finishing."
  } >&2
  exit 2
}

run() {
  local label="$1"; shift
  local out rc
  out=$("$@" 2>&1)
  rc=$?
  [ "$rc" -ne 0 ] && fail "$label" "$out"
}

export CARGO_TARGET_DIR=target/claude
run "cargo fmt --all --check" cargo fmt --all --check
out=$(cargo clippy --workspace --all-targets --message-format short -- -D warnings 2>&1) ||
  fail "cargo clippy --workspace" "$(printf '%s' "$out" | .claude/hooks/clippy-filter.sh)"
run "cargo test --workspace" cargo test --workspace -q
exit 0

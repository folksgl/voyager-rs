#!/usr/bin/env bash
# Stop: the CLAUDE.md verify loop, fail-fast, short-format.
#
# Skipped when nothing that affects the build has changed since its last green run: a
# docs-only turn doesn't pay for a full clippy and test pass. The fingerprint hashes the
# content of every file that can change a build or a test (Rust sources, embedded data,
# manifests, toolchain and lint config, these hooks), the nnue path dependency's crates,
# and the toolchain versions. It's written only after every step passes.
INPUT=$(cat)
[ "$(printf '%s' "$INPUT" | jq -r '.stop_hook_active // false')" = "true" ] && exit 0

cd "${CLAUDE_PROJECT_DIR:-.}" || exit 0

export CARGO_TARGET_DIR=target/claude
STAMP="$CARGO_TARGET_DIR/.verify-green"

fingerprint() {
  {
    rustc -V
    cargo -V
    # -co: tracked and untracked-but-not-ignored, so a new file counts before it is added.
    # A tracked file that was deleted is listed but can't be hashed; the listing still differs.
    git ls-files -co --exclude-standard -z -- crates Cargo.toml Cargo.lock rust-toolchain.toml \
      rustfmt.toml clippy.toml .cargo .claude/hooks | xargs -0 -r sha1sum 2>/dev/null
    if [ -d ../nnue ]; then
      git -C ../nnue ls-files -co --exclude-standard -z -- crates Cargo.toml Cargo.lock |
        (cd ../nnue && xargs -0 -r sha1sum 2>/dev/null)
    fi
  } | sha1sum | cut -d' ' -f1
}

FP=$(fingerprint)
[ -n "$FP" ] && [ -f "$STAMP" ] && [ "$(cat "$STAMP")" = "$FP" ] && exit 0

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

run "cargo fmt --all --check" cargo fmt --all --check
out=$(cargo clippy --workspace --all-targets --message-format short -- -D warnings 2>&1) ||
  fail "cargo clippy --workspace" "$(printf '%s' "$out" | .claude/hooks/clippy-filter.sh)"
run "cargo test --workspace" cargo test --workspace -q

mkdir -p "$CARGO_TARGET_DIR" && printf '%s\n' "$FP" > "$STAMP"
exit 0

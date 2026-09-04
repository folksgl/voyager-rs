#!/usr/bin/env bash
# PostToolBatch: package-scoped clippy over crates touched in the working tree.
# Short-format diagnostics keep the feedback to one line per problem.
cat >/dev/null

cd "${CLAUDE_PROJECT_DIR:-.}" || exit 0

dirs=$(git status --porcelain -uall -- crates/ 2>/dev/null |
  cut -c4- |
  sed 's/.* -> //' |
  grep '\.rs$' |
  cut -d/ -f1,2 |
  sort -u)
[ -z "$dirs" ] && exit 0

failed=0
report=""
for dir in $dirs; do
  manifest="$dir/Cargo.toml"
  [ -f "$manifest" ] || continue
  pkg=$(sed -n 's/^name *= *"\(.*\)"/\1/p' "$manifest" | head -1)
  [ -z "$pkg" ] && continue

  out=$(CARGO_TARGET_DIR=target/claude cargo clippy -q -p "$pkg" --all-targets \
    --message-format short -- -D warnings 2>&1)
  rc=$?
  if [ "$rc" -ne 0 ]; then
    failed=1
    report="$report$out"$'\n'
  fi
done

if [ "$failed" -ne 0 ]; then
  # Report as additionalContext with exit 0: Claude still sees every diagnostic,
  # but the batch is not blocked and the session keeps going.
  printf '%s' "$report" | head -40 | python3 -c '
import json, sys
report = sys.stdin.read()
print(json.dumps({"hookSpecificOutput": {
    "hookEventName": "PostToolBatch",
    "additionalContext": "clippy found problems in the crates just edited:\n\n"
                         + report
                         + "\nFix these before moving on.",
}}))
'
fi
exit 0

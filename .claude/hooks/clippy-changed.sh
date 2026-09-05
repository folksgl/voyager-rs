#!/usr/bin/env bash
# PostToolBatch: clippy over the engine when its sources changed.
# Short-format diagnostics keep the feedback to one line per problem.
cat >/dev/null

cd "${CLAUDE_PROJECT_DIR:-.}" || exit 0

# D-5: the engine is one package. Tool packages, when they exist, are checked by the
# Stop hook's --workspace run rather than here.
git status --porcelain -uall -- crates/voyager 2>/dev/null | grep -q '\.rs$' || exit 0

out=$(CARGO_TARGET_DIR=target/claude cargo clippy -q -p voyager --all-targets \
  --message-format short -- -D warnings 2>&1)
[ $? -eq 0 ] && exit 0

# Report as additionalContext with exit 0: Claude still sees every diagnostic,
# but the batch is not blocked and the session keeps going.
printf '%s' "$out" | head -40 | python3 -c '
import json, sys
report = sys.stdin.read()
print(json.dumps({"hookSpecificOutput": {
    "hookEventName": "PostToolBatch",
    "additionalContext": "clippy found problems in the engine:\n\n"
                         + report
                         + "\nFix these before moving on.",
}}))
'
exit 0

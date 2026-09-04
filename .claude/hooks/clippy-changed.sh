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
  {
    printf '%s\n' "$report" | head -40
    lines=$(printf '%s\n' "$report" | wc -l)
    [ "$lines" -gt 40 ] && echo "… truncated ($lines lines total); re-run cargo clippy for the rest"
  } >&2
  exit 2
fi
exit 0

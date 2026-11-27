#!/usr/bin/env bash
# Filters `cargo clippy --message-format short` output on stdin down to what needs fixing.
#
# Kept: one-line diagnostics (`path:line:col: level: message`) and cargo's own `error:` lines
# (`could not compile`, a broken manifest). Dropped: the multi-line manifest warnings that
# come with every run (the root's deliberately unused `voyager` workspace dependency,
# `../nnue`'s missing `[lints]`) and the magic tables' "constant evaluation is taking a long
# time". If the filter would leave nothing, the raw output passes through, so a failure
# never shows up as an empty report.
raw=$(cat)
kept=$(printf '%s\n' "$raw" \
  | grep -E '^[^ ]+:[0-9]+:[0-9]+: (error|warning)|^error' \
  | grep -v 'constant evaluation is taking a long time')
if [ -n "$kept" ]; then
  printf '%s\n' "$kept"
else
  printf '%s\n' "$raw"
fi

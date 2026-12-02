#!/usr/bin/env bash
# Runs a binary from a fresh copy of itself:
#
#   tools/speed/fresh.sh BIN [ARGS...]
#
# Where the page cache placed a binary's pages decides which cache sets its static tables (the
# 800 KiB rook magic table among them) share with the heap. On 2026-12-02 that alone moved
# `bench` by up to 30% between byte-identical files, and fresh copies of one binary spread over
# about 10% of cycles. A copy per run makes the placement a per-run draw, which a median over
# runs absorbs, rather than a bias that follows one file through a whole A/B.
set -euo pipefail
bin=$1
shift
dir=$(mktemp -d "${TMPDIR:-/tmp}/fresh.XXXXXX")
trap 'rm -rf "$dir"' EXIT
cp "$bin" "$dir/engine"
"$dir/engine" "$@"

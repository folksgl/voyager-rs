#!/usr/bin/env bash
# The speed track's A/B check (D-44, INVARIANT 37), in one command:
#
#   tools/speed/ab.sh BASE_BIN NEW_BIN [RUNS] [-- EXTRA BENCH ARGS]
#
# 1. Waits until the 1-minute load average is below 0.4.
# 2. Runs examples/timing.rs on `BASE_BIN bench` against `NEW_BIN bench`: ABBA order, RUNS timed
#    runs per side (default 9). timing.rs checks that both print the same node count first.
# 3. Runs `perf stat` on each binary's `bench` (3 runs each) and prints the user-space
#    instruction, cycle and branch-miss counts side by side. Instructions retired are
#    deterministic for a fixed binary and a fixed-depth bench, so they show changes far below
#    the ~1% wall-clock noise. They are evidence beside the median, not a replacement for it.
#
# Every run, timed or counted, executes a fresh copy of its binary (tools/speed/fresh.sh): the
# page-cache placement of one file can bias it by several percent, up to 30%. The counts then
# include the wrapper's shell and `cp`, a few million instructions on both sides.
#
# Run it from the repository root. TIMING overrides the timing binary's path (by default the
# hooks' build, target/claude/release/examples/timing).
set -euo pipefail

if [[ $# -lt 2 ]]; then
    echo "usage: $0 BASE_BIN NEW_BIN [RUNS] [-- EXTRA BENCH ARGS]" >&2
    exit 2
fi
base=$1
new=$2
shift 2
runs=9
if [[ $# -gt 0 && $1 != "--" ]]; then
    runs=$1
    shift
fi
[[ $# -gt 0 && $1 == "--" ]] && shift
extra=("$@")
timing=${TIMING:-target/claude/release/examples/timing}

for bin in "$base" "$new" "$timing"; do
    [[ -x $bin ]] || { echo "not an executable: $bin" >&2; exit 2; }
done

until awk '{exit !($1 < 0.4)}' /proc/loadavg; do sleep 5; done

fresh=$(dirname "$0")/fresh.sh
"$timing" --runs "$runs" "$fresh $base bench ${extra[*]}" "$fresh $new bench ${extra[*]}"

events=instructions:u,cycles:u,branch-misses:u
counts() {
    # `perf stat -x,` writes CSV to stderr: value,unit,event,...
    perf stat -r 3 -x, -e "$events" "$fresh" "$1" bench "${extra[@]}" 2>&1 >/dev/null |
        awk -F, '$3 ~ /:u$/ {print $3, $1}'
}
echo
echo "perf stat (mean of 3 runs each):"
join <(counts "$base" | sort) <(counts "$new" | sort) |
    awk '{printf "  %-16s %16.0f %16.0f  %+7.3f%%\n", $1, $2, $3, ($3 - $2) * 100 / $2}'

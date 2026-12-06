#!/usr/bin/env bash
# D-46's human data: one Lichess month sampled into positions, then each labelled by Stockfish.
#
#   tools/strength/build_data.sh MONTH.pgn.zst OUTDIR
#
# Writes OUTDIR/positions.tsv (and positions.tsv.json, its summary) with sample.py, then
# OUTDIR/labels.jsonl (and labels.jsonl.meta.json) with label.py. It can be rerun after a stop:
# a finished sample is kept (its summary is written last), and label.py resumes where it stopped.
# PYTHON overrides the interpreter, by default the training virtualenv's.
set -euo pipefail
[ $# -eq 2 ] || { echo "usage: $0 MONTH.pgn.zst OUTDIR" >&2; exit 2; }
month=$1
out=$2
here=$(cd "$(dirname "$0")" && pwd)
py=${PYTHON:-$here/../../../training/.venv/bin/python}
mkdir -p "$out"
if [ ! -s "$out/positions.tsv.json" ]; then
    "$py" -I "$here/sample.py" "$month" "$out/positions.tsv"
fi
"$py" -I "$here/label.py" "$out/positions.tsv" "$out/labels.jsonl"

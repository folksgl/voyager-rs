#!/usr/bin/env python3
"""Assembles D-46's dataset from sample.py's outputs, reusing the labels already computed.

    assemble.py OUTDIR --part POSITIONS.tsv:LOW-HIGH [--part ...] [--labels LABELS.jsonl ...]

Each part gives its rows whose bucket lies in LOW..HIGH, both included: one month for the buckets
it fills, several months for the top of the range (`sample.py`'s docstring). The parts' ranges must
not overlap, and the ids must be unique.

It writes OUTDIR/positions.tsv and its summary, positions.tsv.json. It then seeds
OUTDIR/labels.jsonl with every record of the given label files whose id is in the dataset. Their
settings (each file's .meta.json) must agree, and they become the dataset's. `label.py` labels the
rest:
    ../training/.venv/bin/python -I tools/strength/label.py OUTDIR/positions.tsv OUTDIR/labels.jsonl
"""

import argparse
import csv
import json
import os
import sys


def part(spec):
    path, _, span = spec.rpartition(":")
    low, _, high = span.partition("-")
    return path, int(low), int(high)


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("out", help="the dataset's directory")
    parser.add_argument("--part", type=part, action="append", required=True,
                        help="POSITIONS.tsv:LOW-HIGH, the buckets it gives")
    parser.add_argument("--labels", action="append", default=[],
                        help="a label.py output to reuse labels from")
    args = parser.parse_args()

    spans = sorted((low, high) for _, low, high in args.part)
    for (_, high), (low, _) in zip(spans, spans[1:]):
        if low <= high:
            sys.exit(f"assemble: the parts' bucket ranges overlap: {spans}")
    os.makedirs(args.out, exist_ok=True)
    positions = os.path.join(args.out, "positions.tsv")
    labels = os.path.join(args.out, "labels.jsonl")
    if os.path.exists(labels):
        sys.exit(f"assemble: {labels} exists: label.py resumes it, assemble.py starts afresh")

    rows, ids, header, parts = [], set(), None, []
    for path, low, high in args.part:
        with open(path, encoding="utf-8") as fh:
            reader = csv.reader(fh, delimiter="\t")
            mine = next(reader)
            if header is None:
                header = mine
            elif mine != header:
                sys.exit(f"assemble: {path} has other columns")
            bucket = header.index("bucket")
            taken = [row for row in reader if low <= int(row[bucket]) <= high]
        for row in taken:
            if row[0] in ids:
                sys.exit(f"assemble: id {row[0]} is in two parts")
            ids.add(row[0])
        rows += taken
        with open(path + ".json", encoding="utf-8") as fh:
            source = json.load(fh)
        parts.append({"positions": path, "buckets": [low, high], "rows": len(taken),
                      "inputs": source.get("inputs") or [{"path": source.get("input"),
                                                          "sha256": source.get("sha256")}],
                      "settings": source["settings"]})
    bucket, game, ply = (header.index(c) for c in ("bucket", "game", "ply"))
    rows.sort(key=lambda row: (int(row[bucket]), row[game], int(row[ply])))
    with open(positions, "w", encoding="utf-8") as out:
        out.write("\t".join(header) + "\n")
        for row in rows:
            out.write("\t".join(row) + "\n")

    counts = {}
    split = header.index("split")
    for row in rows:
        entry = counts.setdefault(int(row[bucket]), {"positions": 0, "hold": 0})
        entry["positions"] += 1
        entry["hold"] += row[split] == "hold"
    with open(positions + ".json", "w", encoding="utf-8") as out:
        json.dump({"parts": parts, "positions": len(rows),
                   "buckets": dict(sorted(counts.items()))}, out, indent=1)

    meta = None
    seeded = 0
    with open(labels, "w", encoding="utf-8") as out:
        for path in args.labels:
            with open(path + ".meta.json", encoding="utf-8") as fh:
                mine = json.load(fh)
            if meta is not None and mine != meta:
                sys.exit(f"assemble: {path} was labelled with other settings")
            meta = mine
            with open(path, encoding="utf-8") as fh:
                for line in fh:
                    try:
                        record = json.loads(line)
                    except ValueError:
                        continue  # a line cut short when a run stopped
                    if record.get("id") in ids:
                        ids.discard(record["id"])  # one record per id
                        out.write(line if line.endswith("\n") else line + "\n")
                        seeded += 1
    if meta is not None:
        with open(labels + ".meta.json", "w", encoding="utf-8") as out:
            json.dump(meta, out, indent=1)
    print(f"assemble: {len(rows):,} positions in {positions}, {seeded:,} already labelled",
          file=sys.stderr)


if __name__ == "__main__":
    main()

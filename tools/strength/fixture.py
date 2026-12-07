#!/usr/bin/env python3
"""Writes `tests/data/strength-fixture.tsv`, the drift check for D-46's table.

It picks `--per-bucket` held-out positions from each bucket that the bucket's level would not
play from the book, so each one exercises the search. For each it records the FEN and Stockfish's
loss for every legal move. For each row of the fitted table it records the level's expected loss
over all the picked positions, computed from Voyager's log exactly as `fit.py` does.
`tests/strength_calibration.rs` searches the positions again with the engine and fails when a
level's expected loss moves by more than its tolerance: a new net or search change has moved the
calibration, and the table needs refitting.

    ../training/.venv/bin/python -I tools/strength/fixture.py DATASET_DIR voyager-BENCH.jsonl \\
        fit-BENCH.json --book crates/voyager/src/search/strength/book.bin --keys DATASET-KEYS.tsv \\
        > crates/voyager/tests/data/strength-fixture.tsv

Rebuild it whenever the table is refitted. Never edit it by hand.
"""

import argparse
import csv
import json
import os
import sys

import numpy as np

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import fit  # noqa: E402

PROMOTIONS = ["", "n", "b", "r", "q"]


def uci(code):
    def square(s):
        return "abcdefgh"[s & 7] + str((s >> 3) + 1)
    return square(code & 63) + square((code >> 6) & 63) + PROMOTIONS[code >> 12]


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("dataset")
    parser.add_argument("log")
    parser.add_argument("fit", help="fit.py's fit-BENCH.json, whose rows the table holds")
    parser.add_argument("--book", required=True)
    parser.add_argument("--keys", required=True)
    parser.add_argument("--per-bucket", type=int, default=20)
    parser.add_argument("--seed", type=int, default=46)
    args = parser.parse_args()

    data, bench = fit.cached(args.dataset, args.log)
    with open(args.fit, encoding="utf-8") as fh:
        rows = json.load(fh)["rows"]
    utility = np.loadtxt(args.log + ".utility.tsv", skiprows=1, dtype=np.float64)
    table = np.empty(2 * fit.INFINITE + 1)
    table[utility[:, 0].astype(np.int64) + fit.INFINITE] = utility[:, 1]
    in_book, _, _ = fit.book_policy(data, args.book, args.keys)

    rng = np.random.default_rng(args.seed)
    picked = []
    for bucket in sorted(set(int(b) for b in data["bucket"])):
        pool = np.flatnonzero((data["bucket"] == bucket) & data["hold"] & ~in_book)
        picked.extend(sorted(rng.choice(pool, size=args.per_bucket, replace=False)))
    mask = np.zeros(len(data["bucket"]), dtype=bool)
    mask[picked] = True
    positions = fit.Positions(data, table, mask)
    # The test reads losses to six decimals: compute the expectations from the same values.
    loss = np.round(positions.loss, 6)

    fens = {}
    wanted = {str(data["id"][i]) for i in positions.index}
    with open(os.path.join(args.dataset, "positions.tsv"), encoding="utf-8") as fh:
        for row in csv.DictReader(fh, delimiter="\t"):
            if row["id"] in wanted:
                fens[row["id"]] = row["fen"]

    print(f"# D-46's drift fixture: tools/strength/fixture.py from Voyager's log at bench {bench},"
          f" {positions.n} held-out positions off the book. Never edit; rebuild with the table.")
    print("kind\tkey\tvalue\tdetail")
    for elo, nodes, temperature in rows:
        p, _ = positions.policy(nodes, temperature * fit.TEMPERATURE_UNIT)
        expected = positions.mean(p * loss)
        print(f"level\t{elo}\t{expected:.6f}\t{nodes} {temperature}")
    codes = data["mcode"][positions.global_moves]
    for i, index in enumerate(positions.index):
        moves = slice(positions.offsets[i], positions.offsets[i] + positions.nmoves[i])
        pairs = " ".join(f"{uci(int(c))}:{x:.6f}" for c, x in zip(codes[moves], loss[moves]))
        print(f"position\t{data['id'][index]}\t{fens[str(data['id'][index])]}\t{pairs}")


if __name__ == "__main__":
    main()

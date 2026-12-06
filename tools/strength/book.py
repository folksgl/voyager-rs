#!/usr/bin/env python3
"""Chooses and packs D-46's strength book: what Lichess Rapid players of each rating play in
common opening positions.

Input: `examples/strength_book.rs count`'s records (key, bucket, move, count per bucket) and its
`.json` summary. For each 100-point bucket a position enters the book when the bucket's players
reached it at least `--min` times. A bucket short of games (the top of the range) pools its
neighbours, a pair at a time (100 points either side, then 200, ...) up to `--reach` pairs, until
the pool reaches `--min`. The book plays the pool's moves in the proportions its players chose
them, each move's weight `round(255 * count / top count)`; a move under 1/510 of the top one
drops out.

    book.py explore CANDIDATES.bin KEYS.tsv DATASET_DIR    coverage and size over a grid
    book.py pack CANDIDATES.bin OUT.bin [--min N] [--reach R]

`explore` prints, for each (min, reach), the book's size and the share of the dataset's positions
it covers, by bucket and phase. KEYS.tsv is `strength_book keys` over the dataset's positions.

**The packed format** (little-endian), read by `search::strength::book`:

    magic "VOYBOOK1"; fingerprint u64 (the start position's key, D-11);
    low u32 (800), step u32 (100), buckets u32 (19), plies u32;
    positions u32 P, blob bytes u32, min u32, reach u32;
    keys u64 x P, ascending; offsets u32 x (P + 1) into the blob;
    blob, per position: moves u8 m, buckets u32 mask (bit b: bucket b plays here),
        moves u16 x m (from | to << 6 | promotion << 12), then for each bucket in the mask,
        lowest first, weights u8 x m.
"""

import argparse
import csv
import json
import os
import struct
import sys

import numpy as np

RECORD = np.dtype([("key", "<u8"), ("bucket", "u1"), ("move", "<u2"), ("count", "<u4")])
MAGIC = b"VOYBOOK1"
HEADER = struct.Struct("<8sQ8I")
LOW, STEP, BUCKETS = 800, 100, 19
PIECE_VALUES = {"n": 3, "b": 3, "r": 5, "q": 9}


def load(path):
    """The candidate records and the summary beside them."""
    with open(path + ".json", encoding="utf-8") as fh:
        summary = json.load(fh)
    return np.fromfile(path, dtype=RECORD), summary


class Book:
    """A chosen book: the positions in it and, per bucket, the weights of their moves.

    `keys` is ascending. `radius[i, b]` is the pooling radius of position i for bucket b, or -1
    when bucket b doesn't play there. Position i's moves are `move[start[i]:start[i + 1]]`, and
    `weight[j, b]` is move j's weight for bucket b (0 where b doesn't play)."""

    def __init__(self, records, minimum, reach):
        keys, position = np.unique(records["key"], return_inverse=True)
        totals = np.zeros((len(keys), BUCKETS), dtype=np.int64)
        np.add.at(totals, (position, records["bucket"]), records["count"])
        cumulative = np.concatenate([np.zeros((len(keys), 1), dtype=np.int64),
                                     np.cumsum(totals, axis=1)], axis=1)
        radius = np.full((len(keys), BUCKETS), -1, dtype=np.int64)
        for b in range(BUCKETS):
            for r in range(reach, -1, -1):
                lo, hi = max(0, b - r), min(BUCKETS - 1, b + r)
                radius[cumulative[:, hi + 1] - cumulative[:, lo] >= minimum, b] = r
        in_book = (radius >= 0).any(axis=1)
        renumber = np.cumsum(in_book) - 1
        self.keys = keys[in_book]
        self.radius = radius[in_book]

        keep = in_book[position]
        rec, pos = records[keep], renumber[position[keep]]
        pairs, pair_index = np.unique(pos.astype(np.int64) << 16 | rec["move"],
                                      return_inverse=True)
        counts = np.zeros((len(pairs), BUCKETS), dtype=np.int64)
        np.add.at(counts, (pair_index, rec["bucket"]), rec["count"])
        cum = np.concatenate([np.zeros((len(pairs), 1), dtype=np.int64),
                              np.cumsum(counts, axis=1)], axis=1)
        owner = pairs >> 16
        start = np.searchsorted(owner, np.arange(len(self.keys) + 1))
        weight = np.zeros((len(pairs), BUCKETS), dtype=np.uint8)
        rows = np.arange(len(pairs))
        for b in range(BUCKETS):
            r = self.radius[owner, b]
            lo = np.maximum(0, b - np.maximum(r, 0))
            hi = np.minimum(BUCKETS - 1, b + np.maximum(r, 0))
            pooled = cum[rows, hi + 1] - cum[rows, lo]
            top = np.maximum.reduceat(pooled, start[:-1])
            w = np.rint(255 * pooled / np.maximum(1, top[owner]))
            weight[:, b] = np.where(r >= 0, w, 0).astype(np.uint8)
        used = (weight > 0).any(axis=1)
        self.move = (pairs & 0xFFFF).astype(np.uint16)[used]
        self.weight = weight[used]
        self.start = np.searchsorted(owner[used], np.arange(len(self.keys) + 1))

    def size(self):
        """The packed book's bytes."""
        m = np.diff(self.start)
        playing = (self.radius >= 0).sum(axis=1)
        return HEADER.size + 12 * len(self.keys) + 4 + int((5 + 2 * m + playing * m).sum())

    def plays(self, keys, buckets):
        """For each (key, bucket index), whether the book plays there."""
        i = np.searchsorted(self.keys, keys)
        found = (i < len(self.keys)) & (self.keys[np.minimum(i, len(self.keys) - 1)] == keys)
        return found & (self.radius[np.minimum(i, len(self.keys) - 1), buckets] >= 0)


def pack(path, summary, plies, minimum, reach, book):
    blob = bytearray()
    offsets = [0]
    for i in range(len(book.keys)):
        moves = book.move[book.start[i]:book.start[i + 1]]
        playing = np.flatnonzero(book.radius[i] >= 0)
        blob += struct.pack("<BI", len(moves), sum(1 << int(b) for b in playing))
        blob += moves.astype("<u2").tobytes()
        for b in playing:
            blob += book.weight[book.start[i]:book.start[i + 1], b].tobytes()
        offsets.append(len(blob))
    fingerprint = int(summary["startpos_key"], 16)
    with open(path, "wb") as out:
        out.write(HEADER.pack(MAGIC, fingerprint, LOW, STEP, BUCKETS, plies, len(book.keys),
                              len(blob), minimum, reach))
        out.write(book.keys.astype("<u8").tobytes())
        out.write(np.array(offsets, dtype="<u4").tobytes())
        out.write(bytes(blob))


def read(path):
    """A packed book as {key: (moves, {bucket: weights})}, and its header."""
    data = open(path, "rb").read()
    magic, fingerprint, low, step, buckets, plies, count, blob_len, minimum, reach = \
        HEADER.unpack_from(data)
    if magic != MAGIC:
        sys.exit(f"book: {path} isn't a strength book")
    at = HEADER.size
    keys = np.frombuffer(data, dtype="<u8", count=count, offset=at)
    at += 8 * count
    offsets = np.frombuffer(data, dtype="<u4", count=count + 1, offset=at)
    at += 4 * (count + 1)
    blob = data[at:at + blob_len]
    book = {}
    for i, key in enumerate(keys):
        rec = blob[offsets[i]:offsets[i + 1]]
        m, mask = struct.unpack_from("<BI", rec)
        moves = np.frombuffer(rec, dtype="<u2", count=m, offset=5)
        weights, row = {}, 5 + 2 * m
        for b in range(buckets):
            if mask >> b & 1:
                weights[low + step * b] = np.frombuffer(rec, dtype=np.uint8, count=m, offset=row)
                row += m
        book[int(key)] = (moves, weights)
    header = {"fingerprint": f"{fingerprint:016x}", "low": low, "step": step, "buckets": buckets,
              "plies": plies, "positions": count, "min": minimum, "reach": reach}
    return book, header


def uci_code(uci):
    """A UCI move's book code."""
    square = lambda s: (ord(s[0]) - 97) + 8 * (int(s[1]) - 1)  # noqa: E731
    promotion = {"": 0, "n": 1, "b": 2, "r": 3, "q": 4}[uci[4:]]
    return square(uci[:2]) | square(uci[2:4]) << 6 | promotion << 12


def phase_of(fen, ply):
    """fit.py's phases: opening before ply 20, endgame at 26 points of material or less."""
    if ply < 20:
        return 0
    material = sum(PIECE_VALUES.get(c.lower(), 0) for c in fen.split()[0])
    return 2 if material <= 26 else 1


def explore(args):
    records, summary = load(args.candidates)
    keys_of = {}
    with open(args.keys, encoding="utf-8") as fh:
        for row in csv.DictReader(fh, delimiter="\t"):
            keys_of[row["id"]] = int(row["key"], 16)
    positions = []
    with open(os.path.join(args.dataset, "positions.tsv"), encoding="utf-8") as fh:
        for row in csv.DictReader(fh, delimiter="\t"):
            positions.append((keys_of[row["id"]], (int(row["bucket"]) - LOW) // STEP,
                              row["split"] == "hold", phase_of(row["fen"], int(row["ply"])),
                              int(row["ply"])))
    print(f"book: {len(records):,} records, {len(positions):,} dataset positions",
          file=sys.stderr)
    print("| min | reach | positions | size (MiB) | covered, ply 10–19, by bucket 800 … 2600 |")
    print("| --- | --- | --- | --- | --- |")
    keys = np.array([p[0] for p in positions], dtype=np.uint64)
    buckets = np.array([p[1] for p in positions])
    opening = np.array([p[3] == 0 for p in positions])
    for minimum in args.min:
        for reach in args.reach:
            book = Book(records, minimum, reach)
            plays = book.plays(keys, buckets)
            cells = " ".join(f"{plays[opening & (buckets == b)].mean():.0%}"
                             for b in range(BUCKETS))
            print(f"| {minimum} | {reach} | {len(book.keys):,} | {book.size() / 2**20:.2f} | "
                  f"{cells} |", flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    sub = parser.add_subparsers(dest="command", required=True)
    e = sub.add_parser("explore")
    e.add_argument("candidates")
    e.add_argument("keys")
    e.add_argument("dataset")
    e.add_argument("--min", type=int, nargs="+", default=[20, 50, 100, 200])
    e.add_argument("--reach", type=int, nargs="+", default=[0, 1, 2, 3])
    p = sub.add_parser("pack")
    p.add_argument("candidates")
    p.add_argument("out")
    p.add_argument("--min", type=int, default=50)
    p.add_argument("--reach", type=int, default=2)
    p.add_argument("--plies", type=int, default=24, help="the plies book_games.py kept")
    args = parser.parse_args()
    if args.command == "explore":
        explore(args)
    else:
        records, summary = load(args.candidates)
        book = Book(records, args.min, args.reach)
        pack(args.out, summary, args.plies, args.min, args.reach, book)
        print(f"book: {len(book.keys):,} positions, {os.path.getsize(args.out):,} bytes, "
              f"in {args.out}", file=sys.stderr)


if __name__ == "__main__":
    main()

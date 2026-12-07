#!/usr/bin/env python3
"""Chooses and packs D-46's strength book: what Lichess Rapid players of each rating play in
common opening positions.

Input: `examples/strength_book.rs count`'s records (key, bucket, move, count per 100-point
bucket) and its `.json` summary. The book pools the buckets into rating groups (`--groups`, the
lowest rating of each; the last runs to 2699): move choice changes slowly with rating, and a
group's games are many more than a bucket's. A position enters a group's book when the group's
players reached it at least `--min` times. The book plays the moves they chose there in the
proportions they chose them, each move's weight `round(255 * count / top count)`; a move under
1/510 of the top one drops out.

    book.py explore CANDIDATES.bin KEYS.tsv DATASET_DIR    size and coverage over a grid
    book.py pack CANDIDATES.bin OUT.bin [--min N] [--groups R ...]

`explore` prints, for each `--min`, the book's size and, per group, the share of all opening
moves (the first 24 plies of every game) it would play and the share of the dataset's positions
from ply 10 to 19 it covers. KEYS.tsv is `strength_book keys` over the dataset's positions.

**The packed format** (little-endian), read by `search::strength::book`:

    magic "VOYBOOK2"; fingerprint u64 (the start position's key, D-11);
    plies u32, positions u32 P, blob bytes u32, min u32, groups u32 G;
    group boundaries u32 x (G + 1): group g holds ratings from bound[g] to bound[g + 1] - 1;
    keys u64 x P, ascending; offsets u32 x (P + 1) into the blob;
    blob, per position: moves u8 m, groups u32 mask (bit g: group g plays here),
        moves u16 x m (from | to << 6 | promotion << 12), then for each group in the mask,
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
MAGIC = b"VOYBOOK2"
HEADER = struct.Struct("<8sQ5I")
LOW, STEP, BUCKETS = 800, 100, 19
TOP = LOW + STEP * BUCKETS  # 2700: the last group's end
GROUPS = [800, 1100, 1400, 1700, 2000, 2300]


def load(path):
    """The candidate records and the summary beside them."""
    with open(path + ".json", encoding="utf-8") as fh:
        summary = json.load(fh)
    return np.fromfile(path, dtype=RECORD), summary


def group_of_bucket(groups):
    """Each bucket index's group index."""
    ratings = LOW + STEP * np.arange(BUCKETS)
    return np.searchsorted(np.array(groups), ratings, side="right") - 1


class Book:
    """A chosen book.

    `keys` is ascending. `plays[i, g]` says whether group g plays at position i. Position i's
    moves are `move[start[i]:start[i + 1]]`, and `weight[j, g]` is move j's weight for group g
    (0 where g doesn't play)."""

    def __init__(self, records, minimum, groups):
        self.groups = list(groups)
        G = len(groups)
        group = group_of_bucket(groups)[records["bucket"]]
        keys, position = np.unique(records["key"], return_inverse=True)
        totals = np.zeros((len(keys), G), dtype=np.int64)
        np.add.at(totals, (position, group), records["count"])
        plays = totals >= minimum
        in_book = plays.any(axis=1)
        renumber = np.cumsum(in_book) - 1
        self.keys = keys[in_book]
        self.plays = plays[in_book]
        self.totals = totals[in_book]

        keep = in_book[position]
        pos, move = renumber[position[keep]], records["move"][keep]
        pairs, pair_index = np.unique(pos.astype(np.int64) << 16 | move, return_inverse=True)
        counts = np.zeros((len(pairs), G), dtype=np.int64)
        np.add.at(counts, (pair_index, group[keep]), records["count"][keep])
        owner = pairs >> 16
        start = np.searchsorted(owner, np.arange(len(self.keys) + 1))
        top = np.maximum.reduceat(counts, start[:-1], axis=0)
        weight = np.rint(255 * counts / np.maximum(1, top[owner]))
        weight = np.where(self.plays[owner], weight, 0).astype(np.uint8)
        used = (weight > 0).any(axis=1)
        self.move = (pairs & 0xFFFF).astype(np.uint16)[used]
        self.weight = weight[used]
        self.start = np.searchsorted(owner[used], np.arange(len(self.keys) + 1))

    def size(self):
        """The packed book's bytes."""
        m = np.diff(self.start)
        rows = self.plays.sum(axis=1)
        return (HEADER.size + 4 * (len(self.groups) + 1) + 12 * len(self.keys) + 4
                + int((5 + 2 * m + rows * m).sum()))

    def covers(self, keys, buckets):
        """For each (key, bucket index), whether the book plays there."""
        g = group_of_bucket(self.groups)[buckets]
        i = np.minimum(np.searchsorted(self.keys, keys), len(self.keys) - 1)
        return (self.keys[i] == keys) & self.plays[i, g]


def pack(path, summary, plies, minimum, book):
    blob = bytearray()
    offsets = [0]
    for i in range(len(book.keys)):
        rows = slice(book.start[i], book.start[i + 1])
        playing = np.flatnonzero(book.plays[i])
        blob += struct.pack("<BI", rows.stop - rows.start, sum(1 << int(g) for g in playing))
        blob += book.move[rows].astype("<u2").tobytes()
        for g in playing:
            blob += book.weight[rows, g].tobytes()
        offsets.append(len(blob))
    fingerprint = int(summary["startpos_key"], 16)
    bounds = book.groups + [TOP]
    with open(path, "wb") as out:
        out.write(HEADER.pack(MAGIC, fingerprint, plies, len(book.keys), len(blob), minimum,
                              len(book.groups)))
        out.write(np.array(bounds, dtype="<u4").tobytes())
        out.write(book.keys.astype("<u8").tobytes())
        out.write(np.array(offsets, dtype="<u4").tobytes())
        out.write(bytes(blob))


def read(path):
    """A packed book as {key: (moves, {group floor: weights})}, and its header."""
    with open(path, "rb") as fh:
        data = fh.read()
    magic, fingerprint, plies, count, blob_len, minimum, groups = HEADER.unpack_from(data)
    if magic != MAGIC:
        sys.exit(f"book: {path} isn't a strength book")
    at = HEADER.size
    bounds = [int(b) for b in np.frombuffer(data, dtype="<u4", count=groups + 1, offset=at)]
    at += 4 * (groups + 1)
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
        for g in range(groups):
            if mask >> g & 1:
                weights[bounds[g]] = np.frombuffer(rec, dtype=np.uint8, count=m, offset=row)
                row += m
        book[int(key)] = (moves, weights)
    header = {"fingerprint": f"{fingerprint:016x}", "plies": plies, "positions": count,
              "min": minimum, "bounds": bounds}
    return book, header


def group_floor(bounds, rating):
    """The floor of the group a rating falls in, or None outside the book's range."""
    for lo, hi in zip(bounds, bounds[1:]):
        if lo <= rating < hi:
            return lo
    return None


def uci_code(uci):
    """A UCI move's book code."""
    def square(s):
        return (ord(s[0]) - 97) + 8 * (int(s[1]) - 1)
    promotion = {"": 0, "n": 1, "b": 2, "r": 3, "q": 4}[uci[4:]]
    return square(uci[:2]) | square(uci[2:4]) << 6 | promotion << 12


def explore(args):
    records, summary = load(args.candidates)
    observed = np.array(summary["bucket_observations"], dtype=np.int64)
    keys_of = {}
    with open(args.keys, encoding="utf-8") as fh:
        for row in csv.DictReader(fh, delimiter="\t"):
            keys_of[row["id"]] = int(row["key"], 16)
    keys, buckets, opening = [], [], []
    with open(os.path.join(args.dataset, "positions.tsv"), encoding="utf-8") as fh:
        for row in csv.DictReader(fh, delimiter="\t"):
            keys.append(keys_of[row["id"]])
            buckets.append((int(row["bucket"]) - LOW) // STEP)
            opening.append(int(row["ply"]) < 20)
    keys = np.array(keys, dtype=np.uint64)
    buckets, opening = np.array(buckets), np.array(opening)
    group = group_of_bucket(args.groups)
    group_observed = np.bincount(group, weights=observed, minlength=len(args.groups))
    print(f"book: {len(records):,} records, groups {args.groups}", file=sys.stderr)
    names = " / ".join(str(g) for g in args.groups)
    print(f"| min | positions | size (MiB) | opening moves from the book ({names}) "
          f"| dataset ply 10–19 covered ({names}) |")
    print("| --- | --- | --- | --- | --- |")
    for minimum in args.min:
        book = Book(records, minimum, args.groups)
        played = (book.totals * book.plays).sum(axis=0) / group_observed
        covered = book.covers(keys, buckets)
        cover = [covered[opening & (group[buckets] == g)].mean() for g in range(len(args.groups))]
        print(f"| {minimum} | {len(book.keys):,} | {book.size() / 2**20:.2f} | "
              + " / ".join(f"{x:.0%}" for x in played) + " | "
              + " / ".join(f"{x:.0%}" for x in cover) + " |", flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    sub = parser.add_subparsers(dest="command", required=True)
    e = sub.add_parser("explore")
    e.add_argument("candidates")
    e.add_argument("keys")
    e.add_argument("dataset")
    e.add_argument("--min", type=int, nargs="+", default=[100, 200, 400, 800, 1600])
    e.add_argument("--groups", type=int, nargs="+", default=GROUPS)
    p = sub.add_parser("pack")
    p.add_argument("candidates")
    p.add_argument("out")
    p.add_argument("--min", type=int, default=400)
    p.add_argument("--groups", type=int, nargs="+", default=GROUPS)
    p.add_argument("--plies", type=int, default=24, help="the plies book_games.py kept")
    args = parser.parse_args()
    if args.groups != sorted(set(args.groups)) or args.groups[0] != LOW or len(args.groups) > 32:
        sys.exit("book: --groups must rise from 800, at most 32 of them")
    if args.command == "explore":
        explore(args)
    else:
        records, summary = load(args.candidates)
        book = Book(records, args.min, args.groups)
        pack(args.out, summary, args.plies, args.min, book)
        print(f"book: {len(book.keys):,} positions, {os.path.getsize(args.out):,} bytes, "
              f"in {args.out}", file=sys.stderr)


if __name__ == "__main__":
    main()

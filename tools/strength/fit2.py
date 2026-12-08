#!/usr/bin/env python3
"""Fits D-46's strength table v2: rows every 50 points, matched in human win-probability units.

Calibration v2, Phase 2. fit.py made the 1.1.0 table: one row per 100-point bucket, each matched to
its humans' mean loss in Stockfish's expected score. This keeps fit.py's level (a node budget and a
temperature, D-46's replay rule) and its matching (tau set so the policy's mean loss equals the
humans'), and changes four things:

1. **Units.** A move's loss is measured in the win probability of players of the row's rating
   (`units.py`: W(x, rating, plies), fitted to Lichess's analysed games), in the frame Phase 1
   checked against results: loss = W(-x_move) - W(-x_best) for the side to move after the move.
   Stockfish's WDL calls anything past about two pawns decided; a player rated 800 who is three
   pawns up scores about 55%. Matching in Stockfish's units let the low levels lose almost nothing
   for moves people lose with, and overstated loss gaps between ratings by about 1.4x.
2. **Rows every 50 points, from a continuous target.** For row R, the humans' target is a local
   linear kernel estimate over exact ratings (Gaussian, --bandwidth 50), from every labelled
   position, so a row borrows strength from its neighbours without the 100-point buckets' steps
   and the top of the range isn't biased toward the bulk below it. Voyager's side is measured on
   the same weights over the logged subset: the positions humans of rating R actually faced. The
   targets are made non-increasing in rating (weighted isotonic regression).
3. **Budgets that change smoothly.** Each row's budget is chosen as fit.py does (the cheapest
   within one standard error of the most human-like), then made non-decreasing and allowed to
   rise by at most one grid step (half a power of two) per row, tau re-matched. 1.1.0 jumped from
   92k to 262k nodes between two rows, and the ladder saw +432 there.
4. **Result-independent sampling.** The sample's established-player filter no longer depends on
   the game's result (sample.py).

Inputs, in DATA (README.md, "Calibration v2"):
    positions.tsv        sample.py's sample (every position)
    labels-*.jsonl       label.py's labels, in parts
    log-*.jsonl          examples/strength_log over log-positions.tsv (a subset), in parts,
                         with each part's .utility.tsv
    keys.tsv             `strength_book keys` over positions.tsv (with --book)

    ../training/.venv/bin/python -I tools/strength/fit2.py DATA UNITS.json \\
        --book crates/voyager/src/search/strength/book.bin --keys DATA/keys.tsv > DATA/fit2.md
writes DATA/fit2.json (the rows and the report's numbers) and prints the report and the Rust
TABLE rows. The first run caches the joined data as DATA/fit2-cache.npz.

`--units stockfish` matches in Stockfish's expected score instead, as fit.py did, with the rest of
v2 (rows, target, budgets, sample) unchanged; `--out NAME` names the outputs. The two differ most
at the ends: matched in human units, the low rows lose less than their humans in Stockfish's
units and the top rows more. Which one tracks results is for the anchor games to say
(anchor_games.py), not the units model: the first anchor run found 1.1.0, matched in Stockfish's
units, about right at the bottom and too weak at the top.
"""

import argparse
import csv
import glob
import json
import math
import os
import sys
import time

import numpy as np

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import book as strength_book  # noqa: E402
from fit import (INFINITE, PHASES, TAU_HIGH, TAU_LOW, TEMPERATURE_UNIT, Positions,  # noqa: E402
                 budget_grid, phase_of)
from units import CLIP, load_units, win_probability  # noqa: E402

ROWS = list(range(800, 2601, 50))


def score_of(move):
    """A label's score for the mover, in centipawns, a mate counting as CLIP."""
    if "mate" in move:
        return CLIP if move["mate"] > 0 else -CLIP
    return max(-CLIP, min(CLIP, move["cp"]))


def expected(move):
    return (move["w"] + move["d"] / 2) / 1000


def load(data_dir):
    """Every position's human-side numbers, and the logged subset's search log joined with its
    labels (fit.py's layout, with each move's score beside its Stockfish loss)."""
    start = time.time()
    rows = {}
    with open(os.path.join(data_dir, "positions.tsv"), encoding="utf-8") as fh:
        for r in csv.DictReader(fh, delimiter="\t"):
            rows[r["id"]] = (int(r["elo"]), int(r["ply"]), r["split"] == "hold", r["move"],
                             phase_of(r["fen"], int(r["ply"])))
    logged = set()
    log_paths = sorted(p for p in glob.glob(os.path.join(data_dir, "log-[0-9]*.jsonl")))
    for path in log_paths:
        with open(path, encoding="utf-8") as fh:
            next(fh)
            for line in fh:
                if line.endswith("]]]}\n"):
                    logged.add(line[7:line.index('"', 7)])
    print(f"fit2: {len(rows):,} positions, {len(logged):,} logged, {time.time() - start:.0f} s",
          file=sys.stderr, flush=True)

    human = {k: [] for k in ("id", "elo", "ply", "hold", "phase", "xb", "xh", "sfh")}
    moves_of = {}
    for path in sorted(glob.glob(os.path.join(data_dir, "labels-[0-9]*.jsonl"))):
        with open(path, encoding="utf-8") as fh:
            for line in fh:
                try:
                    record = json.loads(line)
                except ValueError:
                    continue  # a line cut short
                pid = record["id"]
                if pid not in rows or record.get("incomplete"):
                    continue
                elo, ply, hold, played, phase = rows[pid]
                by_move = {m["move"]: m for m in record["moves"]}
                if played not in by_move:
                    continue
                best = max(record["moves"], key=lambda m: (score_of(m), expected(m)))
                for key, value in (("id", pid), ("elo", elo), ("ply", ply), ("hold", hold),
                                   ("phase", phase), ("xb", score_of(best)),
                                   ("xh", score_of(by_move[played])),
                                   ("sfh", max(expected(m) for m in record["moves"]) - expected(by_move[played]))):
                    human[key].append(value)
                if pid in logged:  # compact: about 2 GB for a million positions
                    moves_of[pid] = (tuple(by_move),
                                     np.array([expected(m) for m in by_move.values()], dtype=np.float32),
                                     np.array([score_of(m) for m in by_move.values()], dtype=np.int16))
    print(f"fit2: {len(human['id']):,} labelled, {time.time() - start:.0f} s", file=sys.stderr, flush=True)

    cols = {k: [] for k in ("id", "bucket", "hold", "elo", "ply", "phase", "nmoves", "human", "icount")}
    loss, xs, codes, inodes, idepth, scores = [], [], [], [], [], []
    header = None
    for path in log_paths:
        with open(path, encoding="utf-8") as fh:
            header = json.loads(next(fh))
            for line in fh:
                if not line.endswith("]]]}\n"):
                    continue
                record = json.loads(line)
                pid = record["id"]
                if pid not in moves_of:
                    continue
                (labelled, exp, score), moves = moves_of.pop(pid), record["moves"]
                slot = {m: i for i, m in enumerate(labelled)}
                if len(moves) != len(slot) or any(m not in slot for m in moves):
                    continue
                elo, ply, hold, played, phase = rows[pid]
                order = np.array([slot[m] for m in moves])
                loss.append((exp.max() - exp[order]).astype(np.float32))
                xs.append(score[order])
                codes.append(np.array([strength_book.uci_code(m) for m in moves], dtype=np.uint16))
                for depth, nodes, _ in record["iterations"]:
                    idepth.append(depth)
                    inodes.append(nodes)
                scores.append(np.array([it for _, _, it in record["iterations"]], dtype=np.int16).ravel())
                for key, value in (("id", pid), ("bucket", elo // 100 * 100), ("hold", hold), ("elo", elo),
                                   ("ply", ply), ("phase", phase), ("nmoves", len(moves)),
                                   ("human", moves.index(played)), ("icount", len(record["iterations"]))):
                    cols[key].append(value)
    print(f"fit2: {len(cols['id']):,} logged and labelled, {time.time() - start:.0f} s", file=sys.stderr, flush=True)
    out = {f"h_{k}": np.array(v) for k, v in human.items()}
    out.update({k: np.array(v) for k, v in cols.items()})
    out["loss"] = np.concatenate(loss)
    out["x"] = np.concatenate(xs)
    out["mcode"] = np.concatenate(codes)
    out["inodes"] = np.array(inodes, dtype=np.int64)
    out["idepth"] = np.array(idepth, dtype=np.int16)
    out["scores"] = np.concatenate(scores)
    out["header"] = np.array(json.dumps(header))
    return out


def cached(data_dir):
    cache = os.path.join(data_dir, "fit2-cache.npz")
    sources = glob.glob(os.path.join(data_dir, "labels-[0-9]*.jsonl")) + \
        glob.glob(os.path.join(data_dir, "log-[0-9]*.jsonl")) + [os.path.join(data_dir, "positions.tsv")]
    if os.path.exists(cache) and all(os.path.getmtime(cache) > os.path.getmtime(s) for s in sources):
        with np.load(cache) as found:
            return {k: found[k] for k in found.files}
    data = load(data_dir)
    np.savez(cache, **data)
    return data


def local_linear(elo, centre, bandwidth):
    """Local linear kernel regression's equivalent weights at `centre` (they sum to 1)."""
    d = elo - centre
    w = np.exp(-0.5 * (d / bandwidth) ** 2)
    s0, s1, s2 = w.sum(), (w * d).sum(), (w * d * d).sum()
    return w * (s2 - d * s1) / (s0 * s2 - s1 * s1)


class Row(Positions):
    """fit.py's positions, with each move's loss in one rating's win-probability units and the
    means taken with weights."""

    def __init__(self, data, utility, mask, units, rating, weights):
        super().__init__(data, utility, mask)
        self.sf_loss = self.loss
        self.weights = weights / weights.sum()
        if units is None:  # Stockfish's expected score, as fit.py
            return
        after = np.repeat(data["ply"][self.index] + 1, self.nmoves)
        x = data["x"][self.global_moves].astype(float)
        xb = np.repeat(np.maximum.reduceat(x, self.offsets), self.nmoves)
        self.loss = (win_probability(units, -x, rating, after) - win_probability(units, -xb, rating, after))

    def mean(self, values):
        return float(np.add.reduceat(values, self.offsets) @ self.weights)

    def human_loss(self):
        return float(self.loss[self.human] @ self.weights)

    def match(self, budget, tau):
        _, log_p = self.policy(budget, tau)
        played = log_p[self.human]
        mean = float(played @ self.weights)
        n_eff = 1 / float((self.weights ** 2).sum())
        return mean, float(math.sqrt(max(float(((played - mean) ** 2) @ self.weights), 0) / n_eff))


def matched_tau(row, budget, target):
    low, high = math.log(TAU_LOW), math.log(TAU_HIGH)
    if row.policy_loss(budget, TAU_LOW) > target or row.policy_loss(budget, TAU_HIGH) < target:
        return None
    for _ in range(32):
        mid = (low + high) / 2
        if row.policy_loss(budget, math.exp(mid)) < target:
            low = mid
        else:
            high = mid
    return math.exp((low + high) / 2)


def isotonic_decreasing(values, weights):
    blocks = []
    for v, w in zip(values, weights):
        blocks.append([v, w, 1])
        while len(blocks) > 1 and blocks[-2][0] <= blocks[-1][0]:
            v2, w2, n2 = blocks.pop()
            v1, w1, n1 = blocks.pop()
            blocks.append([(v1 * w1 + v2 * w2) / (w1 + w2), w1 + w2, n1 + n2])
    return np.concatenate([[v] * n for v, _, n in blocks])


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("data", help="the v2 data directory")
    parser.add_argument("units", help="units.py fit's output")
    parser.add_argument("--book", help="the packed strength book")
    parser.add_argument("--keys", help="strength_book keys over DATA/positions.tsv")
    parser.add_argument("--bandwidth", type=float, default=50.0)
    parser.add_argument("--rows", default="800:2600:50")
    parser.add_argument("--units", dest="unit_kind", choices=("human", "stockfish"), default="human")
    parser.add_argument("--out", default="fit2", help="the JSON's name in DATA, without .json")
    args = parser.parse_args()
    low, high, step = (int(v) for v in args.rows.split(":"))
    rows = list(range(low, high + 1, step))
    start = time.time()
    data = cached(args.data)
    units = load_units(args.units) if args.unit_kind == "human" else None
    header = json.loads(str(data["header"]))
    utility_path = sorted(glob.glob(os.path.join(args.data, "log-[0-9]*.jsonl.utility.tsv")))[0]
    utility = np.loadtxt(utility_path, skiprows=1, dtype=np.float64)
    table = np.empty(2 * INFINITE + 1)
    table[(utility[:, 0].astype(np.int64) + INFINITE)] = utility[:, 1]
    grid = [b for b in budget_grid() if b <= header["nodes"]]

    in_book = np.zeros(len(data["id"]), dtype=bool)
    h_in_book = np.zeros(len(data["h_id"]), dtype=bool)
    book_probability = np.zeros(len(data["loss"]))
    if args.book:
        from fit import book_policy
        in_book, book_probability, _ = book_policy(data, args.book, args.keys)
        book, bheader = strength_book.read(args.book)
        keys = {}
        with open(args.keys, encoding="utf-8") as fh:
            for r in csv.DictReader(fh, delimiter="\t"):
                keys[r["id"]] = int(r["key"], 16)
        for i, (pid, elo) in enumerate(zip(data["h_id"], data["h_elo"])):
            entry = book.get(keys.get(str(pid), -1))
            h_in_book[i] = entry is not None and strength_book.group_floor(bheader["bounds"], int(elo) // 100 * 100) in entry[1]
    print(f"fit2: loaded in {time.time() - start:.0f} s; {h_in_book.mean():.1%} of positions in the book",
          file=sys.stderr, flush=True)

    # The humans' targets, every row, off the book, train split.
    h_train = ~data["h_hold"] & ~h_in_book
    targets, errors = [], []
    for r in rows:
        near = h_train & (np.abs(data["h_elo"] - r) <= 4 * args.bandwidth)
        elo = data["h_elo"][near].astype(float)
        after = data["h_ply"][near] + 1
        if units is None:
            lost = data["h_sfh"][near]
        else:
            lost = (win_probability(units, -data["h_xh"][near], r, after)
                    - win_probability(units, -data["h_xb"][near], r, after))
        w = local_linear(elo, r, args.bandwidth)
        mean = float(w @ lost)
        targets.append(mean)
        errors.append(float(math.sqrt(((lost - mean) ** 2) @ (w * w))))
    smoothed = isotonic_decreasing(targets, [1 / e ** 2 for e in errors])
    print("fit2: targets raw -> smoothed: " + ", ".join(f"{r} {t:.4f}->{s:.4f}" for r, t, s in zip(rows, targets, smoothed)),
          file=sys.stderr, flush=True)

    fits = []
    train_mask = ~data["hold"] & ~in_book
    for r, target in zip(rows, smoothed):
        mask = train_mask & (np.abs(data["elo"] - r) <= 3 * args.bandwidth)
        weights = np.exp(-0.5 * ((data["elo"][mask] - r) / args.bandwidth) ** 2)
        row = Row(data, table, mask, units, r, weights)
        curve = []
        for budget in grid:
            tau = matched_tau(row, budget, float(target))
            ll, se = row.match(budget, tau) if tau is not None else (None, None)
            curve.append({"budget": budget, "tau": tau, "log_likelihood": ll, "se": se})
        feasible = [i for i, c in enumerate(curve) if c["tau"] is not None]
        if not feasible:
            sys.exit(f"fit2: row {r}: no budget loses as little as its humans")
        best = max(feasible, key=lambda i: curve[i]["log_likelihood"])
        floor = curve[best]["log_likelihood"] - curve[best]["se"]
        cheap = next(i for i in feasible if curve[i]["log_likelihood"] >= floor)
        fits.append({"elo": r, "positions": row.n, "target": float(target), "raw": targets[rows.index(r)],
                     "curve": curve, "cheapest": cheap})  # the row itself is dropped: its utilities take about 1 GB
        print(f"fit2: row {r}: {row.n:,} logged positions, target {target:.4f}, cheapest human-like "
              f"{grid[cheap]:,} nodes ({time.time() - start:.0f} s)", file=sys.stderr, flush=True)

    # Budgets non-decreasing, rising at most one grid step a row; tau re-matched where moved.
    path = []
    for f in fits:
        g = f["cheapest"] if not path else min(max(f["cheapest"], path[-1]), path[-1] + 1)
        while f["curve"][g]["tau"] is None and g + 1 < len(grid):
            g += 1  # infeasible: the smallest feasible budget above
        path.append(g)
    table_rows, report = [], []
    for f, g in zip(fits, path):
        choice = f["curve"][g]
        if choice["tau"] is None:
            sys.exit(f"fit2: row {f['elo']}: no feasible budget on the path")
        table_rows.append((f["elo"], choice["budget"], max(1, round(choice["tau"] / TEMPERATURE_UNIT))))
        hold = data["hold"] & (np.abs(data["elo"] - f["elo"]) <= 25)
        held = Row(data, table, hold, units, f["elo"], np.ones(int(hold.sum())))
        p, log_p = held.policy(choice["budget"], choice["tau"])
        covered = np.repeat(in_book[held.index], held.nmoves)
        p = np.where(covered, book_probability[held.global_moves], p)
        rec = {"elo": f["elo"], "budget": choice["budget"], "tau": choice["tau"], "target": f["target"],
               "raw": f["raw"], "train_positions": f["positions"], "hold_positions": held.n,
               "hold_human": float(held.loss[held.human].mean()), "hold_bot": held.mean(p * held.loss),
               "hold_human_sf": float(held.sf_loss[held.human].mean()), "hold_bot_sf": held.mean(p * held.sf_loss),
               "plays_human_move": float(p[held.human].mean()), "log_likelihood": float(log_p[held.human].mean())}
        per_bot = np.add.reduceat(p * held.loss, held.offsets)
        for i, name in enumerate(PHASES):
            sel = held.phase == i
            rec[f"{name}_human"] = float(held.loss[held.human][sel].mean()) if sel.any() else None
            rec[f"{name}_bot"] = float(per_bot[sel].mean()) if sel.any() else None
        report.append(rec)

    # Every row's level on the same held-out positions, in one rating's units: the loss must fall.
    common = Row(data, table, data["hold"], units, 1500, np.ones(int(data["hold"].sum())))
    ladder = [common.policy_loss(b, t * TEMPERATURE_UNIT) for _, b, t in table_rows]

    with open(os.path.join(args.data, f"{args.out}.json"), "w", encoding="utf-8") as fh:
        json.dump({"header": header, "units": args.unit_kind, "bandwidth": args.bandwidth, "grid": grid, "rows": table_rows,
                   "report": report, "ladder": ladder,
                   "curves": [{"elo": f["elo"], "curve": f["curve"]} for f in fits]}, fh, indent=1)

    print("# D-46 strength table v2 (`tools/strength/fit2.py`)\n")
    unit_text = ("each row's own win-probability units" if units is not None
                 else "Stockfish's expected score")
    print(f"{len(data['h_id']):,} labelled positions, {len(data['id']):,} of them logged; bandwidth "
          f"{args.bandwidth:.0f}; losses in {unit_text}.\n")
    print("| Row | Nodes | τ (millionths) | Target (raw) | Held-out human | Held-out level (matched units) | "
          "Stockfish units: human / level | Plays the human's move | Opening h / l | Middlegame h / l | Endgame h / l |")
    print("| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |")
    for rec, (_, nodes, tau) in zip(report, table_rows):
        phases = " | ".join(f"{rec[f'{n}_human']:.4f} / {rec[f'{n}_bot']:.4f}" if rec[f"{n}_human"] is not None
                            else "–" for n in PHASES)
        print(f"| {rec['elo']} | {nodes:,} | {tau:,} | {rec['target']:.4f} ({rec['raw']:.4f}) | "
              f"{rec['hold_human']:.4f} | {rec['hold_bot']:.4f} | {rec['hold_human_sf']:.4f} / {rec['hold_bot_sf']:.4f} | "
              f"{rec['plays_human_move']:.1%} | {phases} |")
    print("\nEvery row's level on the same held-out positions (matched units, at 1500 for human units): "
          "the loss must fall at every step.\n")
    falls = all(a > b for a, b in zip(ladder, ladder[1:]))
    print(" → ".join(f"{e} {v:.4f}" for (e, _, _), v in zip(table_rows, ladder)))
    print(f"\nFalls at every step: {'yes' if falls else 'NO'}.\n")
    print("```rust")
    for elo, nodes, tau in table_rows:
        print(f"    Row {{ elo: {elo}, nodes: {nodes}, temperature: {tau} }},")
    print("```")


if __name__ == "__main__":
    main()

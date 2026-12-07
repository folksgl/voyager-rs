#!/usr/bin/env python3
"""Fits D-46's strength table to Lichess Rapid players, and checks it on the held-out games.

Inputs, all in the dataset directory (README.md):
    positions.tsv          the sampled positions and the moves humans played (sample.py)
    labels.jsonl           Stockfish's expected score for every legal move (label.py)
    voyager-BENCH.jsonl    Voyager's strength search at the largest budget, every completed
                           iteration's root scores, and its .utility.tsv (examples/strength_log.rs)

A level is a node budget N and a temperature tau. Under a level, Voyager plays from the last
iteration it completed below N, or its static depth 0 (D-46's replay rule), drawing move m with
probability proportional to exp((U(m) - U_max) / tau), U being strength::utility of its score. A
move's loss is the best move's expected score minus its own, by Stockfish.

With `--book` (the packed strength book) and `--keys` (`strength_book keys` over the dataset),
positions a bucket's level would play from the book are set aside: there it plays its humans'
own choices. For each 100-point bucket, on the training split (80% of games), off the book:
1. The target is the humans' mean loss, made non-increasing in rating by weighted isotonic
   regression: an inversion between neighbouring buckets is noise, but the loss has real
   structure across ratings (a quadratic in log loss missed nine buckets by more than 2.5 SE),
   so nothing else is moved.
2. For every budget on the grid (depth 0, then 2^6 to 2^19 nodes in half-powers of two), tau is
   set by bisection so that the policy's mean loss equals the target. A budget is infeasible
   when even tau -> 0 loses more.
3. Each budget is scored by how likely the humans' own moves are under it (the mean log
   probability of the move played). Once tau matches the loss, that likelihood is nearly flat
   across budgets: bucket 800 moved by 0.06 nats between 512 and 524,288 nodes. So the budget kept
   is the smallest whose likelihood is within one standard error of the best, the cheapest level
   that plays as humanly as any. Budgets are then made non-decreasing with rating (a bucket takes
   at least the budget of the one below), with tau matched at the budget taken.
Each bucket becomes a table row at its players' mean rating.

The held-out 20% then compares each bucket's level with its humans: mean loss; how often a move
loses at least 0.10, 0.20 or 0.30 of expected score; mean loss in the opening, middlegame and
endgame; how often the move is Stockfish's best; and the chance the level plays the move the human
played. Expected values for the level are exact sums over its policy, its book included, not
samples. A last table runs every level's search on the same held-out positions: the loss must
fall at every step up the table.

    ../training/.venv/bin/python -I tools/strength/fit.py DATASET_DIR voyager-BENCH.jsonl \
        --book crates/voyager/src/search/strength/book.bin --keys DATASET-KEYS.tsv
writes fit-BENCH.json beside the log and prints the Markdown report and the Rust TABLE rows. The
first run caches the joined data beside the log as fit-cache-BENCH.npz.
"""

import argparse
import csv
import json
import math
import os
import sys
import time

import numpy as np

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import book as strength_book  # noqa: E402  (the packed book's reader and move codes)

INFINITE = 32_001
TEMPERATURE_UNIT = 1e-6  # the engine's temperature is in millionths of a utility point
TAU_LOW, TAU_HIGH = 1e-6, 10.0
THRESHOLDS = (0.10, 0.20, 0.30)
PHASES = ("opening", "middlegame", "endgame")
PIECE_VALUES = {"n": 3, "b": 3, "r": 5, "q": 9}


def budget_grid():
    """Depth 0 (budget 1), then 2^6 to 2^19 nodes in half-powers of two."""
    grid = [1] + [round(2 ** (k / 2)) for k in range(12, 39)]
    return sorted(set(grid))


def phase_of(fen, ply):
    """Opening before ply 20, endgame at 26 points of non-pawn material or less, else middlegame."""
    if ply < 20:
        return 0
    material = sum(PIECE_VALUES.get(c.lower(), 0) for c in fen.split()[0])
    return 2 if material <= 26 else 1


def load(dataset, log_path):
    """Joins the positions, the labels and Voyager's log into flat arrays."""
    positions = {}
    with open(os.path.join(dataset, "positions.tsv"), encoding="utf-8") as fh:
        for row in csv.DictReader(fh, delimiter="\t"):
            positions[row["id"]] = (int(row["bucket"]), row["split"] == "hold", int(row["elo"]),
                                    row["move"], phase_of(row["fen"], int(row["ply"])))
    print(f"fit: {len(positions):,} positions", file=sys.stderr, flush=True)
    labels = {}
    with open(os.path.join(dataset, "labels.jsonl"), encoding="utf-8") as fh:
        for line in fh:
            record = json.loads(line)
            if record["id"] in positions and not record.get("incomplete"):
                labels[record["id"]] = {m["move"]: (m["w"] + m["d"] / 2) / 1000
                                        for m in record["moves"]}
    print(f"fit: {len(labels):,} labels", file=sys.stderr, flush=True)

    cols = {k: [] for k in ("id", "bucket", "hold", "elo", "phase", "nmoves", "human",
                            "icount")}
    loss, codes, inodes, idepth, scores = [], [], [], [], []
    skipped = {"unlabelled": 0, "moves differ": 0, "human move missing": 0}
    with open(log_path, encoding="utf-8") as fh:
        header = json.loads(next(fh))
        for line in fh:
            if not line.endswith("]]]}\n"):
                continue  # cut short when a run stopped
            record = json.loads(line)
            pid = record["id"]
            if pid not in positions or pid not in labels:
                skipped["unlabelled"] += 1
                continue
            bucket, hold, elo, human, phase = positions[pid]
            expected = labels[pid]
            moves = record["moves"]
            if set(moves) != set(expected):
                skipped["moves differ"] += 1
                continue
            if human not in moves:
                skipped["human move missing"] += 1
                continue
            best = max(expected.values())
            loss.append(np.array([best - expected[m] for m in moves], dtype=np.float32))
            codes.append(np.array([strength_book.uci_code(m) for m in moves], dtype=np.uint16))
            for depth, nodes, iteration in record["iterations"]:
                idepth.append(depth)
                inodes.append(nodes)
                scores.append(np.array(iteration, dtype=np.int16))
            for key, value in (("id", pid), ("bucket", bucket), ("hold", hold), ("elo", elo), ("phase", phase),
                               ("nmoves", len(moves)), ("human", moves.index(human)),
                               ("icount", len(record["iterations"]))):
                cols[key].append(value)
    print(f"fit: joined {len(cols['bucket']):,}; skipped {skipped}", file=sys.stderr, flush=True)
    data = {k: np.array(v) for k, v in cols.items()}
    data["loss"] = np.concatenate(loss)
    data["mcode"] = np.concatenate(codes)
    data["inodes"] = np.array(inodes, dtype=np.int64)
    data["idepth"] = np.array(idepth, dtype=np.int16)
    data["scores"] = np.concatenate(scores)
    data["header"] = np.array(json.dumps(header))
    return data


def cached(dataset, log_path):
    with open(log_path, encoding="utf-8") as fh:
        bench = json.loads(fh.readline())["bench"]
    cache = os.path.join(os.path.dirname(os.path.abspath(log_path)), f"fit-cache-{bench}.npz")
    sources = [os.path.join(dataset, f) for f in ("positions.tsv", "labels.jsonl")] + [log_path]
    if os.path.exists(cache) and all(os.path.getmtime(cache) > os.path.getmtime(s) for s in sources):
        with np.load(cache) as found:
            if "mcode" in found.files:
                return {k: found[k] for k in found.files}, bench
    data = load(dataset, log_path)
    np.savez(cache, **data)
    return data, bench


class Positions:
    """A subset of positions, flattened for vectorised policy sums."""

    def __init__(self, data, utility, mask):
        self.utility = utility
        nmoves_all = data["nmoves"]
        moff_all = np.concatenate([[0], np.cumsum(nmoves_all)])
        ibase_all = np.concatenate([[0], np.cumsum(data["icount"])])
        # Each iteration's scores start where the previous iteration's ended.
        iter_moves = np.repeat(nmoves_all, data["icount"])
        soff_all = np.concatenate([[0], np.cumsum(iter_moves)])
        self.index = np.flatnonzero(mask)
        self.n = len(self.index)
        self.nmoves = nmoves_all[self.index]
        self.offsets = np.concatenate([[0], np.cumsum(self.nmoves)])[:-1]
        self.owner = np.repeat(np.arange(self.n), self.nmoves)
        within = np.arange(self.nmoves.sum()) - np.repeat(self.offsets, self.nmoves)
        global_moves = np.repeat(moff_all[self.index], self.nmoves) + within
        self.global_moves = global_moves
        self.loss = data["loss"][global_moves].astype(np.float64)
        self.human = self.offsets + data["human"][self.index]
        self.within = within
        self.phase = data["phase"][self.index]
        self.elo = data["elo"][self.index]
        # Per position: its iterations' cumulative node counts and score offsets.
        self.ibase = ibase_all[self.index]
        self.icount = data["icount"][self.index]
        self.inodes = data["inodes"]
        self.soff = soff_all
        self.scores = data["scores"]
        best = self.loss == np.repeat(np.minimum.reduceat(self.loss, self.offsets), self.nmoves)
        self.best = best  # Stockfish's best moves (loss 0), ties included
        self._utilities = {}

    def utilities(self, budget):
        """Every move's utility in the iteration a budget plays from."""
        if budget not in self._utilities:
            chosen = np.empty(self.n, dtype=np.int64)
            for k in range(int(self.icount.max())):
                live = self.icount > k
                if k == 0:
                    chosen[:] = self.ibase  # depth 0 always counts
                    continue
                idx = self.ibase[live] + k
                done = self.inodes[idx] < budget
                chosen[np.flatnonzero(live)[done]] = idx[done]
            starts = self.soff[chosen]
            flat = np.repeat(starts, self.nmoves) + self.within
            u = self.utility[self.scores[flat].astype(np.int64) + INFINITE]
            umax = np.maximum.reduceat(u, self.offsets)
            self._utilities[budget] = u - np.repeat(umax, self.nmoves)
        return self._utilities[budget]

    def policy(self, budget, tau):
        """Each move's probability, and its log, under (budget, tau)."""
        z = self.utilities(budget) / tau
        w = np.exp(z)
        total = np.add.reduceat(w, self.offsets)
        log_p = z - np.repeat(np.log(total), self.nmoves)
        return w / np.repeat(total, self.nmoves), log_p

    def mean(self, values):
        """The mean over positions of a per-move quantity summed within each position."""
        return float(np.add.reduceat(values, self.offsets).mean())

    def policy_loss(self, budget, tau):
        p, _ = self.policy(budget, tau)
        return self.mean(p * self.loss)

    def human_loss(self):
        return float(self.loss[self.human].mean())

    def match(self, budget, tau):
        """The mean log probability of the humans' moves, and its standard error."""
        _, log_p = self.policy(budget, tau)
        played = log_p[self.human]
        return float(played.mean()), float(played.std() / math.sqrt(len(played)))


def matched_tau(positions, budget, target):
    """The tau whose policy loses as much as the humans, or None if no tau does."""
    low, high = math.log(TAU_LOW), math.log(TAU_HIGH)
    if positions.policy_loss(budget, TAU_LOW) > target:
        return None
    if positions.policy_loss(budget, TAU_HIGH) < target:
        return None
    for _ in range(40):
        mid = (low + high) / 2
        if positions.policy_loss(budget, math.exp(mid)) < target:
            low = mid
        else:
            high = mid
    return math.exp((low + high) / 2)


def cheapest_humanlike(curve):
    """The index of the smallest feasible budget within one standard error of the best."""
    feasible = [i for i, c in enumerate(curve) if c["tau"] is not None]
    best = max(feasible, key=lambda i: curve[i]["log_likelihood"])
    floor = curve[best]["log_likelihood"] - curve[best]["se"]
    return next(i for i in feasible if curve[i]["log_likelihood"] >= floor)


def book_policy(data, book_path, keys_path):
    """Which positions a level of their bucket plays from the book, and the book's probability
    of each of their moves (aligned with data["loss"])."""
    book, header = strength_book.read(book_path)
    keys_of = {}
    with open(keys_path, encoding="utf-8") as fh:
        for row in csv.DictReader(fh, delimiter="\t"):
            keys_of[row["id"]] = int(row["key"], 16)
    offsets = np.concatenate([[0], np.cumsum(data["nmoves"])])
    in_book = np.zeros(len(data["nmoves"]), dtype=bool)
    probability = np.zeros(len(data["loss"]))
    for i, pid in enumerate(data["id"]):
        entry = book.get(keys_of[str(pid)])
        floor = strength_book.group_floor(header["bounds"], int(data["bucket"][i]))
        if entry is None or floor not in entry[1]:
            continue
        moves, weights = entry[0], entry[1][floor].astype(np.float64)
        codes = data["mcode"][offsets[i]:offsets[i + 1]]
        slot = probability[offsets[i]:offsets[i + 1]]
        for code, weight in zip(moves, weights):
            slot[codes == code] = weight
        total = slot.sum()
        if total > 0:
            slot /= total
            in_book[i] = True
    return in_book, probability, header


def smooth(targets, errors):
    """The targets made non-increasing in rating, and each one's shift in standard errors.

    Weighted isotonic regression (pool adjacent violators, weights 1 / SE²): a target that
    loses more than the one below it is pooled with it, and nothing else moves. The human loss
    has real structure across ratings, which a smooth curve would bend; only its inversions are
    noise to remove."""
    blocks = []  # [value, weight, count]
    for target, error in zip(targets, errors):
        blocks.append([target, 1 / error**2, 1])
        while len(blocks) > 1 and blocks[-2][0] <= blocks[-1][0]:
            v2, w2, n2 = blocks.pop()
            v1, w1, n1 = blocks.pop()
            blocks.append([(v1 * w1 + v2 * w2) / (w1 + w2), w1 + w2, n1 + n2])
    fitted = np.concatenate([[v] * n for v, _, n in blocks])
    return fitted, (np.array(targets) - fitted) / np.array(errors)


def describe(positions, budget, tau, book_probability, in_book):
    """The held-out comparison of a level, its book included, with its humans."""
    p, log_p = positions.policy(budget, tau)
    covered = in_book[positions.index]
    per_move_covered = np.repeat(covered, positions.nmoves)
    p = np.where(per_move_covered, book_probability[positions.global_moves], p)
    log_p = np.where(per_move_covered, np.log(np.maximum(p, 1e-12)), log_p)
    human_loss = positions.loss[positions.human]
    per_position_bot = np.add.reduceat(p * positions.loss, positions.offsets)
    out = {"positions": positions.n,
           "human_loss": float(human_loss.mean()),
           "bot_loss": positions.mean(p * positions.loss),
           "in_book": float(covered.mean()),
           "book_human": float(human_loss[covered].mean()) if covered.any() else None,
           "book_bot": float(per_position_bot[covered].mean()) if covered.any() else None}
    for t in THRESHOLDS:
        out[f"human_ge_{t:.2f}"] = float((human_loss >= t).mean())
        out[f"bot_ge_{t:.2f}"] = positions.mean(p * (positions.loss >= t))
    for i, name in enumerate(PHASES):
        sel = positions.phase == i
        out[f"{name}_n"] = int(sel.sum())
        out[f"{name}_human"] = float(human_loss[sel].mean()) if sel.any() else None
        out[f"{name}_bot"] = float(per_position_bot[sel].mean()) if sel.any() else None
    out["human_best"] = float(positions.best[positions.human].mean())
    out["bot_best"] = positions.mean(p * positions.best)
    out["bot_plays_human_move"] = float(p[positions.human].mean())
    out["log_likelihood"] = float(log_p[positions.human].mean())
    return out


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("dataset", help="the dataset directory")
    parser.add_argument("log", help="examples/strength_log.rs's output")
    parser.add_argument("--book", help="the packed strength book (search/strength/book.bin)")
    parser.add_argument("--keys", help="strength_book keys over the dataset's positions")
    args = parser.parse_args()
    if bool(args.book) != bool(args.keys):
        sys.exit("fit: --book and --keys go together")

    start = time.time()
    data, bench = cached(args.dataset, args.log)
    header = json.loads(str(data["header"]))
    utility = np.loadtxt(args.log + ".utility.tsv", skiprows=1, dtype=np.float64)
    table = np.empty(2 * INFINITE + 1)
    table[(utility[:, 0].astype(np.int64) + INFINITE)] = utility[:, 1]
    grid = [b for b in budget_grid() if b <= header["nodes"]]
    buckets = sorted(set(int(b) for b in data["bucket"]))
    print(f"fit: {len(data['bucket']):,} positions, {len(buckets)} buckets, "
          f"{len(grid)} budgets, loaded in {time.time() - start:.0f} s", file=sys.stderr)

    if args.book:
        in_book, book_probability, book_header = book_policy(data, args.book, args.keys)
    else:
        in_book = np.zeros(len(data["bucket"]), dtype=bool)
        book_probability, book_header = np.zeros(len(data["loss"])), None
    trains, raw, errors, elos = [], [], [], []
    for bucket in buckets:
        # The level plays its humans' own choices where the book covers it: tau is matched on
        # the rest.
        train = Positions(data, table, (data["bucket"] == bucket) & ~data["hold"] & ~in_book)
        played = train.loss[train.human]
        trains.append(train)
        raw.append(float(played.mean()))
        errors.append(float(played.std() / math.sqrt(train.n)))
        elos.append(float(data["elo"][data["bucket"] == bucket].mean()))
    targets, residuals = smooth(raw, errors)
    print("fit: targets (human loss off the book, train) raw → smoothed, residual in SE: "
          + ", ".join(f"{b} {r:.4f}→{t:.4f} ({z:+.1f})"
                      for b, r, t, z in zip(buckets, raw, targets, residuals)),
          file=sys.stderr, flush=True)

    fits = []
    for bucket, train, target, raw_target, elo in zip(buckets, trains, targets, raw, elos):
        target = float(target)
        curve = []
        for budget in grid:
            tau = matched_tau(train, budget, target)
            ll, se = train.match(budget, tau) if tau is not None else (None, None)
            curve.append({"budget": budget, "tau": tau, "log_likelihood": ll, "se": se})
        fits.append({"bucket": bucket, "elo": elo, "train": train.n, "raw_target": raw_target,
                     "human_loss": target, "curve": curve})
        feasible = [c for c in curve if c["tau"] is not None]
        if not feasible:
            sys.exit(f"fit: bucket {bucket}: no budget loses as little as its humans")
        top = max(feasible, key=lambda c: c["log_likelihood"])
        cheap = curve[cheapest_humanlike(curve)]
        print(f"fit: bucket {bucket}: {train.n:,} positions, human loss {target:.4f}, "
              f"{len(feasible)} feasible budgets; most likely {top['budget']:,} nodes, cheapest "
              f"within 1 SE {cheap['budget']:,} nodes at tau {cheap['tau']:.6f}",
              file=sys.stderr, flush=True)

    path, floor = [], 0
    for fit in fits:
        floor = max(floor, cheapest_humanlike(fit["curve"]))
        path.append(floor)
    rows, report = [], []
    for fit, g in zip(fits, path):
        choice = fit["curve"][g]
        if choice["tau"] is None:
            sys.exit(f"fit: bucket {fit['bucket']}: no feasible budget at or above the bucket below")
        fit["choice"] = choice
        hold = Positions(data, table, (data["bucket"] == fit["bucket"]) & data["hold"])
        fit["hold"] = describe(hold, choice["budget"], choice["tau"], book_probability, in_book)
        rows.append((round(fit["elo"]), choice["budget"],
                     max(1, round(choice["tau"] / TEMPERATURE_UNIT))))
        report.append(fit)

    out_path = os.path.join(os.path.dirname(os.path.abspath(args.log)), f"fit-{bench}.json")
    with open(out_path, "w", encoding="utf-8") as fh:
        json.dump({"header": header, "book": book_header, "smoothing": "isotonic", "grid": grid,
                   "fits": report, "rows": rows}, fh, indent=1)

    print("| Bucket | Level Elo | Nodes | τ (millionths) | Human loss | Bot loss | Human ≥0.10 / 0.20 / 0.30 "
          "| Bot ≥0.10 / 0.20 / 0.30 | Human keeps the best score | Bot keeps it | "
          "Bot plays the human's move | In book | Book: human / bot loss |")
    print("| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |")
    for fit, (elo, nodes, temperature) in zip(report, rows):
        h = fit["hold"]
        print(f"| {fit['bucket']} | {elo} | {nodes:,} | {temperature:,} | {h['human_loss']:.4f} | "
              f"{h['bot_loss']:.4f} | "
              + " / ".join(f"{h[f'human_ge_{t:.2f}']:.1%}" for t in THRESHOLDS) + " | "
              + " / ".join(f"{h[f'bot_ge_{t:.2f}']:.1%}" for t in THRESHOLDS) + " | "
              f"{h['human_best']:.1%} | {h['bot_best']:.1%} | {h['bot_plays_human_move']:.1%} | "
              f"{h['in_book']:.1%} | "
              + (f"{h['book_human']:.4f} / {h['book_bot']:.4f}" if h["book_human"] is not None
                 else "–") + " |")
    print()
    print("| Bucket | Opening human / bot | Middlegame human / bot | Endgame human / bot |")
    print("| --- | --- | --- | --- |")
    for fit in report:
        h = fit["hold"]
        cells = []
        for name in PHASES:
            if h[f"{name}_human"] is None:
                cells.append("–")
            else:
                cells.append(f"{h[f'{name}_human']:.4f} / {h[f'{name}_bot']:.4f} "
                             f"({h[f'{name}_n']:,})")
        print(f"| {fit['bucket']} | " + " | ".join(cells) + " |")
    print()
    hold_all = Positions(data, table, data["hold"])
    print(f"Every level's search on the same {hold_all.n:,} held-out positions (no book):")
    print()
    print("| Level | Loss | Moves losing ≥ 0.30 |")
    print("| --- | --- | --- |")
    ladder = []
    for elo, nodes, temperature in rows:
        p, _ = hold_all.policy(nodes, temperature * TEMPERATURE_UNIT)
        ladder.append(hold_all.mean(p * hold_all.loss))
        print(f"| {elo} | {ladder[-1]:.4f} | {hold_all.mean(p * (hold_all.loss >= 0.3)):.2%} |")
    if np.any(np.diff(ladder) >= 0):
        print("fit: warning: a level loses no less than the one below it", file=sys.stderr)
    print()
    print("pub const TABLE: [Row; %d] = [" % len(rows))
    for elo, nodes, temperature in rows:
        print(f"    Row {{ elo: {elo}, nodes: {nodes}, temperature: {temperature} }},")
    print("];")
    print(f"fit: wrote {out_path} in {time.time() - start:.0f} s", file=sys.stderr)


if __name__ == "__main__":
    main()

#!/usr/bin/env python3
"""Win probability by rating, from Lichess games with engine evaluations, for D-46's losses.

The 1.1.0 fit measured a move's loss in Stockfish's own expected score, which is calibrated to
Stockfish's play: by it, a position 3 pawns down is already lost. A 1000-rated player still
wins a fair share of those. Losses in a rating's own win probability are what decide its
games, so this fits that probability from games whose players had it.

About a fifth of Lichess's rated rapid games were analysed by Lichess's server Stockfish and
carry an `[%eval]` after every move. Those evaluations, the players' ratings and the result are
all the fit needs.

    units.py extract MONTH.pgn.zst [MONTH ...] OUT_DIR
        One process per month. Writes OUT_DIR/eval-games-YYYY-MM.tsv.gz: every rated rapid game
        between established humans (no BOT; anchors.established, which doesn't depend on the
        result) with an evaluation after at least 90% of its moves, and a JSON summary beside each.

Rows of eval-games (tab-separated, no header):
    month, game id, white rating, black rating, result for White (1, 0.5, 0), termination,
    time control, evaluations, moves.
An evaluation is White's, after each ply: centipawns, `M3` or `M-3` for a mate (`M0` once
mated), or empty where the game has none. Moves are SAN, space-separated.

    units.py fit OUT_DIR UNITS.json [--per-band N]
        Estimates, for each 50-point band of the players' mean rating and each stage of the game
        (plies played: 0-29, 30-59, 60 on), the side to move's expected score W(x) from its
        evaluation x (centipawns, clipped to +/-3000; a mate counts as +/-3000). Positions come
        from games between players at most 100 points apart, so W is a rating's play against
        itself. W is the mean score in bins of x, made non-decreasing in x (weighted isotonic
        regression) and read between bins linearly: no shape is assumed, which matters at the
        bottom, where a side 6 pawns up still drops a third of its games.
    units.py check OUT_DIR UNITS.json LABELS.jsonl
        The test that losses measured this way add up to results. A move's loss is measured as
        the strength fit measures it, against the best move: both evaluations are read as the
        mover's expected score once the opponent is to move, 1 - W(-x). The evaluation before
        the move stands for the best move's. In games between equals, a band's mean loss per
        move L(R), times the moves a side makes, should account for what a 100-point gap is worth
        by the Elo formula: n * (L(R) - L(R + 100)) = 0.14, both bands' losses read in the W of
        the rating between them. The same sum in Stockfish's expected score, fitted from
        LABELS.jsonl (label.py), is printed beside it.

Run it with the training virtualenv's Python, isolated, from outside the data directory:
    ../training/.venv/bin/python -I tools/strength/units.py extract RAW/*.pgn.zst OUT_DIR
"""

import argparse
import collections
import gzip
import json
import math
import multiprocessing
import os
import random
import re
import sys
import time

import numpy as np

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from anchors import established  # noqa: E402
from sample import DROPPED_TERMINATIONS, MOVE, RESULTS, month as rapid_games  # noqa: E402

EVAL = re.compile(rb"\[%eval (#?)(-?[\d.]+)\]")
MONTH_NAME = re.compile(r"(\d{4}-\d{2})")
ESTABLISHED = 15
MIN_EVALUATED = 0.9
CLIP = 3000  # centipawns; a mate counts as this
BAND = 50
EQUAL = 100  # the most two players' ratings differ in a game that measures a band
STAGES = [(0, 29), (30, 59), (60, 10_000)]  # plies played
KNOTS = [-3000, -2000, -1500, -1000, -700, -500, -400, -300, -200, -150, -100, -75, -50, -25, 0,
         25, 50, 75, 100, 150, 200, 300, 400, 500, 700, 1000, 1500, 2000, 3000]
ELO_100 = 1 / (1 + 10 ** (-100 / 400)) - 0.5  # what a 100-point gap is worth, 0.140


def evaluation(comment):
    found = EVAL.search(comment)
    if not found:
        return b""
    mate, value = found.groups()
    if mate:
        return b"M" + value
    return str(round(float(value) * 100)).encode()


def extract_month(job):
    path, out_dir = job
    name = MONTH_NAME.search(os.path.basename(path)).group(1)
    out = os.path.join(out_dir, f"eval-games-{name}.tsv.gz")
    counts = collections.Counter()
    start = time.time()
    with gzip.open(out + ".part", "wb", compresslevel=6) as sink:
        for headers, movetext in rapid_games(path):
            counts["rapid"] += 1
            if b"[%eval" not in movetext:
                continue
            counts["with_eval"] += 1
            if headers.get(b"WhiteTitle") == b"BOT" or headers.get(b"BlackTitle") == b"BOT":
                continue
            if headers.get(b"Variant", b"Standard") != b"Standard":
                continue
            result = headers.get(b"Result")
            if result not in RESULTS or headers.get(b"Termination") in DROPPED_TERMINATIONS:
                continue
            try:
                ratings = [int(headers[k]) for k in (b"WhiteElo", b"BlackElo")]
                diffs = [int(headers[k]) for k in (b"WhiteRatingDiff", b"BlackRatingDiff")]
            except (KeyError, ValueError):
                continue
            white_score = RESULTS[result][0]
            if not (established(diffs[0], ratings[0], ratings[1], white_score)
                    and established(diffs[1], ratings[1], ratings[0], 1 - white_score)):
                continue
            moves, evals = [], []
            for found in MOVE.finditer(movetext):
                san, comment = found.groups()
                if san in RESULTS or san == b"*":
                    break
                moves.append(san.rstrip(b"?!"))
                evals.append(evaluation(comment))
            if len(moves) < 2 or sum(1 for e in evals if e) < MIN_EVALUATED * len(moves):
                continue
            counts["kept"] += 1
            row = [name.encode(), headers.get(b"Site", b"").rsplit(b"/", 1)[-1],
                   str(ratings[0]).encode(), str(ratings[1]).encode(),
                   str(RESULTS[result][0]).encode().replace(b".0", b""),
                   headers.get(b"Termination", b"?"), headers.get(b"TimeControl", b"-"),
                   b",".join(evals), b" ".join(moves)]
            sink.write(b"\t".join(row) + b"\n")
    os.replace(out + ".part", out)
    summary = {"input": path, "month": name, "seconds": round(time.time() - start), **counts}
    with open(out + ".json", "w", encoding="utf-8") as fh:
        json.dump(summary, fh, indent=1)
    return summary


def extract(args):
    os.makedirs(args.out_dir, exist_ok=True)
    jobs = [(path, args.out_dir) for path in args.months]
    with multiprocessing.Pool(len(jobs)) as pool:
        for summary in pool.imap_unordered(extract_month, jobs):
            print(f"units: {summary['month']}: {summary['rapid']:,} rapid games, "
                  f"{summary.get('with_eval', 0):,} with evaluations, {summary.get('kept', 0):,} kept, "
                  f"{summary['seconds']} s", file=sys.stderr, flush=True)


def white_evals(field, plies):
    """White's evaluation after each ply as an int array (a mate is +/-CLIP), NaN where missing."""
    out = np.full(plies, np.nan)
    for i, token in enumerate(field.split(",")[:plies]):
        if not token:
            continue
        if token[0] == "M":
            mate = int(token[1:]) if token[1:] not in ("0", "-0") else 0
            if mate == 0:  # the side to move after ply i+1 is mated
                out[i] = -CLIP if (i + 1) % 2 == 0 else CLIP
            else:
                out[i] = CLIP if mate > 0 else -CLIP
        else:
            out[i] = max(-CLIP, min(CLIP, int(token)))
    return out


def equal_games(out_dir, per_band, seed):
    """Up to `per_band` games between players at most EQUAL apart in each BAND of their mean
    rating, chosen uniformly: {band: [(result for White, evaluations), ...]}."""
    rng = random.Random(seed)
    kept = collections.defaultdict(list)
    seen = collections.Counter()
    for name in sorted(os.listdir(out_dir)):
        if not (name.startswith("eval-games-") and name.endswith(".tsv.gz")):
            continue
        with gzip.open(os.path.join(out_dir, name), "rt", encoding="utf-8") as fh:
            for line in fh:
                fields = line.split("\t", 8)
                white, black = int(fields[2]), int(fields[3])
                if abs(white - black) > EQUAL:
                    continue
                band = (white + black) // 2 // BAND * BAND
                seen[band] += 1
                item = (float(fields[4]), fields[7], len(fields[8].split()))
                if len(kept[band]) < per_band:
                    kept[band].append(item)
                else:
                    j = rng.randrange(seen[band])
                    if j < per_band:
                        kept[band][j] = item
    return {band: [(result, white_evals(evals, plies)) for result, evals, plies in items]
            for band, items in kept.items()}


def stage_of(plies):
    for k, (low, high) in enumerate(STAGES):
        if low <= plies <= high:
            return k
    return len(STAGES) - 1


def positions(games, per_game, seed):
    """(x, y, stage): the side to move's evaluation and score, from up to per_game positions of
    each game (a position after p plies has White to move when p is even)."""
    rng = random.Random(seed)
    xs, ys, stages = [], [], []
    for result, evals in games:
        plies = [p for p in range(1, len(evals) + 1) if not math.isnan(evals[p - 1])]
        for p in rng.sample(plies, min(per_game, len(plies))):
            white = p % 2 == 0
            xs.append(evals[p - 1] if white else -evals[p - 1])
            ys.append(result if white else 1 - result)
            stages.append(stage_of(p))
    return np.array(xs), np.array(ys), np.array(stages)


def isotonic(values, weights):
    """Weighted least-squares non-decreasing fit (pool adjacent violators)."""
    blocks = []  # [mean, weight, count]
    for v, w in zip(values, weights):
        blocks.append([v, w, 1])
        while len(blocks) > 1 and blocks[-2][0] > blocks[-1][0]:
            v2, w2, c2 = blocks.pop()
            v1, w1, c1 = blocks.pop()
            blocks.append([(v1 * w1 + v2 * w2) / (w1 + w2), w1 + w2, c1 + c2])
    out = []
    for v, _, c in blocks:
        out.extend([v] * c)
    return out


def fit_cell(x, y):
    """(xs, ws): W read at each bin's mean evaluation, non-decreasing."""
    edges = [(KNOTS[i] + KNOTS[i + 1]) / 2 for i in range(len(KNOTS) - 1)]
    index = np.digitize(x, edges)
    xs, means, weights = [], [], []
    for k in range(len(KNOTS)):
        mask = index == k
        if mask.sum() >= 30:
            xs.append(float(x[mask].mean()))
            means.append(float(y[mask].mean()))
            weights.append(float(mask.sum()))
    return xs, isotonic(means, weights), weights


def fit(args):
    games = equal_games(args.out_dir, args.per_band, args.seed)
    cells = {}
    print("| Band | Games | Stage | Positions | W(0) | W(+1) | W(+3) | W(+6) | W(mate) |")
    print("| --- | --- | --- | --- | --- | --- | --- | --- | --- |")
    for band in sorted(games):
        if len(games[band]) < args.min_games:
            continue
        x, y, stages = positions(games[band], args.per_game, args.seed + band)
        for k in range(len(STAGES)):
            mask = stages == k
            if mask.sum() < 2000:
                continue
            xs, ws, weights = fit_cell(x[mask], y[mask])
            cells[f"{band}:{k}"] = {"band": band, "stage": k, "x": xs, "w": ws, "n": weights,
                                    "games": len(games[band])}
            read = [float(np.interp(v, xs, ws)) for v in (0, 100, 300, 600, CLIP)]
            print(f"| {band} | {len(games[band]):,} | {STAGES[k][0]}–"
                  f"{STAGES[k][1] if k < len(STAGES) - 1 else ''} | {int(mask.sum()):,} | "
                  + " | ".join(f"{v:.3f}" for v in read) + " |")
    with open(args.units, "w", encoding="utf-8") as out:
        json.dump({"model": "isotonic bins of x, linear between", "clip": CLIP, "band": BAND,
                   "equal": EQUAL, "stages": STAGES, "cells": cells}, out)


def load_units(path):
    """(band centres, {(band index, stage): (xs, ws)})."""
    with open(path, encoding="utf-8") as fh:
        units = json.load(fh)
    bands = sorted({c["band"] for c in units["cells"].values()})
    table = {}
    for c in units["cells"].values():
        table[(bands.index(c["band"]), c["stage"])] = (np.array(c["x"]), np.array(c["w"]))
    for i in range(len(bands)):  # a missing stage borrows its neighbour's
        for k in range(len(STAGES)):
            if (i, k) not in table:
                donor = next(j for j in sorted(range(len(STAGES)), key=lambda j: abs(j - k))
                             if (i, j) in table)
                table[(i, k)] = table[(i, donor)]
    return np.array(bands, dtype=float) + BAND / 2, table


def win_probability(units, x, rating, plies):
    """W for the side to move: x its evaluation (centipawns), rating the players' level (a
    number), plies played. Linear in rating between band centres, constant beyond the ends."""
    centres, table = units
    x = np.clip(np.asarray(x, dtype=float), -CLIP, CLIP)
    stage = np.searchsorted([high for _, high in STAGES], np.asarray(plies), side="left")
    stage = np.minimum(stage, len(STAGES) - 1)
    pos = float(np.interp(rating, centres, np.arange(len(centres))))
    low = int(math.floor(pos))
    high = min(low + 1, len(centres) - 1)
    frac = pos - low
    out = np.zeros_like(x)
    for k in range(len(STAGES)):
        mask = stage == k
        if mask.any():
            w_low = np.interp(x[mask], *table[(low, k)])
            w_high = np.interp(x[mask], *table[(high, k)])
            out[mask] = w_low * (1 - frac) + w_high * frac
    return out


def stockfish_expected(labels_path, count=20_000):
    """Stockfish's expected score (W + D/2) from centipawns, fitted to label.py's output as
    0.5 + 0.5 * (sigmoid((x - c) / s) - sigmoid((-x - c) / s)), Stockfish's own WDL shape."""
    xs, es = [], []
    with open(labels_path, encoding="utf-8") as fh:
        for i, line in enumerate(fh):
            if i % 20:
                continue
            for m in json.loads(line)["moves"]:
                if "cp" in m and abs(m["cp"]) <= 1000:
                    xs.append(m["cp"])
                    es.append((m["w"] + m["d"] / 2) / 1000)
            if len(xs) >= 40 * count:
                break
    x, e = np.array(xs, dtype=float), np.array(es)
    best = None
    for c in np.arange(40, 200, 2.0):
        for s in np.arange(5, 120, 1.0):
            pred = 0.5 + 0.5 * (1 / (1 + np.exp(-(x - c) / s)) - 1 / (1 + np.exp(-(-x - c) / s)))
            err = float(np.mean((pred - e) ** 2))
            if best is None or err < best[0]:
                best = (err, c, s)
    _, c, s = best
    return lambda v: 0.5 + 0.5 * (1 / (1 + np.exp(-(np.clip(v, -CLIP, CLIP) - c) / s))
                                 - 1 / (1 + np.exp(-(-np.clip(v, -CLIP, CLIP) - c) / s))), (c, s)


def mean_losses(games, rating, units, stockfish):
    """Mean loss per move against the best move, in W at `rating` and in Stockfish's expected
    score, and the mean number of moves a side makes, over these games (every evaluated move of
    both sides). The evaluation before a move stands for the best move's."""
    total_w = total_sf = moves = 0.0
    sides = 0
    for _result, evals in games:
        before = np.concatenate(([20.0], evals[:-1]))  # White's evaluation before each ply
        plies = np.arange(len(evals))
        mover = np.where(plies % 2 == 0, 1.0, -1.0)
        ok = ~np.isnan(before) & ~np.isnan(evals)
        if not ok.any():
            continue
        xb, xa, after = (mover * before)[ok], (mover * evals)[ok], plies[ok] + 1
        total_w += float(np.sum(win_probability(units, -xa, rating, after)
                                - win_probability(units, -xb, rating, after)))
        total_sf += float(np.sum(stockfish(xb) - stockfish(xa)))
        moves += ok.sum()
        sides += 2
    return total_w / moves, total_sf / moves, moves / sides


def check(args):
    units = load_units(args.units)
    stockfish, (c, s) = stockfish_expected(args.labels)
    games = equal_games(args.out_dir, args.per_band, args.seed + 1)
    bands = [b for b in sorted(games) if len(games[b]) >= args.min_games]
    print(f"Stockfish's expected score fitted as WDL with c = {c:.0f} cp, s = {s:.0f} cp.\n")
    print("| Band | Loss per move, own W | Loss per move, Stockfish | Moves per side | "
          "100 points' worth, W (should be 1.00) | Stockfish |")
    print("| --- | --- | --- | --- | --- | --- |")
    for band in bands:
        own_w, own_sf, n = mean_losses(games[band], band + BAND / 2, units, stockfish)
        if band + 100 in games and band + 100 in bands:
            mid = band + 50 + BAND / 2
            low_w, low_sf, n_low = mean_losses(games[band], mid, units, stockfish)
            high_w, high_sf, n_high = mean_losses(games[band + 100], mid, units, stockfish)
            moves = (n_low + n_high) / 2
            cells = (f"{moves * (low_w - high_w) / ELO_100:.2f} | "
                     f"{moves * (low_sf - high_sf) / ELO_100:.2f}")
        else:
            cells = "– | –"
        print(f"| {band} | {own_w:.4f} | {own_sf:.4f} | {n:.1f} | {cells} |", flush=True)


def mixed_games(out_dir, per_band, seed, low_gap, high_gap):
    """Up to per_band games per BAND of mean rating whose players are low_gap to high_gap apart:
    {band: [(stronger side's score, stronger is White, evaluations), ...]}."""
    rng = random.Random(seed)
    kept = collections.defaultdict(list)
    seen = collections.Counter()
    for name in sorted(os.listdir(out_dir)):
        if not (name.startswith("eval-games-") and name.endswith(".tsv.gz")):
            continue
        with gzip.open(os.path.join(out_dir, name), "rt", encoding="utf-8") as fh:
            for line in fh:
                fields = line.split("\t", 8)
                white, black = int(fields[2]), int(fields[3])
                if not low_gap <= abs(white - black) <= high_gap:
                    continue
                band = (white + black) // 2 // BAND * BAND
                seen[band] += 1
                item = (float(fields[4]), white > black, fields[7], len(fields[8].split()))
                if len(kept[band]) < per_band:
                    kept[band].append(item)
                else:
                    j = rng.randrange(seen[band])
                    if j < per_band:
                        kept[band][j] = item
    return {band: [(r if w else 1 - r, w, white_evals(e, n)) for r, w, e, n in items]
            for band, items in kept.items()}


def mixed(args):
    """In games between players about 100 apart, do the two sides' losses account for the score?"""
    units = load_units(args.units)
    games = mixed_games(args.out_dir, args.per_band, args.seed + 2, 80, 120)
    print("| Band (mean) | Games | Stronger scores | Elo predicts | n (L_weak - L_strong), mixed | "
          "share of the actual gap |")
    print("| --- | --- | --- | --- | --- | --- |")
    for band in sorted(games):
        if len(games[band]) < args.min_games:
            continue
        rating = band + BAND / 2
        weak = strong = 0.0
        moves = {True: 0, False: 0}
        score = 0.0
        for result, strong_white, evals in games[band]:
            score += result
            before = np.concatenate(([20.0], evals[:-1]))
            plies = np.arange(len(evals))
            mover = np.where(plies % 2 == 0, 1.0, -1.0)
            ok = ~np.isnan(before) & ~np.isnan(evals)
            losses = np.zeros(len(evals))
            xb, xa, after = (mover * before)[ok], (mover * evals)[ok], plies[ok] + 1
            losses[ok] = (win_probability(units, -xa, rating, after)
                          - win_probability(units, -xb, rating, after))
            white_moves = ok & (plies % 2 == 0)
            black_moves = ok & (plies % 2 == 1)
            s_moves, w_moves = (white_moves, black_moves) if strong_white else (black_moves, white_moves)
            strong += losses[s_moves].sum()
            weak += losses[w_moves].sum()
            moves[True] += s_moves.sum()
            moves[False] += w_moves.sum()
        n_games = len(games[band])
        gap = (weak - strong) / n_games  # per game: sum of the weaker's losses minus the stronger's
        actual = score / n_games - 0.5
        print(f"| {band} | {n_games:,} | {score / n_games:.3f} | {0.5 + ELO_100:.3f} | {gap:.3f} | "
              f"{gap / actual:.2f} |", flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    commands = parser.add_subparsers(dest="command", required=True)
    p = commands.add_parser("extract", help="write every analysed rapid game, one month per process")
    p.add_argument("months", nargs="+")
    p.add_argument("out_dir")
    for name in ("fit", "check", "mixed"):
        p = commands.add_parser(name)
        p.add_argument("out_dir")
        p.add_argument("units")
        if name == "check":
            p.add_argument("labels")
        p.add_argument("--per-band", type=int, default=30_000, help="games per band")
        p.add_argument("--per-game", type=int, default=8, help="positions per game (fit)")
        p.add_argument("--min-games", type=int, default=2_000)
        p.add_argument("--seed", type=int, default=46)
    args = parser.parse_args()
    {"extract": extract, "fit": fit, "check": check, "mixed": mixed}[args.command](args)


if __name__ == "__main__":
    main()

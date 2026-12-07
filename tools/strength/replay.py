#!/usr/bin/env python3
"""Checks that a reproduced bot is the bot that earned its rating, from the bot's own games.

A borrowed anchor (anchors.py) is only as good as the copy of it Voyager plays: a different
version or setting is a different player, whatever its name. So the copy is asked to move in
positions from the real bot's games against people, and its move is compared with the one the
bot played there.

Some bots are deterministic and some draw at random (evaluation noise, a sampled policy, a
random book), so agreement alone isn't the test. The copy is asked K times per position, which
estimates how often it agrees with itself: if it is the same player as the bot, it agrees with
the bot as often as with itself, in expectation. The report gives both, per ply range, so the
plies where a book the copy lacks was playing show up as a gap at the start.

    replay.py GAMES.tsv -- ENGINE [ARG ...]
        GAMES.tsv is `anchors.py games` output. Options:
        --go "go nodes 1"     the search command (default), --set Name=Value (repeatable) for
        setoption, --positions N (default 400), --repeats K (default 3), --min-ply P (default 0),
        --workers W (default 6), --seed S, --fresh (a new engine process per query, for engines
        that seed their randomness once at start-up), --policy (for a bot that draws from lc0's
        policy, as the dala bots do: no repeats, the copy's whole policy is read from lc0's
        VerboseMoveStats instead, and the bot's move is scored against it exactly).

With --policy the test is exact: if the bot draws from the copy's policy p, the probability its
move had under p averages sum(p_i^2) over positions, and its log averages sum(p_i log p_i). A bot
that draws from some other policy scores lower on both.

Run it with the training virtualenv's Python, isolated:
    ../training/.venv/bin/python -I tools/strength/replay.py GAMES.tsv --set WeightsFile=maia-1100.pb.gz -- lc0
"""

import argparse
import collections
import csv
import math
import multiprocessing
import random
import re
import subprocess
import sys

import chess

PLY_RANGES = [(0, 9), (10, 19), (20, 39), (40, 79), (80, 999)]
POLICY = re.compile(r"info string (\S+)\s+.*\(P:\s*([\d.]+)%\)")
# lc0 writes castling as the king taking its own rook in VerboseMoveStats.
CASTLING = {"e1g1": "e1h1", "e1c1": "e1a1", "e8g8": "e8h8", "e8c8": "e8a8"}


class Engine:
    """A UCI engine in a subprocess, driven one command at a time."""

    def __init__(self, command, options):
        self.process = subprocess.Popen(command, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                        stderr=subprocess.DEVNULL, text=True, bufsize=1)
        self.send("uci")
        self.wait("uciok")
        for name, value in options:
            self.send(f"setoption name {name} value {value}")
        self.send("isready")
        self.wait("readyok")

    def send(self, line):
        self.process.stdin.write(line + "\n")
        self.process.stdin.flush()

    def wait(self, token):
        while True:
            line = self.process.stdout.readline()
            if not line:
                raise RuntimeError(f"engine exited while waiting for {token}")
            if line.split() and line.split()[0] == token:
                return line.split()

    def move(self, moves, go):
        self.send("ucinewgame")
        self.send("isready")
        self.wait("readyok")
        self.send("position startpos" + (" moves " + " ".join(moves) if moves else ""))
        self.send(go)
        words = self.wait("bestmove")
        return words[1] if len(words) > 1 else "(none)"

    def policy(self, moves):
        """lc0's policy over the root moves, from VerboseMoveStats at one node."""
        self.send("ucinewgame")
        self.send("isready")
        self.wait("readyok")
        self.send("position startpos" + (" moves " + " ".join(moves) if moves else ""))
        self.send("go nodes 1")
        found = {}
        while True:
            line = self.process.stdout.readline()
            if not line:
                raise RuntimeError("engine exited during a search")
            match = POLICY.match(line)
            if match and match.group(1) != "node":
                found[match.group(1)] = float(match.group(2)) / 100
            if line.startswith("bestmove"):
                return found

    def close(self):
        try:
            self.send("quit")
            self.process.wait(timeout=5)
        except (OSError, subprocess.TimeoutExpired):
            self.process.kill()


def positions(path, count, min_ply, seed):
    """Up to `count` (ply, moves before, the bot's move) from the bot's games, one per game."""
    rows = list(csv.DictReader(open(path, encoding="utf-8"), delimiter="\t"))
    rng = random.Random(seed)
    rng.shuffle(rows)
    found = []
    for row in rows:
        board = chess.Board()
        bot_white = row["bot_white"] == "1"
        played = []
        candidates = []
        try:
            for san in row["moves"].split():
                move = board.parse_san(san)
                if board.turn == (chess.WHITE if bot_white else chess.BLACK) and \
                        len(played) >= min_ply and board.legal_moves.count() >= 2:
                    candidates.append((len(played), list(played), move.uci()))
                played.append(move.uci())
                board.push(move)
        except ValueError:
            continue
        if candidates:
            found.append(rng.choice(candidates))
        if len(found) >= count:
            break
    return found


def policy_work(job):
    (ply, moves, actual), command, options = job[:3]
    engine = Engine(command, options + [("VerboseMoveStats", "true")])
    try:
        policy = engine.policy(moves)
    finally:
        engine.close()
    total = sum(policy.values()) or 1.0
    policy = {m: p / total for m, p in policy.items()}
    mine = policy.get(actual, policy.get(CASTLING.get(actual, ""), 0.0))
    return ply, mine, sum(p * p for p in policy.values()), \
        math.log(max(mine, 1e-6)), sum(p * math.log(p) for p in policy.values() if p > 0)


def policy_report(results):
    by_range = collections.defaultdict(lambda: [0, 0.0, 0.0, 0.0, 0.0])
    for ply, mine, squares, log_mine, entropy in results:
        key = next((r for r in PLY_RANGES if r[0] <= ply <= r[1]), PLY_RANGES[-1])
        cell = by_range[key]
        for k, value in enumerate((1, mine, squares, log_mine, entropy)):
            cell[k] += value
    print("| Plies | Positions | P(bot's move) | expected if same | log P(bot's move) | expected if same |")
    print("| --- | --- | --- | --- | --- | --- |")
    cells = [by_range[k] for k in sorted(by_range)] + [[sum(c[k] for c in by_range.values())
                                                        for k in range(5)]]
    for key, cell in zip([f"{a}–{b}" for a, b in sorted(by_range)] + ["all"], cells):
        n = cell[0]
        print(f"| {key} | {n} | {cell[1] / n:.3f} | {cell[2] / n:.3f} | {cell[3] / n:.3f} | "
              f"{cell[4] / n:.3f} |")


def work(job):
    (ply, moves, actual), command, options, go, repeats, fresh = job
    answers = []
    engine = None
    try:
        for _ in range(repeats):
            if engine is None or fresh:
                if engine is not None:
                    engine.close()
                engine = Engine(command, options)
            answers.append(engine.move(moves, go))
    finally:
        if engine is not None:
            engine.close()
    return ply, actual, answers


def main():
    if "--" not in sys.argv:
        sys.exit("usage: replay.py GAMES.tsv [options] -- ENGINE [ARG ...]")
    split = sys.argv.index("--")
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("games")
    parser.add_argument("--go", default="go nodes 1")
    parser.add_argument("--set", action="append", default=[], metavar="NAME=VALUE")
    parser.add_argument("--positions", type=int, default=400)
    parser.add_argument("--repeats", type=int, default=3)
    parser.add_argument("--min-ply", type=int, default=0)
    parser.add_argument("--workers", type=int, default=6)
    parser.add_argument("--seed", type=int, default=46)
    parser.add_argument("--fresh", action="store_true")
    parser.add_argument("--policy", action="store_true")
    args = parser.parse_args(sys.argv[1:split])
    command = sys.argv[split + 1:]
    options = [tuple(item.split("=", 1)) for item in args.set]

    jobs = [(p, command, options, args.go, args.repeats, args.fresh)
            for p in positions(args.games, args.positions, args.min_ply, args.seed)]
    if args.policy:
        with multiprocessing.Pool(args.workers) as pool:
            policy_report(pool.map(policy_work, jobs, chunksize=4))
        return
    with multiprocessing.Pool(args.workers) as pool:
        results = pool.map(work, jobs, chunksize=4)

    by_range = collections.defaultdict(lambda: [0, 0, 0, 0])  # n, copy=bot, pairs agree, pairs
    for ply, actual, answers in results:
        for low, high in PLY_RANGES:
            if low <= ply <= high:
                cell = by_range[(low, high)]
                break
        cell[0] += 1
        cell[1] += sum(a == actual for a in answers) / len(answers)
        pairs = [(i, j) for i in range(len(answers)) for j in range(i + 1, len(answers))]
        cell[2] += sum(answers[i] == answers[j] for i, j in pairs)
        cell[3] += len(pairs)
    total = [sum(c[k] for c in by_range.values()) for k in range(4)]
    print(f"| Plies | Positions | Copy plays the bot's move | Copy agrees with itself |")
    print(f"| --- | --- | --- | --- |")
    for key in sorted(by_range):
        n, agree, same, pairs = by_range[key]
        self_rate = f"{same / pairs:.1%}" if pairs else "–"
        print(f"| {key[0]}–{key[1]} | {n} | {agree / n:.1%} | {self_rate} |")
    self_total = f"{total[2] / total[3]:.1%}" if total[3] else "–"
    print(f"| all | {total[0]} | {total[1] / total[0]:.1%} | {self_total} |")


if __name__ == "__main__":
    main()

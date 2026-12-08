#!/usr/bin/env python3
"""Plays D-46's strength levels against borrowed anchors, through fastchess.

A borrowed anchor (anchors.py, replay.py) is a reproduced bot with a Lichess Rapid rating earned
against people. Its games against the levels say where each level sits on that scale, and its
games against the other anchors test that the scale carries across engines (the transfer test:
do two anchors score against each other as their human ratings say?).

    anchor_games.py plan ENGINES.tsv --levels 853,900:2000:50 [--games 800] [--anchor-games 1000]
                         [--expect EXPECT.tsv]
        Each level against the anchors within --reach (200) of it and the next two levels, and
        each anchor against the anchors within --anchor-reach (300) of it (a negative reach
        plays none: the fit leaves them out, and they don't change with the table). --levels is a
        comma list of ratings and LOW:HIGH:STEP ranges (853 is 1.1.0's minimum). A level's
        reach is measured from its setting, or from its rating in --expect (setting, rating per
        line): where an earlier run, or a prediction from one, puts it. A setting fitted to
        players rated 2200 played about 1930: by its setting, no anchor is within reach.
    anchor_games.py run ENGINES.tsv PAIRINGS.tsv OUT_DIR --openings PGN [--parallel P]
                        [--concurrency N] [--games N]
        Plays every pairing not yet finished in OUT_DIR, one fastchess match each, P matches at
        a time with N games each, writing OUT_DIR/A__B.pgn. A match that didn't finish (its
        .part marker is left) is played again from the start. --games overrides the plan's
        count (a smoke test).
    anchor_games.py counts OUT_DIR > COUNTS.tsv
        Wins, losses and draws of the first side of every pairing, from the PGNs.
    anchor_games.py fit ENGINES.tsv OUT_DIR [--json FIT.json] [--drop NAME] [--anchor-matches] > FIT.md
        Every player's Lichess Rapid rating from the games, and the transfer test (below).

**The fit.** Each match gives an Elo difference and its standard error from its game pairs (the
two games of an opening, which fastchess gives one Round number): pairs are the independent unit,
as in ladder.py. Unlike ladder.py, where an anchor's rating is exact and its error is added to
each of its matches, here each anchor's human rating is one more measurement, with its own error,
and every player is solved for together by weighted least squares. So an anchor's error counts
once however many levels met it, and the anchors' matches against each other count too. Levels
overstate their gaps to each other (self-play inflation), so level-against-level differences are
divided by a factor k fitted with the ratings, as in ladder.py, and the intervals are widened by
sqrt(chi2 / dof) when the measurements disagree more than their errors allow.

Anchor-against-anchor matches are left out unless --anchor-matches: they misfit far beyond
their errors (chi2 about 1,180 on 40 in the first run), most of all between depths of one bot,
which inflate like levels do (sargon-2ply scored 89% against sargon-1ply, 121 points apart for
people). The levels' scale then rests only on what the levels scored against each anchor and the
anchors' human ratings, which is the question: does an anchor's human rating, carried through
the levels, agree with the others'? The anchor matches are still reported, against the fit.

**The transfer test.** For each anchor in turn, its human rating is left out and its rating is
fitted from the games alone (and the other anchors' ratings). If engine games carry the human
scale across, the two agree within their errors. An anchor that fails is a copy that plays
differently from its bot, or a style that people and engines rate differently; either way its
human rating is dropped (`--drop NAME`, repeatable) and the fit run again. Its games stay in, as
an unrated player's: they still tie the levels it met to each other. Matches that ended in a crash or a
stall are left out; a loss by an illegal move counts, as it would on Lichess.

ENGINES.tsv (tab-separated, `#` comments): name, rating, ±95 (blank for a level), command, then
fastchess engine settings (`args=...`, `nodes=N`, `option.X=Y`), any number, one per column.
Environment variables in the command and settings are expanded ($ANCHORS, $VOYAGER), so one
table serves this machine and the Spot machine (strength_box.sh).
A level is named `level N` and its settings are filled in: the Voyager command in the row named
`voyager`, with UCI_LimitStrength, UCI_Elo=N, Hash=16 and Threads=1.

Every game starts from a 4-ply opening real players chose (OPENINGS, distinct sequences), played
with both colours (-repeat). Each side's own opening book then takes over, as in its games
against people. Both sides are limited by nodes or depth, so the generous clock never decides a
move and the hardware doesn't matter. Nothing is adjudicated except at 300 moves (a draw): a
tablebase would play endgames these players lose, and they earned their ratings without one.
"""

import argparse
import collections
import concurrent.futures
import json
import math
import os
import re
import subprocess
import sys
import zlib

LEVEL = re.compile(r"level (\d+)")
RESULT = re.compile(r'\[Result "([^"]+)"\]')
ROUND = re.compile(r'\[Round "([^"]+)"\]')
TERMINATION = re.compile(r'\[Termination "([^"]+)"\]')
VOID = {"abandoned", "stalled connection"}
SCORE = {"1-0": 1.0, "0-1": 0.0, "1/2-1/2": 0.5}
Z = 1.959964
EXTREME = 0.97
WHITE = re.compile(r'\[White "([^"]+)"\]')


def engines(path):
    """{name: (rating or None, pm95 or None, command, [settings])}."""
    found = {}
    for line in open(path, encoding="utf-8"):
        if not line.strip() or line.startswith("#"):
            continue
        name, rating, pm, command, *settings = line.rstrip("\n").split("\t")
        found[name] = (float(rating) if rating else None, float(pm) if pm else None,
                       os.path.expandvars(command), [os.path.expandvars(s) for s in settings if s])
    return found


def spec(name, table):
    """The fastchess -engine arguments for a level or an anchor."""
    found = LEVEL.fullmatch(name)
    if found:
        _, _, command, settings = table["voyager"]
        settings = settings + ["option.UCI_LimitStrength=true", f"option.UCI_Elo={found.group(1)}",
                               "option.Hash=16", "option.Threads=1"]
    else:
        _, _, command, settings = table[name]
    return ["-engine", f"name={name}", f"cmd={command}"] + settings


def rating_of(name, table):
    found = LEVEL.fullmatch(name)
    return float(found.group(1)) if found else table[name][0]


def plan(args):
    table = engines(args.engines)
    ratings = set()
    for item in args.levels.split(","):
        if ":" in item:
            low, high, step = (int(x) for x in item.split(":"))
            ratings.update(range(low, high + 1, step))
        else:
            ratings.add(int(item))
    levels = [f"level {r}" for r in sorted(ratings)]
    expected = {}
    if args.expect:
        with open(args.expect, encoding="utf-8") as fh:
            for line in fh:
                if line.strip() and not line.startswith("#"):
                    setting, rating = line.split()[:2]
                    expected[f"level {int(setting)}"] = float(rating)
    anchors = [n for n, row in table.items() if row[0] is not None]
    pairs = []
    for i, level in enumerate(levels):
        r = expected.get(level, rating_of(level, table))
        pairs += [(level, a) for a in anchors if abs(table[a][0] - r) <= args.reach]
        pairs += [(level, above) for above in levels[i + 1:i + 3]]
    for a, b in pairs:
        print(f"{a}\t{b}\t{args.games}")
    for i, a in enumerate(anchors):
        for b in anchors[i + 1:]:
            if abs(table[a][0] - table[b][0]) <= args.anchor_reach:
                print(f"{a}\t{b}\t{args.anchor_games}")


def match(job):
    """One pairing's fastchess match. Returns (a, b, games, exit status)."""
    a, b, games, table, args = job
    out = os.path.join(args.out_dir, f"{a}__{b}.pgn".replace(" ", "_"))
    if os.path.exists(out) and not os.path.exists(out + ".part"):
        return a, b, games, None
    if os.path.exists(out):
        os.remove(out)  # fastchess appends to an existing PGN
    open(out + ".part", "w").close()
    command = (["fastchess"] + spec(a, table) + spec(b, table)
               + ["-each", "tc=600+5", "proto=uci",
                  "-openings", f"file={args.openings}", "format=pgn", "order=random",
                  "-rounds", str(max(1, games // 2)), "-games", "2", "-repeat",
                  "-concurrency", str(args.concurrency), "-maxmoves", "300",
                  "-pgnout", f"file={out}", "notation=san", "-recover",
                  "-srand", str(zlib.crc32(f"{a}|{b}".encode()) % 2**31)])
    with open(out + ".log", "w") as log:
        status = subprocess.run(command, stdout=log, stderr=subprocess.STDOUT, check=False).returncode
    if status == 0:
        os.remove(out + ".part")
    return a, b, games, status


def run(args):
    table = engines(args.engines)
    os.makedirs(args.out_dir, exist_ok=True)
    jobs = [(a, b, args.games or int(games), table, args)
            for a, b, games in (line.rstrip("\n").split("\t")
                                for line in open(args.pairings, encoding="utf-8") if line.strip())]
    failed = 0
    with concurrent.futures.ThreadPoolExecutor(args.parallel) as pool:
        for a, b, games, status in pool.map(match, jobs):
            if status is not None:
                failed += status != 0
                print(f"anchor_games: {a} v {b}, {games} games: "
                      f"{'done' if status == 0 else f'fastchess exited {status}'}",
                      file=sys.stderr, flush=True)
    if failed:
        sys.exit(f"anchor_games: {failed} matches failed; run again to replay them")


def match_files(out_dir):
    """(first, second, path) for every finished match in OUT_DIR."""
    for name in sorted(os.listdir(out_dir)):
        path = os.path.join(out_dir, name)
        if name.endswith(".pgn") and not os.path.exists(path + ".part"):
            first, second = (x.replace("_", " ") if x.startswith("level_") else x
                             for x in name[:-4].split("__"))
            yield first, second, path


def game_pairs(path, first):
    """The first side's two scores for each opening, and every game's termination."""
    rounds, endings = collections.defaultdict(list), collections.Counter()
    text = open(path, encoding="utf-8", errors="replace").read()
    for game in text.split("[Event ")[1:]:
        result, white, number = RESULT.search(game), WHITE.search(game), ROUND.search(game)
        if not result or not white or not number or result.group(1) not in SCORE:
            continue
        ending = TERMINATION.search(game)
        ending = ending.group(1) if ending else "?"
        endings[ending] += 1
        if ending in VOID:
            continue
        score = SCORE[result.group(1)]
        rounds[number.group(1)].append(score if white.group(1) == first else 1 - score)
    return [p for p in rounds.values() if len(p) == 2], endings


def elo(score):
    score = min(max(score, 1e-9), 1 - 1e-9)
    return -400 * math.log10(1 / score - 1)


def fit(args):
    import numpy as np

    table = engines(args.engines)
    priors = {n: (row[0], row[1]) for n, row in table.items()
              if row[0] is not None and n not in args.drop}
    matches, endings = [], collections.Counter()
    for a, b, path in match_files(args.out_dir):
        pairs, ends = game_pairs(path, a)
        endings += ends
        if not pairs:
            continue
        scores = [sum(p) / 2 for p in pairs]
        n = len(scores)
        mean = sum(scores) / n
        se_score = math.sqrt(max(sum((x - mean) ** 2 for x in scores) / n / n, 1e-12))
        flat = [x for p in pairs for x in p]
        matches.append(dict(a=a, b=b, n=n, mean=mean, d=elo(mean),
                            se=se_score * 400 / math.log(10) / max(mean * (1 - mean), 1e-6),
                            lo=elo(mean - Z * se_score), hi=elo(mean + Z * se_score),
                            w=flat.count(1.0), l=flat.count(0.0), dr=flat.count(0.5),
                            chain=bool(LEVEL.fullmatch(a) and LEVEL.fullmatch(b)),
                            used=1 - EXTREME < mean < EXTREME))
    players = sorted({x for m in matches for x in (m["a"], m["b"])},
                     key=lambda x: (not LEVEL.fullmatch(x), rating_of(x, table) or 0, x))
    index = {x: i for i, x in enumerate(players)}
    for m in matches:
        if not (LEVEL.fullmatch(m["a"]) or LEVEL.fullmatch(m["b"])) and not args.anchor_matches:
            m["used"] = False
            m["why"] = "anchor v anchor"
    used = [m for m in matches if m["used"]]

    def solve(k, without=None):
        """Ratings, covariance and chi2 with level-level differences divided by k."""
        rows, y, w = [], [], []
        for m in used:
            row = np.zeros(len(players))
            row[index[m["a"]]], row[index[m["b"]]] = 1.0, -1.0
            rows.append(row)
            y.append(m["d"] / k if m["chain"] else m["d"])
            w.append(k * k / m["se"] ** 2 if m["chain"] else 1 / m["se"] ** 2)
        for name, (rating, pm) in priors.items():
            if name in index and name != without:
                row = np.zeros(len(players))
                row[index[name]] = 1.0
                rows.append(row)
                y.append(rating)
                w.append((Z / pm) ** 2)
        A, y, w = np.array(rows), np.array(y), np.array(w)
        normal = A.T @ (A * w[:, None])
        if np.linalg.matrix_rank(normal) < len(players):
            return None
        cov = np.linalg.inv(normal)
        solution = cov @ (A.T @ (w * y))
        return float(np.sum(w * (y - A @ solution) ** 2)), solution, cov, len(y)

    if solve(1.0) is None:
        sys.exit("anchor_games: some players aren't connected to an anchor")
    k = 1.0
    if any(m["chain"] for m in used):
        k = float(min(np.arange(1.0, 3.001, 0.01), key=lambda x: solve(x)[0]))
    chi2, solution, cov, n_obs = solve(k)
    dof = n_obs - len(players) - (k != 1.0)
    birge = math.sqrt(chi2 / dof) if dof > 0 and chi2 > dof else 1.0
    rating = {x: float(solution[i]) for x, i in index.items()}
    pm95 = {x: Z * birge * math.sqrt(cov[i, i]) for x, i in index.items()}
    for m in matches:  # each match's miss, in its own standard errors
        gap = rating[m["a"]] - rating[m["b"]]
        m["z"] = (m["d"] - (k * gap if m["chain"] else gap)) / m["se"]
    kinds = collections.defaultdict(lambda: [0, 0.0])
    for m in matches:
        if not m["used"] and m.get("why") != "anchor v anchor":
            continue
        kind = ("level v level" if m["chain"] else
                "level v anchor" if LEVEL.fullmatch(m["a"]) or LEVEL.fullmatch(m["b"]) else "anchor v anchor")
        kind += "" if m["used"] else " (not in the fit)"
        kinds[kind][0] += 1
        kinds[kind][1] += m["z"] ** 2
    for name, (prior, pm) in priors.items():
        if name in index:
            kinds["human ratings"][0] += 1
            kinds["human ratings"][1] += ((rating[name] - prior) * Z / pm) ** 2

    print("# D-46's strength levels on the Lichess Rapid scale, from borrowed anchors\n")
    print(f"`tools/strength/anchor_games.py fit`. {sum(m['n'] for m in matches):,} game pairs in "
          f"{len(matches)} matches. Terminations: "
          + ", ".join(f"{v:,} {k_}" for k_, v in endings.most_common()) + ".\n")
    print("## The transfer test\n")
    print("Each anchor's rating fitted from the games with its own human rating left out, against "
          "that human rating.\n")
    print("| Anchor | Human rating (95%) | From the games alone (95%) | Difference | z | Verdict |")
    print("| --- | --- | --- | --- | --- | --- |")
    transfer = {}
    for name in players:
        if name not in priors:
            continue
        found = solve(k, without=name)
        if found is None:
            print(f"| {name} | {priors[name][0]:.0f} ± {priors[name][1]:.0f} | not connected | | | |")
            continue
        _, alone, alone_cov, _ = found
        i = index[name]
        se_alone = birge * math.sqrt(alone_cov[i, i])
        diff = float(alone[i]) - priors[name][0]
        z = diff / math.sqrt(se_alone ** 2 + (priors[name][1] / Z) ** 2)
        transfer[name] = dict(human=priors[name][0], games=float(alone[i]), pm95=Z * se_alone, z=z)
        print(f"| {name} | {priors[name][0]:.0f} ± {priors[name][1]:.0f} | {alone[i]:.0f} ± "
              f"{Z * se_alone:.0f} | {diff:+.0f} | {z:+.1f} | "
              f"{'consistent' if abs(z) < 2 else 'inconsistent'} |")

    print("\n## The levels\n")
    print("| Level | Lichess Rapid rating | 95% | Offset |")
    print("| --- | --- | --- | --- |")
    for name in players:
        if LEVEL.fullmatch(name):
            nominal = rating_of(name, table)
            print(f"| {name} | {rating[name]:.0f} | ± {pm95[name]:.0f} | {rating[name] - nominal:+.0f} |")
    print(f"\nLevel-against-level differences are divided by **k = {k:.2f}** (fitted). "
          f"χ² = {chi2:.1f} on {dof} degrees of freedom"
          + (f"; intervals widened by {birge:.2f}." if birge > 1 else "."))
    if args.drop:
        print(f"Human ratings dropped (their games kept): {', '.join(sorted(args.drop))}.")

    print("\n## Where the misfit is\n")
    print("χ² by kind of measurement: if the Elo model held and the errors were right, each would be "
          "about its count.\n")
    print("| Measurements | Count | χ² |")
    print("| --- | --- | --- |")
    for kind, (count, total) in sorted(kinds.items()):
        print(f"| {kind} | {count} | {total:.0f} |")
    print("\nThe ten matches the fit misses most (z: the observed difference less the fitted one, in "
          "its standard errors; positive means A did better than the fit says):\n")
    print("| A | B | A's score | Observed | Fitted | z |")
    print("| --- | --- | --- | --- | --- | --- |")
    for m in sorted(used, key=lambda m: -abs(m["z"]))[:10]:
        gap = rating[m["a"]] - rating[m["b"]]
        fitted = k * gap if m["chain"] else gap
        print(f"| {m['a']} | {m['b']} | {100 * m['mean']:.1f}% | {m['d']:+.0f} | {fitted:+.0f} | {m['z']:+.1f} |")

    print("\n## The anchors in the joint fit\n")
    print("| Anchor | Human rating | Joint fit (95%) |")
    print("| --- | --- | --- |")
    for name in players:
        if not LEVEL.fullmatch(name):
            human = f"{priors[name][0]:.0f} ± {priors[name][1]:.0f}" if name in priors else "dropped"
            print(f"| {name} | {human} | {rating[name]:.0f} ± {pm95[name]:.0f} |")

    levels = [x for x in players if LEVEL.fullmatch(x)]
    by_pair = {(m["a"], m["b"]): m for m in matches}
    print("\n## The chain\n")
    print("| Lower | Higher | Higher's score | Elo gap (95%) | Higher is stronger |")
    print("| --- | --- | --- | --- | --- |")
    for lower, higher in zip(levels, levels[1:]):
        m = by_pair.get((lower, higher))
        if m is None:
            print(f"| {lower} | {higher} | not played | | |")
            continue
        score, gap, lo, hi = 1 - m["mean"], -m["d"], -m["hi"], -m["lo"]
        verdict = "yes" if lo > 0 else ("no" if hi < 0 else "not resolved")
        print(f"| {lower} | {higher} | {100 * score:.1f}% | {gap:+.0f} ({lo:+.0f}, {hi:+.0f}) | {verdict} |")

    print("\n## Matches\n")
    print("| A | B | Pairs | W-L-D (A's) | A's score | Elo A−B (95%) | In fit |")
    print("| --- | --- | --- | --- | --- | --- | --- |")
    for m in matches:
        print(f"| {m['a']} | {m['b']} | {m['n']} | {m['w']}-{m['l']}-{m['dr']} | {100 * m['mean']:.1f}% | "
              f"{m['d']:+.0f} ({m['lo']:+.0f}, {m['hi']:+.0f}) | "
              f"{'yes' if m['used'] else 'no: ' + m.get('why', 'lopsided')} |")
    if args.json:
        with open(args.json, "w", encoding="utf-8") as fh:
            json.dump(dict(k=k, chi2=chi2, dof=dof, birge=birge, dropped=sorted(args.drop),
                           ratings={x: [rating[x], pm95[x]] for x in players}, transfer=transfer),
                      fh, indent=1)


def counts(args):
    tally = collections.defaultdict(lambda: [0, 0, 0])
    for name in sorted(os.listdir(args.out_dir)):
        if not name.endswith(".pgn"):
            continue
        first, second = (x.replace("_", " ") if x.startswith("level_") else x
                         for x in name[:-4].split("__"))
        text = open(os.path.join(args.out_dir, name), encoding="utf-8", errors="replace").read()
        for game in text.split("[Event ")[1:]:
            result, white = RESULT.search(game), WHITE.search(game)
            if not result or not white or result.group(1) == "*":
                continue
            score = {"1-0": 1.0, "0-1": 0.0, "1/2-1/2": 0.5}[result.group(1)]
            if white.group(1) != first:
                score = 1 - score
            tally[(first, second)][0 if score == 1 else 1 if score == 0 else 2] += 1
    print("first\tsecond\twins\tlosses\tdraws")
    for (a, b), (w, l, d) in tally.items():
        print(f"{a}\t{b}\t{w}\t{l}\t{d}")


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    commands = parser.add_subparsers(dest="command", required=True)
    p = commands.add_parser("plan")
    p.add_argument("engines")
    p.add_argument("--levels", required=True, help="LOW:HIGH:STEP")
    p.add_argument("--games", type=int, default=800)
    p.add_argument("--anchor-games", type=int, default=1000)
    p.add_argument("--reach", type=float, default=200)
    p.add_argument("--anchor-reach", type=float, default=300,
                   help="anchor-v-anchor pairs within this gap (negative: none; they are left out of the fit)")
    p.add_argument("--expect", help="a TSV of level settings and the ratings to pair them by, in place of "
                   "the settings: where an earlier run's fit puts them (a setting of 2200 played about 1930)")
    p = commands.add_parser("run")
    p.add_argument("engines")
    p.add_argument("pairings")
    p.add_argument("out_dir")
    p.add_argument("--openings", required=True)
    p.add_argument("--parallel", type=int, default=1)
    p.add_argument("--concurrency", type=int, default=os.cpu_count())
    p.add_argument("--games", type=int, default=0)
    p = commands.add_parser("counts")
    p.add_argument("out_dir")
    p = commands.add_parser("fit")
    p.add_argument("engines")
    p.add_argument("out_dir")
    p.add_argument("--json", default="")
    p.add_argument("--drop", action="append", default=[])
    p.add_argument("--anchor-matches", action="store_true")
    args = parser.parse_args()
    {"plan": plan, "run": run, "counts": counts, "fit": fit}[args.command](args)


if __name__ == "__main__":
    main()

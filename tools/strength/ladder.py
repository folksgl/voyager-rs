#!/usr/bin/env python3
"""D-46's engine ladder: every strength level's rating on an engine list, fitted jointly.

usage: ladder.py COUNTS.jsonl ANCHORS.tsv LIST > ladder.md

COUNTS.jsonl is `tools/gauntlet/gauntlet counts ID...` output. A Voyager side is a strength level
when its options hold `UCI_LimitStrength=true` and `UCI_Elo=N`. Any other side is the engine and
branch it names, and gets the anchor rating ANCHORS.tsv gives it on LIST, if there is one. Tests
between the same two players are pooled, whichever side was dev.

**Stockfish's own strength levels are anchors on CCRL Blitz.** Stockfish's `UCI_Elo` was fitted
to games against Stash versions on CCRL Blitz and "covers CCRL Blitz Elo from 1320 to 3190,
approximately" (its `search.h`). So a Stockfish side at `UCI_Elo=N` is anchored at N, with a
list +/- of `STOCKFISH_PM95`: a guess, since Stockfish publishes no error for the fit, which was
made with an older Stockfish. The Stash builds that bench reliably on the workers are all above
about 2900 (docs/strength.md), so these are the anchors the lower levels can meet.

Each pairing gives an Elo difference and its standard error from the pentanomial pair counts:
each opening is played twice with colours reversed, so pairs are the independent unit. The
levels' ratings are the weighted least-squares solution of all the differences, with the anchors
held at their list ratings. So a level that never met an anchor is still rated through the levels
it played. Pairings scoring above 97% or below 3% are shown but left out of the fit, where the
logistic difference stops being informative.

Two things come out:
- **The chain:** each pair of neighbouring levels. The higher level should score above 50%, and
  that is the monotonicity check.
- **The ratings:** each level on LIST, with a 95% interval. A pairing with an anchor carries the
  anchor's list +/- as well as its game noise. When the pairings disagree more than those errors
  allow (chi2 above its degrees of freedom), the intervals are widened by sqrt(chi2 / dof).

**Self-play inflation.** Levels of one engine overstate their gaps to each other: they share an
evaluation and a search, so a stronger level exploits a weaker one's blind spots more than another
engine would. When two or more levels have met other engines, every level-against-level difference
is divided by a factor k, fitted with the ratings (the k that minimises chi2 on a grid from 1 to
3). The chain's verdicts are reported uncorrected, since k doesn't change their signs.
"""
import json
import math
import re
import sys
from collections import defaultdict

import numpy as np

Z = 1.959964
EXTREME = 0.97
STOCKFISH_PM95 = 100.0
STOCKFISH_LIST = "CCRL Blitz"


def elo(score):
    score = min(max(score, 1e-9), 1 - 1e-9)
    return -400 * math.log10(1 / score - 1)


def player(engine, branch, options):
    level = re.search(r"UCI_Elo=(\d+)", options or "")
    if "UCI_LimitStrength=true" in (options or "") and level:
        if engine == "Voyager":
            return f"level {level.group(1)}"
        return f"{engine} {branch} UCI_Elo={level.group(1)}"
    return f"{engine} {branch}"


def level_of(name):
    return int(name.split()[1]) if name.startswith("level ") else None


def main():
    counts_path, anchors_path, target = sys.argv[1], sys.argv[2], sys.argv[3]
    anchors = {}
    for line in open(anchors_path, encoding="utf-8"):
        if line.startswith("#") or not line.strip():
            continue
        engine, branch, scale, rating, pm95, _games, _name = line.rstrip("\n").split("\t")
        if scale == target:
            anchors[f"{engine} {branch}"] = (int(rating), float(pm95))

    # Pairings keyed (a, b) with a < b; pentanomial counts from a's side.
    pooled = defaultdict(lambda: dict(LL=0, LD=0, DD=0, DW=0, WW=0, W=0, L=0, D=0, tests=[]))
    for line in open(counts_path, encoding="utf-8"):
        if not line.strip():
            continue
        t = json.loads(line)
        if t["games"] == 0:
            continue
        dev = player("Voyager", t["dev_branch"], t["options"])
        base = player(t["engine"], t["branch"], t.get("base_options"))
        for name in (dev, base):
            found = re.match(r"Stockfish \S+ UCI_Elo=(\d+)$", name)
            if found and target == STOCKFISH_LIST:
                anchors[name] = (int(found.group(1)), STOCKFISH_PM95)
        flip = dev > base
        p = pooled[(base, dev) if flip else (dev, base)]
        if flip:
            p["LL"] += t["WW"]; p["LD"] += t["DW"]; p["DD"] += t["DD"]; p["DW"] += t["LD"]; p["WW"] += t["LL"]
            p["W"] += t["L"]; p["L"] += t["W"]; p["D"] += t["D"]
        else:
            for k in ("LL", "LD", "DD", "DW", "WW", "W", "L", "D"):
                p[k] += t[k]
        p["tests"].append(f'{t["id"]}{"*" if t.get("error") else ""}')

    pairings = []
    for (a, b), p in sorted(pooled.items()):
        pairs = [(p["LL"], 0.0), (p["LD"], 0.25), (p["DD"], 0.5), (p["DW"], 0.75), (p["WW"], 1.0)]
        n = sum(c for c, _ in pairs)
        mean = sum(c * s for c, s in pairs) / n
        var = sum(c * (s - mean) ** 2 for c, s in pairs) / n / n
        se_score = math.sqrt(max(var, 1e-12))
        d = elo(mean)
        se_d = se_score * 400 / math.log(10) / max(mean * (1 - mean), 1e-6)
        pairings.append(dict(a=a, b=b, p=p, n=n, mean=mean, d=d, se=se_d,
                             lo=elo(mean - Z * se_score), hi=elo(mean + Z * se_score),
                             used=1 - EXTREME < mean < EXTREME))

    players = sorted({x for q in pairings for x in (q["a"], q["b"])},
                     key=lambda x: (level_of(x) is None, level_of(x) or 0, x))
    free = [x for x in players if x not in anchors]
    index = {x: i for i, x in enumerate(free)}
    # One row per pairing: the free players' coefficients, the difference less any anchor, its
    # standard error (game noise plus the anchor's own), and whether it is level against level.
    rows = []
    for q in pairings:
        if not q["used"]:
            continue
        row = np.zeros(len(free))
        value, variance = q["d"], q["se"] ** 2
        for name, sign in ((q["a"], 1.0), (q["b"], -1.0)):
            if name in anchors:
                value -= sign * anchors[name][0]
                variance += (anchors[name][1] / Z) ** 2
            else:
                row[index[name]] += sign
        if row.any():
            rows.append((row, value, variance, level_of(q["a"]) is not None and level_of(q["b"]) is not None))

    def solve(k):
        """The ratings with level-against-level differences divided by k, and the fit's chi2."""
        A = np.array([r for r, *_ in rows])
        y = np.array([v / k if chain else v for _, v, _, chain in rows])
        w = np.array([k * k / var if chain else 1 / var for _, _, var, chain in rows])
        normal = A.T @ (A * w[:, None])
        if np.linalg.matrix_rank(normal) < len(free):
            return None
        cov = np.linalg.inv(normal)
        solution = cov @ (A.T @ (w * y))
        return float(np.sum(w * (y - A @ solution) ** 2)), solution, cov

    rating, se, k, chi2, dof, birge = {}, {}, 1.0, None, None, 1.0
    cross = {level_of(x) for (r, _, _, chain) in rows if not chain for x, c in zip(free, r) if c}
    if rows and solve(1.0) is None:
        print(f"_Not every player is connected to an anchor: no ratings, only the pairings._\n")
    elif rows:
        # Levels of one engine overstate their gaps to each other (self-play inflation). With
        # two or more levels rated against other engines, k is fitted: the grid minimum of chi2.
        if len(cross - {None}) >= 2 and any(chain for *_, chain in rows):
            k = min(np.arange(1.0, 3.001, 0.01), key=lambda x: solve(x)[0])
        chi2, solution, cov = solve(k)
        for name, i in index.items():
            rating[name], se[name] = solution[i], math.sqrt(cov[i, i])
        dof = len(rows) - len(free) - (k != 1.0)
        # When the pairings disagree more than their errors allow, every interval is widened by
        # the Birge ratio sqrt(chi2 / dof), as if each error had been understated by that factor.
        birge = math.sqrt(chi2 / dof) if dof and chi2 > dof else 1.0
        se = {name: x * birge for name, x in se.items()}

    print(f"# D-46's strength levels on the {target} scale (`tools/strength/ladder.py`)\n")
    print("## Pairings\n")
    print("| A | B | Tests | Games | W-L-D (A's) | Pairs LL/LD/DD/DW/WW | A's score | Elo A−B (95% CI) | In fit |")
    print("| --- | --- | --- | --- | --- | --- | --- | --- | --- |")
    for q in pairings:
        p = q["p"]
        print(f"| {q['a']} | {q['b']} | {','.join(p['tests'])} | {p['W'] + p['L'] + p['D']} | "
              f"{p['W']}-{p['L']}-{p['D']} | {p['LL']}/{p['LD']}/{p['DD']}/{p['DW']}/{p['WW']} | "
              f"{100 * q['mean']:.1f}% | {q['d']:+.0f} ({q['lo']:+.0f}, {q['hi']:+.0f}) | "
              f"{'yes' if q['used'] else 'no: lopsided'} |")

    levels = [x for x in players if level_of(x) is not None]
    print("\n## The chain\n")
    print("| Lower | Higher | Higher's score | Elo gap (95% CI) | Higher is stronger |")
    print("| --- | --- | --- | --- | --- |")
    by_pair = {(q["a"], q["b"]): q for q in pairings}
    for lower, higher in zip(levels, levels[1:]):
        q = by_pair.get((lower, higher)) or by_pair.get((higher, lower))
        if q is None:
            print(f"| {lower} | {higher} | not played | | |")
            continue
        sign = -1 if q["a"] == lower else 1
        score = q["mean"] if sign == 1 else 1 - q["mean"]
        gap, lo, hi = sign * q["d"], sign * (q["lo"] if sign == 1 else q["hi"]), sign * (q["hi"] if sign == 1 else q["lo"])
        verdict = "yes" if lo > 0 else ("no" if hi < 0 else "not resolved")
        print(f"| {lower} | {higher} | {100 * score:.1f}% | {gap:+.0f} ({lo:+.0f}, {hi:+.0f}) | {verdict} |")

    if rating:
        print(f"\n## Ratings on {target}\n")
        print("| Player | Rating | 95% CI | Anchor |")
        print("| --- | --- | --- | --- |")
        for name in players:
            if name in anchors:
                r, pm = anchors[name]
                print(f"| {name} | {r} | ± {pm:.0f} (the list's) | yes |")
            else:
                print(f"| {name} | {rating[name]:.0f} | ± {Z * se[name]:.0f} | |")
        print(f"\nLevel-against-level differences are divided by **k = {k:.2f}** (self-play inflation,"
              " fitted)." if k != 1.0 else "\nNo self-play correction (k = 1): too few levels met other engines.")
        if dof:
            note = " (the pairings disagree more than their errors explain)" if chi2 > 2 * dof + 3 else ""
            print(f"Consistency: χ² = {chi2:.1f} on {dof} degrees of freedom{note}."
                  + (f" The intervals are widened by √(χ²/dof) = {birge:.2f}." if birge > 1 else ""))


if __name__ == "__main__":
    main()

#!/usr/bin/env python3
"""Voyager's rating on one list from the gauntlet's fixed-games tests (docs/gauntlet.md).

usage: fit.py COUNTS.jsonl ANCHORS.tsv LIST > estimate.md

COUNTS.jsonl is `gauntlet counts ID...` output (one test per line). ANCHORS.tsv lists each
opponent's rating on each list, keyed by (engine, branch). LIST names the scale: "CCRL Blitz",
"CCRL 40/15" or "CEGT 40/20". Tests against the same (engine, branch) are pooled; an opponent
with no rating on LIST is shown but not used.

Per opponent: the score and logistic Elo difference, with a 95% CI from the pentanomial pair
counts (each opening is played twice with colours reversed, so pairs are the independent unit).
Each opponent then implies a Voyager rating, anchor + difference, and the implied ratings are
combined by inverse-variance weighting.

Two intervals:
- statistical: game noise only, the anchors taken as exact;
- with anchor uncertainty: each anchor's list +/- (a 95% interval) added in quadrature. The
  anchors' errors are correlated (one rating pool), so that term is the weighted mean of their
  standard errors, not shrunk by their number.

Lines from perf-profile/elo/counts.jsonl (the v1.0.0 run) carry `tag` and no `engine`; they read
as Stash at that tag, so the older estimate can be re-derived.
"""
import json
import math
import sys
from collections import defaultdict

Z = 1.959964


def elo(score):
    score = min(max(score, 1e-9), 1 - 1e-9)
    return -400 * math.log10(1 / score - 1)


def delo_dscore(score):
    return 400 / math.log(10) / (score * (1 - score))


def main():
    counts_path, anchors_path, target = sys.argv[1], sys.argv[2], sys.argv[3]
    anchors = {}
    for line in open(anchors_path):
        if line.startswith("#") or not line.strip():
            continue
        engine, branch, scale, rating, pm95, games, name = line.rstrip("\n").split("\t")
        if scale == target:
            anchors[(engine, branch)] = (int(rating), float(pm95), int(games), name)

    pooled = defaultdict(lambda: dict(LL=0, LD=0, DD=0, DW=0, WW=0, W=0, L=0, D=0, games=0, tests=[], tc=set()))
    for line in open(counts_path):
        if not line.strip():
            continue
        t = json.loads(line)
        if t["games"] == 0:
            continue
        key = (t.get("engine", "Stash"), t.get("branch", t.get("tag")))
        p = pooled[key]
        for k in ("LL", "LD", "DD", "DW", "WW", "W", "L", "D", "games"):
            p[k] += t[k]
        # An OpenBench error flag can be set after games were played (a worker disconnect, say);
        # the games already counted stand, marked *.
        p["tests"].append(f'{t["id"]}{"*" if t.get("error") else ""}')
        p["tc"].add(t.get("tc", "?"))

    rows, est = [], []
    for key, p in sorted(pooled.items(), key=lambda kv: -anchors.get(kv[0], (0,))[0]):
        pairs = [(p["LL"], 0.0), (p["LD"], 0.25), (p["DD"], 0.5), (p["DW"], 0.75), (p["WW"], 1.0)]
        n = sum(c for c, _ in pairs)
        mean = sum(c * s for c, s in pairs) / n
        se_score = math.sqrt(sum(c * (s - mean) ** 2 for c, s in pairs) / n / n)
        d, se_d = elo(mean), se_score * delo_dscore(mean)
        lo, hi = elo(mean - Z * se_score), elo(mean + Z * se_score)
        rows.append((key, p, mean, d, se_d, lo, hi))
        if key in anchors:
            a, a95, _, _ = anchors[key]
            est.append((f"{key[0]} {key[1]}", a + d, se_d, a95 / Z, abs(d)))

    tcs = sorted(set().union(*(p["tc"] for _, p, *_ in rows))) if rows else []
    print(f"# Voyager on the {target} scale, from OpenBench fixed-games tests ({', '.join(tcs)})\n")
    print(f"| Opponent | {target} | Tests | Games | W-L-D | Pairs LL/LD/DD/DW/WW | Score | Draws | Elo diff (95% CI) | Implied Voyager |")
    print("| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |")
    for key, p, mean, d, se_d, lo, hi in rows:
        if key in anchors:
            a, a95, games, name = anchors[key]
            rating = f"{a} ± {a95:.0f} ({name}, {games} games)"
            implied = f"{a + d:.0f} ± {Z * math.hypot(se_d, a95 / Z):.0f}"
        else:
            rating, implied = "not listed", "n/a"
        draws = 100 * p["D"] / max(1, p["W"] + p["L"] + p["D"])
        print(f"| {key[0]} {key[1]} | {rating} | {','.join(p['tests'])} | {p['games']} | "
              f"{p['W']}-{p['L']}-{p['D']} | {p['LL']}/{p['LD']}/{p['DD']}/{p['DW']}/{p['WW']} | "
              f"{100 * mean:.1f}% | {draws:.0f}% | {d:+.1f} ({lo:+.0f}, {hi:+.0f}) | {implied} |")

    if not est:
        print("\nNo opponent has a rating on this list.")
        return
    w = [1 / (s * s) for _, _, s, _, _ in est]
    r = sum(wi * x for wi, (_, x, _, _, _) in zip(w, est)) / sum(w)
    stat_se = math.sqrt(1 / sum(w))
    anchor_se = sum(wi * asd for wi, (_, _, _, asd, _) in zip(w, est)) / sum(w)
    chi2 = sum(((x - r) / s) ** 2 for _, x, s, _, _ in est)
    weights = ", ".join(f"{name} {100 * wi / sum(w):.0f}%" for wi, (name, *_) in zip(w, est))
    print(f"\n**Combined** ({weights}): **{r:.0f}**, statistical 95% CI ±{Z * stat_se:.1f}, "
          f"with anchor uncertainty ±{Z * math.hypot(stat_se, anchor_se):.1f}."
          + (f" Consistency χ² = {chi2:.1f} on {len(est) - 1} dof"
             + (" (the opponents disagree more than game noise explains)." if chi2 > 2 * (len(est) - 1) + 3 else ".")
             if len(est) > 1 else ""))


if __name__ == "__main__":
    main()

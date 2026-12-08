#!/usr/bin/env python3
"""Relabels D-46's strength table from anchor games: the settings stay, the ratings change.

Calibration v2, Phase 3's last step. fit2.py's table gives each setting (a node budget and a
temperature) the rating of the humans whose mean loss it matches. anchor_games.py measured where
those settings actually play on the Lichess Rapid scale, and they don't play there: settings
100 points apart play about 65 apart, too strong at the bottom and too weak at the top. This
keeps the settings and replaces the ratings:

1. **The measured curve.** Each played setting's rating from `anchor_games.py fit --json` (every
   anchor, the user's choice on 2026-12-08: the four lowest fail the transfer test, all in the same
   direction, and the "consistent" set leaves the bottom 500 points to level-against-level games
   alone). It is smoothed by local linear regression over the settings (Gaussian, --bandwidth 75):
   one level's rating carries the noise of its own matches, its neighbours' don't.
2. **Above the measured range,** the offset at the strongest played setting is carried up (the
   user's choice): from settings 2000 to 2300 it held at about -270, and nothing rated above
   about 1850 by people was there to say otherwise.
3. **The new rows.** Every --step points from the first multiple of --step the weakest setting
   reaches, and one at the strongest setting's own rating: each row's setting is where the
   smoothed curve reaches its rating, with nodes and temperature interpolated linearly between
   the fitted rows (as `strength::interpolate` does between rows).

    relabel.py FIT2.json ANCHOR_FIT.json [--bandwidth 75] [--step 50] > RELABEL.md
writes the report and the Rust TABLE rows, and with --json the rows and the curve.

Two things change that the anchor games didn't play: a level now opens from its label's book
group (the book is keyed by UCI_Elo), not its setting's, and settings between the played ones
are interpolated. Both are small beside the measurement's own error, which the report gives
for every row (the anchor fit's 95% interval, widened for the anchors' disagreement).
"""

import argparse
import json
import math
import sys

import numpy as np


def local_linear(x, y, at, bandwidth):
    """Local linear regression of y on x, evaluated at each point of `at`."""
    out = []
    for c in np.atleast_1d(at):
        d = x - c
        w = np.exp(-0.5 * (d / bandwidth) ** 2)
        s0, s1, s2 = w.sum(), (w * d).sum(), (w * d * d).sum()
        weights = w * (s2 - d * s1) / (s0 * s2 - s1 * s1)
        out.append(float(weights @ y))
    return np.array(out)


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("fit2", help="fit2.py's JSON: the settings, by their move-quality rating")
    parser.add_argument("anchor_fit", help="anchor_games.py fit --json over games played with those settings")
    parser.add_argument("--bandwidth", type=float, default=75.0)
    parser.add_argument("--step", type=int, default=50)
    parser.add_argument("--json", help="write the rows and the curve here")
    args = parser.parse_args()

    rows = json.load(open(args.fit2, encoding="utf-8"))["rows"]
    settings = np.array([r[0] for r in rows], dtype=float)
    nodes = np.array([r[1] for r in rows], dtype=float)
    temperature = np.array([r[2] for r in rows], dtype=float)
    fitted = json.load(open(args.anchor_fit, encoding="utf-8"))
    played = sorted((int(name.split()[1]), v[0], v[1]) for name, v in fitted["ratings"].items()
                    if name.startswith("level "))
    s = np.array([p[0] for p in played], dtype=float)
    measured = np.array([p[1] for p in played])
    error = np.array([p[2] for p in played])
    if not set(s) <= set(settings):
        sys.exit("relabel: a played level is not one of the fitted settings")

    smooth = local_linear(s, measured, s, args.bandwidth)
    if not all(np.diff(smooth) > 0):
        sys.exit("relabel: the smoothed curve does not rise at every played setting")
    top = s[-1]
    # Every fitted setting's rating: the smoothed curve where played, the top offset carried up.
    def rating(setting):
        setting = np.asarray(setting, dtype=float)
        inside = np.interp(setting, s, smooth)
        return np.where(setting > top, smooth[-1] + (setting - top), inside)

    def setting_for(target):
        grid = np.linspace(settings[0], settings[-1], 20001)
        return float(np.interp(target, rating(grid), grid))

    def interpolated(setting):
        return (float(np.interp(setting, settings, nodes)), float(np.interp(setting, settings, temperature)))

    low, high = float(rating(settings[0])), float(rating(settings[-1]))
    if settings[0] < s[0]:
        sys.exit("relabel: settings below the weakest played level are unmeasured")
    labels = list(range(int(math.ceil(low / args.step) * args.step), int(high) + 1, args.step))
    if labels[-1] != round(high):
        labels.append(round(high))
    new_rows, report = [], []
    for label in labels:
        at = settings[-1] if label == labels[-1] else setting_for(label)
        n, t = interpolated(at)
        measured_here = at <= top
        new_rows.append((label, int(round(n)), int(round(t))))
        report.append({"elo": label, "setting": at, "nodes": int(round(n)), "temperature": int(round(t)),
                       "measured": bool(measured_here),
                       "pm95": float(np.interp(at, s, error)) if measured_here else None})
    nodes_rise = all(a[1] <= b[1] for a, b in zip(new_rows, new_rows[1:]))

    print("# D-46 strength table v2, relabelled from anchor games (`tools/strength/relabel.py`)\n")
    print(f"Settings: `{args.fit2}`. Measured: `{args.anchor_fit}` (k = {fitted['k']:.2f}, "
          f"chi2 {fitted['chi2']:.0f} on {fitted['dof']}, intervals widened by {fitted['birge']:.2f}). "
          f"Smoothed over settings with bandwidth {args.bandwidth:.0f}; above setting {top:.0f}, its offset "
          f"({smooth[-1] - top:+.0f}) carried up.\n")
    print("## The measured curve\n")
    print("| Setting | Measured (95%) | Smoothed | Offset |")
    print("| --- | --- | --- | --- |")
    for a, m, e, sm in zip(s, measured, error, smooth):
        print(f"| {a:.0f} | {m:.0f} ± {e:.0f} | {sm:.0f} | {sm - a:+.0f} |")
    print("\n## The new rows\n")
    print("| UCI_Elo | Setting (fit2's rating) | Nodes | τ (millionths) | 95% |")
    print("| --- | --- | --- | --- | --- |")
    for r in report:
        interval = f"± {r['pm95']:.0f}" if r["measured"] else "not measured (offset carried)"
        print(f"| {r['elo']} | {r['setting']:.0f} | {r['nodes']:,} | {r['temperature']:,} | {interval} |")
    print(f"\n{len(new_rows)} rows, {new_rows[0][0]} to {new_rows[-1][0]}; nodes never fall: "
          f"{'yes' if nodes_rise else 'NO'}.\n")
    print("```rust")
    for elo, n, t in new_rows:
        print(f"    Row {{ elo: {elo}, nodes: {n}, temperature: {t} }},")
    print("```")
    if args.json:
        with open(args.json, "w", encoding="utf-8") as fh:
            json.dump({"fit2": args.fit2, "anchor_fit": args.anchor_fit, "bandwidth": args.bandwidth,
                       "rows": new_rows, "report": report,
                       "curve": [{"setting": float(a), "measured": float(m), "pm95": float(e), "smoothed": float(sm)}
                                 for a, m, e, sm in zip(s, measured, error, smooth)]}, fh, indent=1)
    if not nodes_rise:
        sys.exit("relabel: nodes fall between rows")


if __name__ == "__main__":
    main()

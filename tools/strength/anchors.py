#!/usr/bin/env python3
"""Rates Lichess BOT accounts on the human Rapid scale, for D-46's borrowed anchors.

Some open-source bots have played thousands of rated rapid games against people, so their
ratings were earned in the same pool the strength levels are calibrated to. Played against
Voyager's levels, a bot like that carries those human results across. Its profile rating
mixes in games against other bots, though, so this rates each bot from its games against
humans alone.

    anchors.py extract MONTH.pgn.zst [MONTH ...] OUT_DIR
        One process per month. Writes OUT_DIR/bot-games-YYYY-MM.tsv.gz, every rated rapid game
        with a BOT on at least one side, and a JSON summary beside each.
    anchors.py rate OUT_DIR [--min-games N]
        Prints a Markdown table of every bot with at least N games against established humans:
        its maximum-likelihood performance rating against them, with a 95% interval, its mean
        listed rating, how far its monthly performances spread, how many different people it
        played, and how often a game repeated an earlier one move for move (people replaying a
        known win against a bot that always plays the same moves).
    anchors.py games OUT_DIR BOT OUT.tsv
        Writes one bot's games against humans, for checking a reproduction against them.

Rows of bot-games (tab-separated, no header):
    month, game id, white, black, white title, black title, white rating, black rating,
    white rating change, black rating change, result, termination, time control, moves (SAN,
    space-separated, comments dropped). A human's name is replaced by the first 12 hex digits
    of its SHA-256: enough to count opponents, and no names are kept.

A human counts as established when their rating could have changed by at most 15 points in
the game, whatever its result: their K (rating change per point of score above expectation) is
read from the change they got, and K * max(E, 1 - E), the larger of the changes a win or a loss
would have brought, must be at most 15. Filtering on the change itself, as sample.py does for
positions, keeps more of the games a human lost (upsets move ratings further), which here would
inflate the bot. Games that were abandoned, unterminated or ended for a rules infraction are
dropped, as there.

Run it with the training virtualenv's Python, isolated, from outside the data directory:
    ../training/.venv/bin/python -I tools/strength/anchors.py extract RAW/*.pgn.zst OUT_DIR
"""

import argparse
import collections
import gzip
import hashlib
import json
import math
import multiprocessing
import os
import re
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from sample import DROPPED_TERMINATIONS, RESULTS, month as rapid_games  # noqa: E402

COMMENT = re.compile(rb"\{[^}]*\}")
MOVE_NUMBER = re.compile(rb"\d+\.(?:\.\.)?")
ANNOTATION = re.compile(rb"[?!]+")
MONTH_NAME = re.compile(r"(\d{4}-\d{2})")
ESTABLISHED = 15  # the most a human's rating may change in the game

# Open-source bots that search a fixed depth or number of nodes, so a copy plays the same moves
# on any hardware. The rest of the table is context.
SHORTLIST = {
    "partner3615diago": "github.com/iAPX/Partner",
    "dala-700": "github.com/hrschubert/dala-training",
    "dala-900": "github.com/hrschubert/dala-training",
    "dala-1100": "github.com/hrschubert/dala-training",
    "dala-1300": "github.com/hrschubert/dala-training",
    "usunfish-l0": "github.com/fizban99/numworks_usunfish",
    "usunfish-l1": "github.com/fizban99/numworks_usunfish",
    "sargon-1ply": "github.com/herohde/morlock",
    "sargon-2ply": "github.com/herohde/morlock",
    "sargon-3ply": "github.com/herohde/morlock",
    "bernstein-2ply": "github.com/herohde/morlock",
    "bernstein-4ply": "github.com/herohde/morlock",
    "turochamp-1ply": "github.com/herohde/morlock",
    "turochamp-2ply": "github.com/herohde/morlock",
    "maia1": "lc0 + maia-1100, go nodes 1",
    "maia5": "lc0 + maia-1500, go nodes 1",
    "maia9": "lc0 + maia-1900, go nodes 1",
    "maia9_10n": "lc0 + maia-1900, 10 nodes",
    "maia9_30n": "lc0 + maia-1900, 30 nodes",
}


def pseudonym(name):
    return hashlib.sha256(name).hexdigest()[:12].encode()


def moves_only(movetext):
    """The movetext's SAN moves, space-separated, without comments, numbers or the result."""
    text = MOVE_NUMBER.sub(b" ", COMMENT.sub(b" ", movetext))
    tokens = [ANNOTATION.sub(b"", t) for t in text.split()]
    return b" ".join(t for t in tokens if t and t not in RESULTS and t != b"*")


def extract_month(job):
    path, out_dir = job
    name = MONTH_NAME.search(os.path.basename(path)).group(1)
    out = os.path.join(out_dir, f"bot-games-{name}.tsv.gz")
    counts = collections.Counter()
    start = time.time()
    with gzip.open(out + ".part", "wb", compresslevel=6) as sink:
        for headers, movetext in rapid_games(path):
            counts["rapid"] += 1
            white_bot = headers.get(b"WhiteTitle") == b"BOT"
            black_bot = headers.get(b"BlackTitle") == b"BOT"
            if not (white_bot or black_bot):
                continue
            counts["bot_vs_bot" if white_bot and black_bot else "bot_vs_human"] += 1
            white, black = headers.get(b"White", b"?"), headers.get(b"Black", b"?")
            row = [name.encode(), headers.get(b"Site", b"").rsplit(b"/", 1)[-1],
                   white if white_bot else pseudonym(white),
                   black if black_bot else pseudonym(black),
                   headers.get(b"WhiteTitle", b"-"), headers.get(b"BlackTitle", b"-"),
                   headers.get(b"WhiteElo", b"?"), headers.get(b"BlackElo", b"?"),
                   headers.get(b"WhiteRatingDiff", b"?"), headers.get(b"BlackRatingDiff", b"?"),
                   headers.get(b"Result", b"*"), headers.get(b"Termination", b"?"),
                   headers.get(b"TimeControl", b"-"), moves_only(movetext)]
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
            print(f"anchors: {summary['month']}: {summary['rapid']:,} rapid games, "
                  f"{summary.get('bot_vs_human', 0):,} bot v human, "
                  f"{summary.get('bot_vs_bot', 0):,} bot v bot, {summary['seconds']} s",
                  file=sys.stderr, flush=True)


def established(diff, own, opponent, score):
    """Whether a player's rating could have moved by at most ESTABLISHED in this game, whatever
    its result (see the module notes)."""
    e = 1.0 / (1.0 + 10.0 ** ((opponent - own) / 400.0))
    surprise = score - e
    if abs(surprise) < 0.05:  # a near-expected result says little about K: keep small changes
        return abs(diff) <= 2
    return abs(diff) / abs(surprise) * max(e, 1 - e) <= ESTABLISHED


def as_int(text):
    try:
        return int(text)
    except ValueError:
        return None


def human_games(out_dir):
    """Yields (month, game, bot, bot rating, human, human rating, bot's score, moves, bot is
    white) for every kept game between a bot and an established human."""
    for name in sorted(os.listdir(out_dir)):
        if not (name.startswith("bot-games-") and name.endswith(".tsv.gz")):
            continue
        with gzip.open(os.path.join(out_dir, name), "rt", encoding="utf-8") as fh:
            for line in fh:
                (month, game, white, black, white_title, black_title, white_elo, black_elo,
                 white_diff, black_diff, result, termination, _tc, moves) = \
                    line.rstrip("\n").split("\t")
                if (white_title == "BOT") == (black_title == "BOT"):
                    continue
                if result.encode() not in RESULTS or termination.encode() in DROPPED_TERMINATIONS:
                    continue
                bot_white = white_title == "BOT"
                human_diff = as_int(black_diff if bot_white else white_diff)
                bot_elo, human_elo = (as_int(white_elo), as_int(black_elo))[::1 if bot_white else -1]
                if human_diff is None or bot_elo is None or human_elo is None:
                    continue
                score = RESULTS[result.encode()][0 if bot_white else 1]
                if not established(human_diff, human_elo, bot_elo, 1 - score):
                    continue
                yield (month, game, (white if bot_white else black).lower(), bot_elo,
                       black if bot_white else white, human_elo, score, moves, bot_white)


def expected(difference):
    return 1.0 / (1.0 + 10.0 ** (-difference / 400.0))


def performance(opponents, scores):
    """The rating whose expected score against these opponents equals the actual score, and the
    standard error of it (from the scores' own scatter, so draws count as they fell)."""
    total = sum(scores)
    n = len(scores)
    if total <= 0 or total >= n:
        return None, None
    low, high = min(opponents) - 1200.0, max(opponents) + 1200.0
    for _ in range(60):
        mid = (low + high) / 2
        if sum(expected(mid - r) for r in opponents) < total:
            low = mid
        else:
            high = mid
    rating = (low + high) / 2
    slope = sum(e * (1 - e) for e in (expected(rating - r) for r in opponents)) * math.log(10) / 400
    scatter = sum((s - expected(rating - r)) ** 2 for r, s in zip(opponents, scores))
    return rating, math.sqrt(scatter) / slope


def rate(args):
    games = collections.defaultdict(list)
    for month, _game, bot, bot_elo, human, human_elo, score, moves, _white in human_games(args.out_dir):
        games[bot].append((month, bot_elo, human, human_elo, score, moves))
    print("| Bot | Games v humans | People | Performance v humans | 95% | Listed (mean) | "
          "Monthly spread | Repeated games | Source |")
    print("| --- | --- | --- | --- | --- | --- | --- | --- | --- |")
    rows = []
    for bot, played in games.items():
        if len(played) < args.min_games and bot not in SHORTLIST:
            continue
        rating, error = performance([g[3] for g in played], [g[4] for g in played])
        if rating is None:
            continue
        monthly = []
        for month in sorted({g[0] for g in played}):
            mine = [g for g in played if g[0] == month]
            if len(mine) >= 200:
                r, _ = performance([g[3] for g in mine], [g[4] for g in mine])
                if r is not None:
                    monthly.append(r)
        spread = f"{min(monthly):.0f}–{max(monthly):.0f}" if len(monthly) >= 2 else "–"
        seen = collections.Counter(g[5] for g in played if g[5].count(" ") >= 40)
        repeated = sum(c - 1 for c in seen.values() if c > 1)
        rows.append((rating, f"| {bot} | {len(played):,} | {len({g[2] for g in played}):,} | "
                     f"{rating:.0f} | ±{1.96 * error:.0f} | "
                     f"{sum(g[1] for g in played) / len(played):.0f} | {spread} | "
                     f"{repeated / len(played):.1%} | {SHORTLIST.get(bot, '')} |"))
    for _, row in sorted(rows):
        print(row)


def dump_games(args):
    count = 0
    with open(args.out, "w", encoding="utf-8") as out:
        out.write("game\tbot_white\tbot_elo\thuman_elo\tscore\tmoves\n")
        for _month, game, bot, bot_elo, _human, human_elo, score, moves, white in \
                human_games(args.out_dir):
            if bot == args.bot:
                out.write(f"{game}\t{int(white)}\t{bot_elo}\t{human_elo}\t{score:g}\t{moves}\n")
                count += 1
    print(f"anchors: {count:,} games of {args.bot} to {args.out}", file=sys.stderr)


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    commands = parser.add_subparsers(dest="command", required=True)
    p = commands.add_parser("extract", help="write every rated rapid bot game, one month per process")
    p.add_argument("months", nargs="+")
    p.add_argument("out_dir")
    p = commands.add_parser("rate", help="rate each bot against established humans")
    p.add_argument("out_dir")
    p.add_argument("--min-games", type=int, default=2000)
    p = commands.add_parser("games", help="one bot's games against humans, for replay checks")
    p.add_argument("out_dir")
    p.add_argument("bot")
    p.add_argument("out")
    args = parser.parse_args()
    {"extract": extract, "rate": rate, "games": dump_games}[args.command](args)


if __name__ == "__main__":
    main()

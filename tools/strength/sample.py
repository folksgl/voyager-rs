#!/usr/bin/env python3
"""Samples Lichess Rapid positions for D-46's strength fit.

Reads months of Lichess's standard rated games, `.pgn.zst` files from database.lichess.org (CC0),
in one pass. It keeps "Rated Rapid game"s between established players of similar rating, and draws
a uniform sample of game sides for each 100-point bucket of the mover's rating: reservoir sampling
over everything read, so the first days get no more weight than the last. From each sampled side
it takes up to `--per-side` positions that side was to move in, from ply `--min-ply` on, each with
at least two legal moves. A bucket with fewer sides than it needs (the top of the rating range)
takes more positions from each, up to `--max-per-side`.

A game is kept when:
- its Event is "Rated Rapid game" (the rapid pool, not a tournament);
- both players are humans (no BOT title) with ratings at most 150 apart;
- both players are established: `established` (below) judges that each rating could have moved
  by at most 15 points in the game whatever its result, which rules out provisional ratings.
  (Until December 2026 the rule was "both rating changes are at most 15 points", which depends on
  the result: a provisional player's big change after an upset was dropped more often than after
  an expected result. The 1.1.0 fit was sampled under it.)
- it wasn't abandoned, unterminated or ended for a rules infraction;
- every move has a clock comment, and it lasted long enough for both sides to move from
  `--min-ply` on.

Output, a TSV with a header row, one position per row, ordered by bucket, game and ply:
    id        game id and ply, `abcdefgh:23`, unique
    game      Lichess game id
    split     `train` or `hold`: a fixed 20% of games, by a hash of the id, is held out
    bucket    the mover's rating rounded down to a multiple of 100
    elo       the mover's rating; opp_elo the opponent's
    tc        the time control, `600+5`
    ply       moves played before this position (0 is the initial position)
    fen       the position
    move      the move the human played, in UCI notation
    legal     the number of legal moves
    clock     the mover's clock in seconds when the position arose
    spent     seconds the move took
    result    the game's result for the mover: 1, 0.5 or 0
A JSON summary beside it records each input's SHA-256, the settings and the counts per bucket.
Several months can feed a few buckets: `--low 2500 --high 2600` with five months is how the top of
the range, short of players in any one month, gets enough games.

Run it with the training virtualenv's Python, isolated, from outside the data directory:
    ../training/.venv/bin/python -I tools/strength/sample.py MONTH.pgn.zst [MONTH ...] OUT.tsv
"""

import argparse
import hashlib
import io
import json
import multiprocessing
import random
import re
import sys
import time
import zlib

import chess
import zstandard

RAPID = b'[Event "Rated Rapid game"]'
DROPPED_TERMINATIONS = {b"Abandoned", b"Rules infraction", b"Unterminated"}
RESULTS = {b"1-0": (1.0, 0.0), b"0-1": (0.0, 1.0), b"1/2-1/2": (0.5, 0.5)}
# A move, then every comment after it: a draw offer is a comment of its own before the clock's.
MOVE = re.compile(rb"(?:\d+\.(?:\.\.)?\s*)?([^\s{}]+)\s*((?:\{[^}]*\}\s*)*)")
CLOCK = re.compile(rb"\[%clk (\d+):(\d+):(\d+(?:\.\d+)?)\]")
ESTABLISHED = 15  # the most an established player's rating may move in one game
COLUMNS = ["id", "game", "split", "bucket", "elo", "opp_elo", "tc", "ply", "fen", "move",
           "legal", "clock", "spent", "result"]


def games(paths):
    """Yields (headers, movetext) for every rated rapid game in Lichess .pgn.zst files."""
    for path in paths:
        yield from month(path)


def month(path):
    """Yields (headers, movetext) for every rated rapid game in one Lichess .pgn.zst."""
    dctx = zstandard.ZstdDecompressor(max_window_size=2**31)
    with open(path, "rb") as fh, dctx.stream_reader(fh, read_size=1 << 24) as raw:
        keep = False
        headers = {}
        for line in io.BufferedReader(raw, buffer_size=1 << 24):
            if line.startswith(b"[Event "):
                keep = line.rstrip() == RAPID
                headers = {}
            elif not keep:
                continue
            elif line.startswith(b"["):
                space = line.find(b" ")
                headers[line[1:space]] = line[space + 2:line.rfind(b'"')]
            elif line.strip():
                yield headers, line.strip()
                keep = False


def rating(headers, key):
    try:
        return int(headers.get(key, b"?"))
    except ValueError:
        return None


def eligible(headers, movetext, min_ply):
    """The game's (white, black) ratings if it is kept, else None."""
    if headers.get(b"Variant", b"Standard") != b"Standard":
        return None
    if headers.get(b"Result") not in RESULTS:
        return None
    if headers.get(b"Termination") in DROPPED_TERMINATIONS:
        return None
    if headers.get(b"WhiteTitle") == b"BOT" or headers.get(b"BlackTitle") == b"BOT":
        return None
    white, black = rating(headers, b"WhiteElo"), rating(headers, b"BlackElo")
    if white is None or black is None or abs(white - black) > 150:
        return None
    diffs = rating(headers, b"WhiteRatingDiff"), rating(headers, b"BlackRatingDiff")
    if diffs[0] is None or diffs[1] is None:
        return None
    score = RESULTS[headers[b"Result"]][0]
    if not (established(diffs[0], white, black, score) and established(diffs[1], black, white, 1 - score)):
        return None
    if movetext.count(b"[%clk") < min_ply + 2:
        return None
    return white, black


def established(diff, own, opponent, score):
    """Whether a player's rating could have moved by at most ESTABLISHED in this game, whatever its
    result. Lichess's change is about K * (score - expected), so |diff| / |surprise| estimates the
    player's K, and K * max(e, 1 - e), the most any result could have moved them, must be at most
    ESTABLISHED. A near-expected result says little about K, so then only a small change is kept."""
    e = 1.0 / (1.0 + 10.0 ** ((opponent - own) / 400.0))
    surprise = score - e
    if abs(surprise) < 0.05:
        return abs(diff) <= 2
    return abs(diff) / abs(surprise) * max(e, 1 - e) <= ESTABLISHED


def held_out(game):
    return int.from_bytes(hashlib.sha256(game.encode()).digest()[:8], "big") % 5 == 0


def seconds(comment):
    found = CLOCK.search(comment or b"")
    if not found:
        return None
    h, m, s = found.groups()
    return int(h) * 3600 + int(m) * 60 + float(s)


def positions(item):
    """The sampled positions of one game side: a list of TSV rows."""
    game, color, bucket, elo, opp_elo, tc, result, movetext, settings = item
    movetext = zlib.decompress(movetext)
    min_ply, per_side, seed = settings
    try:
        base, increment = (int(x) for x in tc.split("+"))
    except ValueError:
        return []
    moves = []
    for found in MOVE.finditer(movetext):
        san, comment = found.groups()
        if san in RESULTS or san == b"*":
            break
        moves.append((san.rstrip(b"?!").decode(), seconds(comment)))
    board = chess.Board()
    clocks = []
    candidates = []
    for ply, (san, clock_after) in enumerate(moves):
        try:
            move = board.parse_san(san)
        except ValueError:
            return []
        clocks.append(clock_after)
        if ply >= min_ply and board.turn == color:
            legal = board.legal_moves.count()
            before = clocks[ply - 2] if ply >= 2 else float(base)
            if legal >= 2 and before is not None and clock_after is not None:
                spent = max(0.0, before - clock_after + increment)
                candidates.append((ply, board.fen(), move.uci(), legal, before, spent))
        board.push(move)
    rng = random.Random(f"{seed}:{game}:{int(color)}")
    chosen = sorted(rng.sample(candidates, min(per_side, len(candidates))))
    split = "hold" if held_out(game) else "train"
    return [[f"{game}:{ply}", game, split, bucket, elo, opp_elo, tc, ply, fen, uci, legal,
             f"{before:g}", f"{spent:g}", f"{result:g}"]
            for ply, fen, uci, legal, before, spent in chosen]


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("months", nargs="+", help="Lichess standard rated months, .pgn.zst")
    parser.add_argument("out", help="the TSV to write; the summary goes to OUT.json")
    parser.add_argument("--per-bucket", type=int, default=25_000, help="positions per bucket")
    parser.add_argument("--per-side", type=int, default=2, help="positions per game side")
    parser.add_argument("--max-per-side", type=int, default=8,
                        help="positions per side in a bucket short of sides")
    parser.add_argument("--min-ply", type=int, default=10, help="first ply sampled")
    parser.add_argument("--low", type=int, default=800, help="lowest bucket")
    parser.add_argument("--high", type=int, default=2600, help="highest bucket")
    parser.add_argument("--seed", type=int, default=46)
    parser.add_argument("--workers", type=int, default=multiprocessing.cpu_count())
    parser.add_argument("--max-games", type=int, default=0, help="stop after N rapid games (tests)")
    args = parser.parse_args()

    capacity = -(-args.per_bucket // args.per_side)
    buckets = list(range(args.low, args.high + 1, 100))
    reservoirs = {b: [] for b in buckets}
    seen = {b: 0 for b in buckets}
    rng = random.Random(args.seed)
    rapid = kept = 0
    start = time.time()
    for headers, movetext in games(args.months):
        rapid += 1
        if args.max_games and rapid > args.max_games:
            break
        if rapid % 1_000_000 == 0:
            print(f"sample: {rapid:,} rapid games, {kept:,} kept, {time.time() - start:.0f} s",
                  file=sys.stderr, flush=True)
        ratings = eligible(headers, movetext, args.min_ply)
        if ratings is None:
            continue
        kept += 1
        game = headers.get(b"Site", b"").rsplit(b"/", 1)[-1].decode()
        tc = headers.get(b"TimeControl", b"-").decode()
        results = RESULTS[headers[b"Result"]]
        for color, elo, opp_elo, result in ((chess.WHITE, *ratings, results[0]),
                                            (chess.BLACK, *ratings[::-1], results[1])):
            bucket = elo // 100 * 100
            if bucket not in reservoirs:
                continue
            seen[bucket] += 1
            # Compressed: a reservoir of millions of sides would otherwise hold gigabytes.
            item = (game, color, bucket, elo, opp_elo, tc, result, zlib.compress(movetext, 1))
            reservoir = reservoirs[bucket]
            if len(reservoir) < capacity:
                reservoir.append(item)
            else:
                j = rng.randrange(seen[bucket])
                if j < capacity:
                    reservoir[j] = item
    scan = time.time() - start
    print(f"sample: scanned {rapid:,} rapid games, kept {kept:,}, in {scan:.0f} s",
          file=sys.stderr, flush=True)

    per_side = {b: max(args.per_side,
                       min(args.max_per_side, -(-args.per_bucket // max(1, len(reservoirs[b])))))
                for b in buckets}
    items = sorted((item + ((args.min_ply, per_side[b], args.seed),)
                    for b in buckets for item in reservoirs[b]),
                   key=lambda item: (item[2], item[0], item[1]))
    with multiprocessing.Pool(args.workers) as pool:
        rows = [row for found in pool.imap(positions, items, chunksize=256) for row in found]
    rows.sort(key=lambda row: (row[3], row[1], row[7]))
    with open(args.out, "w", encoding="utf-8") as out:
        out.write("\t".join(COLUMNS) + "\n")
        for row in rows:
            out.write("\t".join(str(x) for x in row) + "\n")

    inputs = []
    for path in args.months:
        digest = hashlib.sha256()
        with open(path, "rb") as fh:
            while chunk := fh.read(1 << 24):
                digest.update(chunk)
        inputs.append({"path": path, "sha256": digest.hexdigest()})
    counts = {}
    for b in buckets:
        mine = [row for row in rows if row[3] == b]
        counts[b] = {"sides_seen": seen[b], "sides_sampled": len(reservoirs[b]),
                     "per_side": per_side[b],
                     "positions": len(mine),
                     "hold": sum(1 for row in mine if row[2] == "hold")}
    summary = {"inputs": inputs, "rapid_games": rapid,
               "kept_games": kept, "scan_seconds": round(scan), "settings": vars(args),
               "buckets": counts}
    with open(args.out + ".json", "w", encoding="utf-8") as out:
        json.dump(summary, out, indent=1)
    print(f"sample: wrote {len(rows):,} positions to {args.out}", file=sys.stderr)


if __name__ == "__main__":
    main()

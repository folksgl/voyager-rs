#!/usr/bin/env python3
"""Extracts the openings of a Lichess month's rapid games, for D-46's strength book.

Reads one `.pgn.zst` month and keeps the games `sample.py` would keep: rated rapid-pool games
between established human players at most 150 points apart, not abandoned. Games `sample.py`
holds out for validation (a hash of the game id) are dropped here too, so the book never sees
a held-out game. Each kept game becomes one line of plain text:

    WHITE_ELO BLACK_ELO SAN SAN ...

with its first `--plies` moves in SAN, annotations stripped. `examples/strength_book.rs scan`
replays these lines with Voyager's own move generator and keys.

    ../training/.venv/bin/python -I tools/strength/book_games.py MONTH.pgn.zst OUT.txt
"""

import argparse
import os
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import sample  # noqa: E402  (the same game filters, so the book and the fit see the same pool)


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("month", help="a Lichess standard rated month, .pgn.zst")
    parser.add_argument("out", help="the text file to write")
    parser.add_argument("--plies", type=int, default=24, help="opening moves kept per game")
    args = parser.parse_args()

    start = time.time()
    rapid = kept = held = 0
    tmp = args.out + ".part"
    with open(tmp, "w", encoding="ascii") as out:
        for headers, movetext in sample.month(args.month):
            rapid += 1
            if rapid % 1_000_000 == 0:
                print(f"book_games: {rapid:,} rapid games, {kept:,} kept, "
                      f"{time.time() - start:.0f} s", file=sys.stderr, flush=True)
            ratings = sample.eligible(headers, movetext, 0)
            if ratings is None:
                continue
            game = headers.get(b"Site", b"").rsplit(b"/", 1)[-1].decode()
            if sample.held_out(game):
                held += 1
                continue
            sans = []
            for found in sample.MOVE.finditer(movetext):
                san = found.group(1)
                if san in sample.RESULTS or san == b"*" or len(sans) == args.plies:
                    break
                sans.append(san.rstrip(b"?!").decode())
            if not sans:
                continue
            kept += 1
            out.write(f"{ratings[0]} {ratings[1]} {' '.join(sans)}\n")
    os.replace(tmp, args.out)
    print(f"book_games: scanned {rapid:,} rapid games, kept {kept:,}, held out {held:,}, "
          f"in {time.time() - start:.0f} s", file=sys.stderr)


if __name__ == "__main__":
    main()

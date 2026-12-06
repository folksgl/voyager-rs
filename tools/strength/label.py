#!/usr/bin/env python3
"""Labels sampled positions with Stockfish's verdict on every legal move, for D-46's strength fit.

Reads `sample.py`'s TSV. For each position it runs Stockfish single-threaded with MultiPV covering
every legal move, UCI_ShowWDL on, a fixed node count and a cleared hash, so a label is
reproducible. It writes one JSON line per position:
    {"id": ..., "depth": ..., "nodes": ..., "moves": [{"move", "cp" or "mate", "w", "d", "l",
     "depth", "bound"?}, ...]}
`moves` is in Stockfish's MultiPV order, best first, from each line's last report. w, d and l are
the win, draw and loss chances in permille for the side to move, so a move's expected score is
(w + d / 2) / 1000, and its loss is the best move's expected score minus its own.

Stockfish is only an external oracle here: nothing of it is copied, linked or shipped (GPL).

250,000 nodes is the default: on this workspace's 12-thread machine it labels about 14 positions a
second. Against 1M nodes it moved the mean loss of the human moves by about 1% (0.0744 against
0.0752 over 120 positions), at a quarter of the time.

OUT.meta.json records Stockfish's name and the settings. The run resumes: a position already in OUT
is skipped, so it can be stopped and restarted, but only with the settings it started with.
    ../training/.venv/bin/python -I tools/strength/label.py POSITIONS.tsv OUT.jsonl
"""

import argparse
import csv
import json
import multiprocessing
import os
import subprocess
import sys
import time

STOCKFISH = "/home/folksgl/chess/stockfish/stockfish-linux-x86-64-universal"


class Engine:
    """One Stockfish process, set up for labelling."""

    def __init__(self, path, hash_mb):
        self.proc = subprocess.Popen([path], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                     text=True, bufsize=1)
        self.send("uci")
        self.name = None
        multipv = None
        for line in self.lines("uciok"):
            if line.startswith("id name "):
                self.name = line[len("id name "):]
            elif line.startswith("option name MultiPV "):
                # Its maximum (256) is above the most legal moves a position has (218). A value
                # out of range would be ignored, leaving MultiPV at 1.
                multipv = int(line.split()[-1])
        if multipv is None or multipv < 218:
            raise RuntimeError(f"Stockfish's MultiPV can't cover every move: max {multipv}")
        for option, value in (("Threads", 1), ("Hash", hash_mb), ("MultiPV", multipv),
                              ("UCI_ShowWDL", "true")):
            self.send(f"setoption name {option} value {value}")
        self.ready()

    def send(self, command):
        self.proc.stdin.write(command + "\n")
        self.proc.stdin.flush()

    def lines(self, until):
        while True:
            line = self.proc.stdout.readline()
            if not line:
                raise RuntimeError("Stockfish exited")
            line = line.strip()
            yield line
            if line.startswith(until):
                return

    def quit(self):
        self.send("quit")
        self.proc.wait()

    def ready(self):
        self.send("isready")
        for _ in self.lines("readyok"):
            pass

    def label(self, fen, nodes):
        self.send("ucinewgame")
        self.ready()
        self.send(f"position fen {fen}")
        self.send(f"go nodes {nodes}")
        latest = {}
        depth = searched = 0
        for line in self.lines("bestmove"):
            words = line.split()
            if not words or words[0] != "info" or "multipv" not in words or "wdl" not in words:
                continue
            info = parse(words)
            latest[info.pop("multipv")] = info
            searched = max(searched, info.pop("nodes", 0))
            depth = max(depth, info["depth"])
        moves = [latest[k] for k in sorted(latest)]
        return {"depth": depth, "nodes": searched, "moves": moves}


def parse(words):
    """One `info ... multipv k score ... wdl w d l ... pv m ...` line."""
    info = {}
    i = 1
    while i < len(words):
        word = words[i]
        if word in ("depth", "multipv", "nodes"):
            info[word] = int(words[i + 1])
            i += 2
        elif word == "score":
            info["mate" if words[i + 1] == "mate" else "cp"] = int(words[i + 2])
            i += 3
            if i < len(words) and words[i] in ("lowerbound", "upperbound"):
                info["bound"] = words[i]
                i += 1
        elif word == "wdl":
            info["w"], info["d"], info["l"] = (int(x) for x in words[i + 1:i + 4])
            i += 4
        elif word == "pv":
            info["move"] = words[i + 1]
            break
        else:
            i += 2 if word in ("seldepth", "nps", "hashfull", "tbhits", "time") else 1
    return {k: info[k] for k in ("multipv", "move", "cp", "mate", "w", "d", "l", "depth",
                                 "nodes", "bound") if k in info}


ENGINE = None


def work(task):
    global ENGINE
    position_id, fen, legal, settings = task
    path, hash_mb, nodes = settings
    if ENGINE is None:
        ENGINE = Engine(path, hash_mb)
    found = ENGINE.label(fen, nodes)
    record = {"id": position_id, **found}
    if len(found["moves"]) != legal:
        record["incomplete"] = True
    return record


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("positions", help="sample.py's TSV")
    parser.add_argument("out", help="the JSON lines to write, or to resume")
    parser.add_argument("--nodes", type=int, default=250_000)
    parser.add_argument("--hash", type=int, default=64, help="MiB per Stockfish")
    parser.add_argument("--workers", type=int, default=multiprocessing.cpu_count())
    parser.add_argument("--stockfish", default=STOCKFISH)
    parser.add_argument("--limit", type=int, default=0, help="label only N positions (tests)")
    args = parser.parse_args()

    probe = Engine(args.stockfish, args.hash)
    meta = {"stockfish": probe.name, "nodes": args.nodes, "hash_mb": args.hash, "threads": 1,
            "multipv": "every legal move", "hash_cleared": "before every position"}
    probe.quit()
    meta_path = args.out + ".meta.json"
    if os.path.exists(meta_path):
        with open(meta_path, encoding="utf-8") as fh:
            before = json.load(fh)
        if before != meta:
            sys.exit(f"label: {args.out} was started with other settings: {before}")
    else:
        with open(meta_path, "w", encoding="utf-8") as fh:
            json.dump(meta, fh, indent=1)

    done = set()
    if os.path.exists(args.out):
        with open(args.out, encoding="utf-8") as fh:
            for line in fh:
                try:
                    done.add(json.loads(line)["id"])
                except (ValueError, KeyError):
                    pass  # a line cut short when the last run stopped
    settings = (args.stockfish, args.hash, args.nodes)
    with open(args.positions, encoding="utf-8") as fh:
        tasks = [(row["id"], row["fen"], int(row["legal"]), settings)
                 for row in csv.DictReader(fh, delimiter="\t") if row["id"] not in done]
    if args.limit:
        tasks = tasks[:args.limit]
    print(f"label: {len(done):,} done, {len(tasks):,} to go, {args.workers} workers, "
          f"{args.nodes:,} nodes each", file=sys.stderr, flush=True)

    start = time.time()
    with open(args.out, "a", encoding="utf-8") as out, \
            multiprocessing.Pool(args.workers) as pool:
        for n, record in enumerate(pool.imap_unordered(work, tasks, chunksize=4), 1):
            out.write(json.dumps(record, separators=(",", ":")) + "\n")
            out.flush()
            if n % 1000 == 0 or n == len(tasks):
                rate = n / (time.time() - start)
                left = (len(tasks) - n) / rate / 3600
                print(f"label: {n:,}/{len(tasks):,}, {rate:.2f}/s, {left:.1f} h left",
                      file=sys.stderr, flush=True)


if __name__ == "__main__":
    main()

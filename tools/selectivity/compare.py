#!/usr/bin/env python3
"""Voyager's tree size against Stockfish 19 on `bench`'s own positions (docs/benchmarks.md).

usage: compare.py [--voyager BIN] [--stockfish BIN [--write-reference]] [--json OUT]

The search block's yardstick (docs/roadmap.md § 3.4b and § 5). Both engines search the 50
`bench::POSITIONS` to `bench::DEPTH` in a `bench::HASH_MB` table, single-threaded, with the
table and every history cleared before each position. Both count one node per legal move made.

Voyager is measured twice, and the two must agree position by position:
- `BIN bench` gives each position's count and the signature total;
- one UCI session (`ucinewgame` before each position, `go depth DEPTH`) gives the nodes and
  seldepth at every depth, from the `info depth` lines.

Stockfish comes from tools/selectivity/stockfish19.json, measured once through Stockfish's own
`bench` over a file with `setoption name Clear Hash` before each FEN (the same `search_clear()`
as `ucinewgame`). `--stockfish BIN` measures it again; with `--write-reference` the new figures
replace the file's. Stockfish is only ever run as an external binary: no code, net or parameter
of it enters the repository, only its node counts (INVARIANT 5).

The report, in markdown on stdout:
- the totals, their ratio, the target (twice Stockfish's total) and the cut still needed;
- the cumulative nodes at each depth, their ratio and the mean seldepth;
- the effective branching factor over depths 4 to DEPTH, (N_DEPTH / N_4)^(1 / (DEPTH - 4)), and
  the one that would reach the target from Voyager's N_4;
- the per-position ratios: median, geometric mean, range, the worst five and best three.

`--json OUT` saves both measurements, to compare a patch with its parent.

Exit status 1 if any check fails: the FEN lists differ, UCI disagrees with `bench`, or a
re-measured Stockfish doesn't reproduce the reference.
"""
import argparse
import hashlib
import json
import math
import pathlib
import re
import statistics
import subprocess
import sys
import tempfile

REPO = pathlib.Path(__file__).resolve().parents[2]
BENCH_RS = REPO / 'crates/voyager/src/bench.rs'
REFERENCE = pathlib.Path(__file__).resolve().parent / 'stockfish19.json'
EBF_FROM = 4

INFO = re.compile(r'^info depth (\d+) seldepth (\d+) .*?\bnodes (\d+)\b')


class CheckFailed(Exception):
    """A measurement disagrees with another one, or with the reference."""


def read_bench_rs():
    """`POSITIONS`, `DEPTH` and `HASH_MB` from src/bench.rs."""
    text = BENCH_RS.read_text()
    depth = int(re.search(r'pub const DEPTH: u32 = (\d+);', text).group(1))
    hash_mb = int(re.search(r'pub const HASH_MB: usize = (\d+);', text).group(1))
    block = re.search(r'pub const POSITIONS: \[&str; (\d+)\] = \[(.*?)\n\];', text, re.S)
    fens = re.findall(r'^\s*"([^"]+)",', block.group(2), re.M)
    if len(fens) != int(block.group(1)):
        raise CheckFailed(f'parsed {len(fens)} FENs from bench.rs, which declares {block.group(1)}')
    return fens, depth, hash_mb


def voyager_bench(binary):
    """Each position's count and the total, from `BIN bench`."""
    out = subprocess.run([binary, 'bench'], capture_output=True, text=True, check=True).stdout
    counts = [int(n) for n in re.findall(r'^position \d+/\d+: (\d+) nodes$', out, re.M)]
    total = int(re.search(r'^Nodes searched: (\d+)$', out, re.M).group(1))
    if sum(counts) != total:
        raise CheckFailed(f'bench positions sum to {sum(counts)}, its total says {total}')
    return counts, total


def voyager_uci(binary, fens, depth, hash_mb):
    """Per position, `{depth: (nodes, seldepth)}` from one UCI session."""
    engine = subprocess.Popen([binary], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True,
                              bufsize=1)

    def send(command):
        engine.stdin.write(command + '\n')
        engine.stdin.flush()

    def until(token):
        lines = []
        while True:
            line = engine.stdout.readline()
            if not line:
                raise CheckFailed(f'the engine exited while waiting for {token!r}')
            lines.append(line)
            if line.startswith(token):
                return lines

    send('uci')
    until('uciok')
    send(f'setoption name Hash value {hash_mb}')
    send('setoption name Threads value 1')
    results = []
    for fen in fens:
        send('ucinewgame')
        send(f'position fen {fen}')
        send('isready')
        until('readyok')
        send(f'go depth {depth}')
        results.append(parse_info(until('bestmove')))
    send('quit')
    engine.wait(timeout=10)
    return results


def parse_info(lines):
    """`{depth: (nodes, seldepth)}` from one search's output."""
    found = {}
    for line in lines:
        m = INFO.match(line)
        if m:
            found[int(m.group(1))] = (int(m.group(3)), int(m.group(2)))
    return found


def same_position(printed, fen):
    """Whether Stockfish's `printed` FEN is `fen`. Stockfish writes `-` for an en passant square
    no capture can use, which bench.rs's records keep: the position is the same."""
    a, b = printed.split(), fen.split()
    return a[:3] + a[4:] == b[:3] + b[4:] and a[3] in (b[3], '-')


def stockfish_bench(binary, fens, depth, hash_mb):
    """Per position, `{depth: (nodes, seldepth)}`, and the total, from Stockfish's `bench`."""
    with tempfile.TemporaryDirectory() as tmp:
        positions = pathlib.Path(tmp) / 'positions.txt'
        positions.write_text(''.join(f'setoption name Clear Hash\n{fen}\n' for fen in fens))
        run = subprocess.run([binary, 'bench', str(hash_mb), '1', str(depth), str(positions),
                              'depth'], capture_output=True, text=True, check=True, cwd=tmp)
    seen = re.findall(r'^Position: \d+/\d+ \((.*)\)$', run.stderr, re.M)
    if len(seen) != len(fens) or not all(map(same_position, seen, fens)):
        raise CheckFailed("Stockfish's bench didn't search bench.rs's positions in order")
    searches = run.stdout.split('bestmove')[:-1]
    total = int(re.search(r'^Nodes searched\s*: (\d+)$', run.stderr, re.M).group(1))
    per_position = [parse_info(search.splitlines()) for search in searches]
    if len(per_position) != len(fens):
        raise CheckFailed(f'Stockfish finished {len(per_position)} searches, not {len(fens)}')
    return per_position, total


def measure_stockfish(binary, fens, depth, hash_mb):
    """A fresh reference, in the file's format."""
    per_position, total = stockfish_bench(binary, fens, depth, hash_mb)
    _, deeper = stockfish_bench(binary, fens, depth + 1, hash_mb)
    default = subprocess.run([binary, 'bench'], capture_output=True, text=True, check=True)
    signature = int(re.search(r'^Nodes searched\s*: (\d+)$', default.stderr, re.M).group(1))
    uci = subprocess.run([binary], input='uci\nquit\n', capture_output=True, text=True,
                         check=True).stdout
    version = re.search(r'^id name (.*)$', uci, re.M).group(1)
    return {
        'engine': version,
        'binary': pathlib.Path(binary).name,
        'sha256': hashlib.sha256(pathlib.Path(binary).read_bytes()).hexdigest(),
        'bench_signature': signature,
        'command': f'bench {hash_mb} 1 DEPTH positions.txt depth, the file holding '
                   "'setoption name Clear Hash' before each FEN",
        'hash_mb': hash_mb,
        'depth': depth,
        'totals': {str(depth): total, str(depth + 1): deeper},
        'positions': [{'fen': fen, 'depths': [[d, *p[d]] for d in sorted(p)]}
                      for fen, p in zip(fens, per_position)],
    }


def dump_reference(reference):
    """The reference as JSON, one position per line."""
    head = {k: v for k, v in reference.items() if k != 'positions'}
    lines = [json.dumps(p) for p in reference['positions']]
    body = json.dumps(head, indent=1)[:-2]
    return body + ',\n "positions": [\n  ' + ',\n  '.join(lines) + '\n ]\n}\n'


def reference_searches(reference):
    """The reference's per-position `{depth: (nodes, seldepth)}`."""
    return [{d: (n, s) for d, n, s in p['depths']} for p in reference['positions']]


def check_stockfish(fresh, reference):
    """Problems with a fresh Stockfish measurement against the reference, if any."""
    problems = []
    if fresh['sha256'] != reference['sha256']:
        problems.append(f"the binary's sha256 is {fresh['sha256']}, the reference's "
                        f"{reference['sha256']}")
    for key in ('bench_signature', 'totals', 'positions'):
        if fresh[key] != reference[key]:
            problems.append(f'{key} differs from the reference')
    return problems


def cumulative(searches, depth):
    """Nodes summed over positions at `depth`: the last completed iteration at or below it."""
    return sum(s[max(d for d in s if d <= depth)][0] for s in searches)


def mean_seldepth(searches, depth):
    """The mean seldepth at `depth`, over the positions that report it."""
    values = [s[depth][1] for s in searches if depth in s]
    return sum(values) / len(values) if values else float('nan')


def ebf(searches, depth):
    """The effective branching factor from depth `EBF_FROM` to `depth`."""
    return (cumulative(searches, depth) / cumulative(searches, EBF_FROM)) ** (
        1 / (depth - EBF_FROM))


def report(voyager_counts, voyager_total, voyager_searches, sf_searches, reference, depth):
    """The markdown report."""
    sf_total = reference['totals'][str(depth)]
    target = 2 * sf_total
    out = ['## Voyager against Stockfish 19', '',
           f"Depth {depth}, {reference['hash_mb']} MB, 1 thread, cleared before each of "
           f'{len(voyager_counts)} positions.', '',
           '| | Nodes |', '| --- | --- |',
           f'| Voyager `bench` | {voyager_total:,} |',
           f'| Stockfish 19, depth {depth} | {sf_total:,} |',
           f"| Stockfish 19, depth {depth + 1} | {reference['totals'][str(depth + 1)]:,} |",
           f'| Target (2× Stockfish) | {target:,} |', '',
           f'- **Ratio:** {voyager_total / sf_total:.2f}×.',
           f'- **Cut still needed:** {max(0.0, 1 - target / voyager_total):.1%}.']
    v_ebf, s_ebf = ebf(voyager_searches, depth), ebf(sf_searches, depth)
    needed = (target / cumulative(voyager_searches, EBF_FROM)) ** (1 / (depth - EBF_FROM))
    out += [f'- **EBF, depths {EBF_FROM}–{depth}:** Voyager {v_ebf:.3f}, Stockfish {s_ebf:.3f}. '
            f"From Voyager's depth-{EBF_FROM} count, the target needs {needed:.3f}.",
            f'- **Seldepth at depth {depth}:** Voyager {mean_seldepth(voyager_searches, depth):.1f},'
            f' Stockfish {mean_seldepth(sf_searches, depth):.1f}.', '',
            '| Depth | Voyager | Stockfish | Ratio | Voyager seldepth | Stockfish seldepth |',
            '| --- | --- | --- | --- | --- | --- |']
    for d in range(1, depth + 1):
        v, s = cumulative(voyager_searches, d), cumulative(sf_searches, d)
        out.append(f'| {d} | {v:,} | {s:,} | {v / s:.2f} | {mean_seldepth(voyager_searches, d):.1f} '
                   f'| {mean_seldepth(sf_searches, d):.1f} |')
    sf_counts = [s[depth][0] for s in sf_searches]
    ratios = [v / s for v, s in zip(voyager_counts, sf_counts)]
    geomean = math.exp(statistics.mean(math.log(r) for r in ratios))
    out += ['', f'- **Per position:** median {statistics.median(ratios):.2f}×, geometric mean '
                f'{geomean:.2f}×, range {min(ratios):.2f}× to {max(ratios):.2f}×. Voyager is '
                f'smaller in {sum(r < 1 for r in ratios)} of {len(ratios)}.', '',
            '| Position | Voyager | Stockfish | Ratio |', '| --- | --- | --- | --- |']
    order = sorted(range(len(ratios)), key=lambda i: -ratios[i])
    for i in order[:5] + order[-3:]:
        out.append(f'| {i + 1} | {voyager_counts[i]:,} | {sf_counts[i]:,} | {ratios[i]:.2f} |')
    return '\n'.join(out)


def main():
    parser = argparse.ArgumentParser(description=__doc__.split('\n')[0])
    parser.add_argument('--voyager', default=str(REPO / 'target/release/voyager'),
                        help='the Voyager binary (default: target/release/voyager)')
    parser.add_argument('--stockfish', help='measure this Stockfish binary again')
    parser.add_argument('--write-reference', action='store_true',
                        help="with --stockfish, replace the reference with the new figures")
    parser.add_argument('--json', help='save both measurements to this file')
    args = parser.parse_args()
    if args.write_reference and not args.stockfish:
        parser.error('--write-reference needs --stockfish')

    fens, depth, hash_mb = read_bench_rs()
    reference = json.loads(REFERENCE.read_text()) if REFERENCE.exists() else None
    problems = []
    if args.stockfish:
        fresh = measure_stockfish(args.stockfish, fens, depth, hash_mb)
        if args.write_reference:
            REFERENCE.write_text(dump_reference(fresh))
            print(f'wrote {REFERENCE.relative_to(REPO)}', file=sys.stderr)
        elif reference is not None:
            problems += check_stockfish(fresh, reference)
        reference = fresh
    if reference is None:
        raise CheckFailed(f'no reference at {REFERENCE}: measure with --stockfish BIN '
                          '--write-reference')
    if [p['fen'] for p in reference['positions']] != fens or reference['depth'] != depth or \
            reference['hash_mb'] != hash_mb:
        raise CheckFailed("the reference doesn't match bench.rs's positions, depth or table: "
                          'measure again with --stockfish BIN --write-reference')

    counts, total = voyager_bench(args.voyager)
    searches = voyager_uci(args.voyager, fens, depth, hash_mb)
    for i, (count, search) in enumerate(zip(counts, searches)):
        if search.get(depth, (None,))[0] != count:
            problems.append(f'position {i + 1}: UCI searched {search.get(depth)}, bench {count}')
    sf_searches = reference_searches(reference)
    print(report(counts, total, searches, sf_searches, reference, depth))

    if args.json:
        pathlib.Path(args.json).write_text(json.dumps({
            'voyager': {'binary': args.voyager, 'bench': total, 'positions': counts,
                        'depths': [[[d, *s[d]] for d in sorted(s)] for s in searches]},
            'stockfish': reference,
        }, indent=1) + '\n')
    for problem in problems:
        print(f'check failed: {problem}', file=sys.stderr)
    return 1 if problems else 0


if __name__ == '__main__':
    try:
        sys.exit(main())
    except CheckFailed as failure:
        print(f'check failed: {failure}', file=sys.stderr)
        sys.exit(1)

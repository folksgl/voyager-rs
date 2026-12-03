#!/usr/bin/env python3
"""Voyager's tree size against Stockfish 19 on `bench`'s own positions (docs/benchmarks.md).

usage: compare.py [--voyager BIN] [--stockfish BIN [--write-reference]] [--stats BIN]
                  [--json OUT]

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

`--stats BIN` adds where Voyager's nodes go, from a `stats` build's `bench` (D-39, INVARIANT 40),
which must search exactly the release build's tree:
    CARGO_TARGET_DIR=target/stats cargo build --release -p voyager --features stats
    compare.py --voyager target/release/voyager --stats target/stats/release/voyager
It prints the search's rates (table cutoffs, pruning, cutoff order), then each context's
subtrees (null move, verification, singular search, re-searches, losing captures, late root
moves, aspiration re-searches: inclusive, so nested contexts overlap) and the nodes attributed
to its innermost context (which add up to `bench`), then the subtrees by depth for the contexts
the search block's patches would prune.

`--json OUT` saves the measurements, to compare a patch with its parent.

Exit status 1 if any check fails: the FEN lists differ, UCI disagrees with `bench`, a
re-measured Stockfish doesn't reproduce the reference, or the `stats` build's `bench` differs
from the release build's.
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
            f'- **Seldepth at depth {depth}:** Voyager '
            f'{mean_seldepth(voyager_searches, depth):.1f}, Stockfish '
            f'{mean_seldepth(sf_searches, depth):.1f}.', '',
            '| Depth | Voyager | Stockfish | Ratio | Voyager seldepth | Stockfish seldepth |',
            '| --- | --- | --- | --- | --- | --- |']
    for d in range(1, depth + 1):
        v, s = cumulative(voyager_searches, d), cumulative(sf_searches, d)
        v_sel, s_sel = mean_seldepth(voyager_searches, d), mean_seldepth(sf_searches, d)
        out.append(f'| {d} | {v:,} | {s:,} | {v / s:.2f} | {v_sel:.1f} | {s_sel:.1f} |')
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


def voyager_stats(binary):
    """The `stats` build's total, and its report's sections as lists of rows."""
    run = subprocess.run([binary, 'bench'], capture_output=True, text=True, check=True)
    total = int(re.search(r'^Nodes searched: (\d+)$', run.stdout, re.M).group(1))
    sections, rows = {}, None
    for line in run.stderr.splitlines():
        if line.startswith('# stats: '):
            rows = sections.setdefault(line[len('# stats: '):], [])
        elif rows is not None:
            rows.append(line.split('\t'))
    if not {'events', 'nodes by innermost context', 'subtrees'} <= sections.keys():
        raise CheckFailed(f'{binary} printed no statistics: is it a `stats` build?')
    # Each section's first row is its header.
    events = {name: int(count) for name, count in sections['events'][1:]}
    exclusive = {c: (int(i), int(q)) for c, i, q in sections['nodes by innermost context'][1:]}
    subtrees = [(c, d, pv == '1', ok == '1', int(e), int(n))
                for c, d, pv, ok, e, n in sections['subtrees'][1:]]
    return total, events, exclusive, subtrees


def pct(part, whole):
    """`part` as a percentage of `whole`."""
    return f'{100 * part / whole:.1f}%' if whole else '-'


def stats_report(total, events, exclusive, subtrees):
    """Where the nodes go, in markdown."""
    e = events
    interior, quiescence = e['InteriorEntered'], e['QEntered']
    evals = e['EvalFromTt'] + e['EvalComputed']
    cuts = e['BetaCut']
    lmr = sum(r[4] for r in subtrees if r[0] == 'LmrResearch')
    pvs = sum(r[4] for r in subtrees if r[0] == 'PvsResearch')
    rates = [
        ('Nodes (`bench`, moves made)', f'{total:,}', ''),
        ('Interior visits', f'{interior:,}', ''),
        ('Quiescence visits', f'{quiescence:,}',
         f'{pct(quiescence, interior + quiescence)} of visits'),
        ('Moves made in quiescence', f"{e['QMoveSearched']:,}",
         f"{pct(e['QMoveSearched'], total)} of nodes"),
        ('Interior TT hits / cutoffs', f"{pct(e['TtHit'], interior)} / {pct(e['TtCut'], interior)}",
         f"of visits; {pct(e['TtMove'], e['TtHit'])} of hits carry a usable move"),
        ('Quiescence TT hits / cutoffs',
         f"{pct(e['QTtHit'], quiescence)} / {pct(e['QTtCut'], quiescence)}", 'of visits'),
        ('Static evaluations from the TT', pct(e['EvalFromTt'], evals), 'interior, out of check'),
        ('Network evaluations', f"{e['EvalComputed'] + e['QEvalComputed']:,}",
         f"{(e['EvalComputed'] + e['QEvalComputed']) / total:.2f} per node"),
        ('Reverse futility cutoffs', pct(e['RfpCut'], interior), 'of interior visits'),
        ('Null moves tried / cut', f"{e['NmpTried']:,} / {pct(e['NmpCut'], e['NmpTried'])}",
         f"{e['NmpVerified']:,} verified"),
        ('Singular searches', f"{e['SeTested']:,}",
         f"{e['SeExtended']:,} extended, {e['SeDoubleExtended']:,} doubled, "
         f"{e['MulticutCut']:,} multicut"),
        ('IIR', f"{e['IirReduced']:,}", ''),
        ('Interior visits reaching move generation',
         pct(e['TacticalsGenerated'] + e['EvasionsGenerated'], interior),
         f"the table move first in {e['TtMoveFirst']:,}; quiets generated in "
         f"{e['QuietsGenerated']:,}"),
        ('Beta cutoffs', f'{cuts:,}',
         f"1st move {pct(e['CutAt1'], cuts)}, 2nd {pct(e['CutAt2'], cuts)}, "
         f"3rd-4th {pct(e['CutAt3To4'], cuts)}, 5th+ {pct(e['CutAt5Plus'], cuts)}"),
        ('Cutoffs by the table move', pct(e['CutByTtMove'], cuts), ''),
        ('Node outcomes, PV (high / low / exact)',
         f"{e['PvFailHigh']:,} / {e['PvFailLow']:,} / {e['PvExact']:,}", 'at the store site'),
        ('Improving nodes', f"{e['Improving']:,}",
         f"{pct(e['Improving'], e['Improving'] + e['NotImproving'])} of nodes out of check"),
        ('Expected cut nodes (high / low)', f"{e['CutNodeFailHigh']:,} / {e['CutNodeFailLow']:,}",
         f"{pct(e['CutNodeFailHigh'], e['CutNodeFailHigh'] + e['CutNodeFailLow'])} as expected"),
        ('Expected all nodes (high / low)', f"{e['AllNodeFailHigh']:,} / {e['AllNodeFailLow']:,}",
         f"{pct(e['AllNodeFailLow'], e['AllNodeFailHigh'] + e['AllNodeFailLow'])} as expected"),
        ('LMR scouts / re-searched', f"{e['LmrReduced']:,} / {pct(lmr, e['LmrReduced'])}",
         f'{pvs:,} PVS re-searches'),
        ('Quiet drops (futility / LMP nodes)', f"{e['FutilityDrop']:,} / {e['LmpDrop']:,}",
         f"{e['QuietDropped']:,} generated quiets dropped"),
        ('Picked moves found illegal', pct(e['Illegal'], e['MoveSearched'] + e['Illegal']), ''),
        ('Quiescence stand-pat cutoffs', pct(e['QStandPatCut'], quiescence), 'of visits'),
        ('Quiescence skips (delta / SEE < 0)', f"{e['QDeltaSkipped']:,} / {e['QSeeSkipped']:,}",
         ''),
    ]
    out = ['## Where the nodes go', '', '| Metric | Value | Note |', '| --- | --- | --- |']
    out += [f'| {m} | {v} | {n} |' for m, v, n in rates]

    out += ['', '| Context | Entries | Subtree nodes | Of `bench` | Not succeeding | Innermost, '
            'interior | Innermost, quiescence | Innermost, of `bench` |',
            '| --- | --- | --- | --- | --- | --- | --- | --- |']
    for context, (inner, q) in exclusive.items():
        rows = [r for r in subtrees if r[0] == context]
        entries = sum(r[4] for r in rows)
        nodes = sum(r[5] for r in rows)
        failed = sum(r[5] for r in rows if not r[3])
        out.append(f'| {context} | {entries:,} | {nodes:,} | {pct(nodes, total)} | '
                   f'{pct(failed, nodes)} | {inner:,} | {q:,} | {pct(inner + q, total)} |')
    out += ['', '- **Main** as a subtree is each iteration\'s first root pass; it succeeds when it '
            'lands inside the aspiration window. **Not succeeding:** an aspiration pass outside '
            'its window, a late root move or losing capture that doesn\'t raise alpha, a re-search '
            'that fails again, a null move that fails low, a verification that fails, a singular '
            'search that neither extends nor cuts.']

    for context, label, pv in (('NullMove', 'null-move searches', None),
                               ('Verification', 'verifications', None),
                               ('LosingCapture', 'losing captures at non-PV nodes', False),
                               ('Singular', 'singular searches', None)):
        rows = [r for r in subtrees if r[0] == context and (pv is None or r[2] == pv)]
        depths = sorted({r[1] for r in rows}, key=lambda d: int(d.rstrip('+')))
        out += ['', f'**By node depth, {label}:**', '',
                '| Depth | Entries | Subtree nodes | Of `bench` | Not succeeding |',
                '| --- | --- | --- | --- | --- |']
        for d in depths:
            at = [r for r in rows if r[1] == d]
            nodes = sum(r[5] for r in at)
            out.append(f'| {d} | {sum(r[4] for r in at):,} | {nodes:,} | {pct(nodes, total)} | '
                       f'{pct(sum(r[5] for r in at if not r[3]), nodes)} |')
    return '\n'.join(out)


def main():
    parser = argparse.ArgumentParser(description=__doc__.split('\n')[0])
    parser.add_argument('--voyager', default=str(REPO / 'target/release/voyager'),
                        help='the Voyager binary (default: target/release/voyager)')
    parser.add_argument('--stockfish', help='measure this Stockfish binary again')
    parser.add_argument('--write-reference', action='store_true',
                        help="with --stockfish, replace the reference with the new figures")
    parser.add_argument('--stats', help='a `stats` build of the same engine: where the nodes go')
    parser.add_argument('--json', help='save the measurements to this file')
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
    stats = None
    if args.stats:
        stats_total, events, exclusive, subtrees = voyager_stats(args.stats)
        if stats_total != total:
            raise CheckFailed(f'the stats build searched {stats_total:,} nodes, the release build '
                              f'{total:,}: the statistics changed the search (INVARIANT 40)')
        if sum(i + q for i, q in exclusive.values()) != total:
            problems.append('the statistics attribute a different number of nodes than bench')
        print()
        print(stats_report(total, events, exclusive, subtrees))
        stats = {'events': events, 'exclusive': exclusive, 'subtrees': subtrees}

    if args.json:
        pathlib.Path(args.json).write_text(json.dumps({
            'voyager': {'binary': args.voyager, 'bench': total, 'positions': counts,
                        'depths': [[[d, *s[d]] for d in sorted(s)] for s in searches]},
            'stockfish': reference,
            'stats': stats,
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

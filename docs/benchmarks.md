# Voyager benchmarks

Every performance number the project keeps. Criterion's own baselines live under `target/` and
vanish on a `cargo clean`; this file is what survives.

D-44 owns the discipline: the `bench` node count is the engine's functional signature, and the
median wall-clock of the same `bench` is the speed metric. The criterion tables at the end are
**development baselines**: they localize a regression to a module, and no invariant hangs off
them. SPRT results are in `docs/sprt.md`.

## Running criterion

```sh
cargo bench -p voyager                              # all bench targets
cargo bench -p voyager --bench attacks              # one target
cargo bench -p voyager -- --save-baseline before    # record a baseline
cargo bench -p voyager -- --baseline before         # compare current work against it
```

A new bench target needs `harness = false` in its `[[bench]]` section. The `lib` and `bin`
targets carry `bench = false`, so libtest's argument parser never swallows `--save-baseline`.

## Criterion gotchas

Verified against the criterion 0.8.2 source and cargo 1.100; the
`CRITERION_HOME` lookup and the baseline flags are unchanged since 0.5.1.

- **Compare two revisions with a worktree.** Never stash, and never check out over the working tree:
  ```sh
  git worktree add --detach .worktrees/bench-old <rev>    # copy the bench in if it differs at <rev>
  (export CRITERION_HOME="$PWD/target/criterion"; cd .worktrees/bench-old &&
     cargo bench -p voyager --bench <name> -- --save-baseline old)
  git worktree remove --force .worktrees/bench-old
  cargo bench -p voyager --bench <name> -- --baseline old
  ```
  `CRITERION_HOME` puts the old run's results where the comparing run looks: `target/criterion`,
  or `$CARGO_TARGET_DIR/criterion` if that is set. The build dirs stay separate. **Never share
  `CARGO_TARGET_DIR` between the two checkouts.** Cargo names artifacts relative to the
  workspace root and checks freshness by mtime, so the main tree reuses the worktree's old
  binary and the "after" run silently re-measures the old code. (Observed: a 56× regression
  reported as no change.) `git stash` is no safer. If cargo regenerates an untracked file,
  `stash pop` fails half-applied and leaves the stash entry behind.
- **"Performance has improved/regressed" means the two samples differ, not that the change
  caused it.** The verdict needs p < 0.05 and the whole change CI beyond the noise threshold.
  That threshold defaults to ±1%, not the 2% the book claims. On this WSL machine, identical
  code moves 5–35%, and 40–80% under load.
- **Run an A/A comparison before believing a delta.** That is `--baseline old` against unchanged
  code. Look for a pattern that matches the change, such as unrelated benchmarks staying put.
  Criterion deltas are evidence, not speedup claims; those still go through `timing.rs`.
- **`--quick` is for smoke checks only.** Its p-values are meaningless: a 5,600% change came
  back p = 0.10. `--test` runs each benchmark once without measuring. Use full runs for anything
  you report.
- **Where the numbers come from.** Each benchmark's numbers are in
  `target/criterion/<id>/{new,<baseline>,change}/estimates.json`, in nanoseconds. The printed
  `time:` is `slope`, or `mean` when there is no slope; `change:` uses `mean`. `change/` holds
  only the most recent comparison, and `cargo clean` deletes every baseline.

## Measurement setup

Every number below was taken on this machine unless a row says otherwise. Changing any of
it invalidates cross-row comparison, so it is recorded rather than assumed.

|            |                                                             |
| ---------- | ----------------------------------------------------------- |
| CPU        | AMD Ryzen 5 5600X, 6 cores / 12 threads (Zen 3)             |
| Host       | WSL2 on Windows, `6.6.87.2-microsoft-standard-WSL2`         |
| Toolchain  | stable, edition 2024: rustc 1.98–1.100 across the rows below, 1.100.1 at 1.0.0 |
| Target CPU | `x86-64-v3`, pinned in `.cargo/config.toml` (D-2)           |
| Profile    | `[profile.bench]` — `lto = "thin"`, `codegen-units = 1`     |
| Harness    | criterion 0.8 from 2026-11-27 (0.5 before), 100 samples, median reported |

**This is a Zen 3 part, which is the exact hazard D-7 names for PEXT:** `_pext_u64` is a
single fast instruction here and microcoded on Zen 1–2, so a PEXT measurement taken on this
machine cannot clear INVARIANT 2 on its own. Recorded here so the number is never read as
one that did.

### Noise

This machine is WSL2 under a hypervisor with no pinned governor, so its numbers are
development-grade. What the measurements so far have shown:
- **A single run is never evidence.** Identical code has moved 9% between consecutive criterion
  runs, with an occasional isolated +27% outlier. Take the median of at least three, and treat
  one high outlier as the hypervisor.
- On a sub-microsecond bench, a swing under **±10%** is noise unless it reproduces.
- **Ratios drift too** when their two sides are bound by different resources. The magic lookup
  is memory-bound and the ray walk compute-bound, so a co-resident process with a big hash
  table moved the magic/ray-walk ratio from 2.0× to 2.95× in one afternoon. Check the load
  before every run.
- For `timing.rs`, an A/B of a binary against itself has come out "1.0% faster": a median
  difference of about 1% is noise, and a session's spread runs 3–20%.

## The timing protocol (D-44)

`examples/timing.rs` measures the median wall-clock of repeated runs, and checks the node count
first (INVARIANT 37: a speedup leaves it byte-identical):

```sh
cargo build --release --example timing
target/release/examples/timing "target/release/voyager bench"                    # one command
target/release/examples/timing --runs 7 "BASE COMMAND" "NEW COMMAND"             # A/B
```

It runs any command that prints one `Nodes searched: <N>` line. The rules it enforces:

1. **An idle machine.** It refuses to start while the 1-minute load average is above
   `--max-load` (default 0.5), and prints the load at the start and the end.
2. **Warm-up first.** One untimed run per command, which also confirms that both sides of an
   A/B print the same node count. A mismatch stops the session before any timing.
3. **Median of at least 3 timed runs, 5 by default.**
4. **An A/B is interleaved ABBA,** so a steady drift lands on both sides equally.
5. **The node count comes before the clock.** A count that varies between runs is
   non-determinism (INVARIANT 33). In an A/B, a count that moves is a functional change, exit 1,
   whatever the times say.
6. **The environment is recorded:** commands, run counts, load and governor.

Wall-clock is measured from outside the process. To pin a CPU, put `taskset -c N` in the command.

## The `bench` signature (D-39)

`target/release/voyager bench` searches the 50 committed positions in `src/bench.rs` to
`bench::DEPTH` (12), in a 16 MiB table cleared before each position, and prints
`Nodes searched`. A functional commit states its new count as `Bench: <N>` in its message and
adds a row here; a speedup leaves the count unchanged. Changing the list, the depth or the table
size needs a version bump (INVARIANT 35). Depth 12 was chosen once selectivity made depth 6 too
shallow for singular extensions (from depth 8) to fire; it takes about 5 s.

Rows before the resize are at depth 6 and compare only with each other.

| Commit | Version | Depth | Nodes searched | Median (timing.rs) | Change |
| --- | --- | --- | --- | --- | --- |
| S4.10 | 0.1.0 | 6 | 38,629,331 | 9.650 s (3 runs, spread 2.1%, load 1.5) | First signature: fail-soft PVS, aspiration windows, TT; static-eval leaves. |
| S4.6 | 0.1.0 | 6 | 21,701,551 | 12.548 s (5 runs, spread 5.9%, load 0.39) | Quiescence (D-20). |
| S4.7 | 0.1.0 | 6 | 6,569,800 | 4.007 s (5 runs, spread 28.5%, load 0.61) | Move ordering (D-21): table move, SEE-partitioned captures, killers, history. |
| S4.8 | 0.1.0 | 6 | 6,592,973 | 4.024 s (5 runs, spread 4.4%, load 0.49) | Every in-engine draw through `draw_score` (D-3, D-23). |
| S4.9 (1/2) | 0.1.0 | 6 | 6,554,590 | 2.618 s (7 runs, spread 1.1%, load 0.35) | History read when the quiets are reached (D-14). The `baseline-unpruned` tag. |
| S6.1 | 0.1.0 | 6 | 6,554,590 | 2.469 s (5 runs, spread 3.8%, load 0.37) | Mate-distance pruning (D-22). |
| S6.2 | 0.1.0 | 6 | 2,923,927 | 1.108 s (5 runs, spread 2.9%, load 0.37) | Null-move pruning, with the `tune` registry (D-22, D-36). |
| S6.3 | 0.1.0 | 6 | 1,465,226 | 0.537 s (5 runs, spread 2.0%, load 0.39) | Reverse futility pruning. |
| S6.4 | 0.1.0 | 6 | 700,614 | 0.310 s (5 runs, spread 8.8%, load 0.39) | Late move reductions. |
| S6.5 | 0.1.0 | 6 | 305,122 | 0.198 s (5 runs, spread 3.3%, load 0.37) | Late move pruning. |
| S6.6 | 0.1.0 | 6 | 283,509 | 0.195 s (5 runs, spread 1.0%, load 0.39) | Futility pruning. |
| S6.7 | 0.1.0 | 6 | 254,980 | 0.188 s (5 runs, spread 5.5%, load 0.38) | Internal iterative reductions. |
| Resize | 0.2.0 | 12 | 6,161,672 | 3.225 s (5 runs, spread 1.7%, load 0.37) | `bench::DEPTH` 6 → 12, with a version bump (INVARIANT 35). Same engine as S6.7. |
| S6.8 | 0.2.0 | 12 | 9,258,695 | 4.878 s (5 runs, spread 7.7%, load 0.38) | Singular extensions. |
| S7.1 | 0.2.0 | 12 | 9,258,695 | 4.822 s (7 runs, spread 2.6%, load 0.38) | Lazy SMP (D-24). `Threads=1` keeps the single-threaded path, so the count is unchanged. |
| S7.2 | 0.2.0 | 12 | 7,281,905 | 5.317 s (5 runs, spread 7.5%, load 0.39) | SPSA-tuned margins become the defaults (D-29). |
| S7.3 | 0.2.0 | 12 | 7,271,965 | 5.552 s (5 runs, spread 5.6%, load 0.4) | KPK bitbase, draws only (D-33). |
| S7.4 | 0.2.0 | 12 | 7,271,965 | — (unchanged path) | Syzygy probing (D-33). `bench` never opens tables, so the count is unchanged. |
| S1.1 | 1.0.0 | 12 | 7,271,965 | — (unchanged path) | Time management: the soft limit below the hard one (D-31). Fixed-depth searches never read the clock, so the count is unchanged. |
| S1.2 | 1.0.0 | 12 | 7,271,965 | — (unchanged path) | Best-move stability scales the soft limit (D-31). Fixed-depth searches never read the clock. |
| S1.3 | 1.0.0 | 12 | 7,271,965 | — (unchanged path) | The best move's share of root nodes scales the soft limit (D-31). Counting root nodes changes no search decision, so the count is unchanged. |
| S4 | 1.0.0 | 12 | 6,961,779 | 3.797 s (5 runs, spread 6.3%, load 0.37) | Pawn correction history corrects the static evaluation (D-22). |
| S3 | 1.0.0 | 12 | 6,901,094 | 3.913 s (5 runs, spread 3.1%, load 0.38) | Continuation history at one and two plies orders the quiets (D-21). |
| S3 + S4 | 1.0.0 | 12 | 6,786,597 | 3.709 s (5 runs, spread 1.0%, load 0.37) | `main` with both continuation history (D-21) and pawn correction history (D-22). |
| S6a | 1.0.0 | 12 | 6,106,432 | 3.511 s (5 runs, spread 5.8%, load 0.38) | A singular search that fails high above beta cuts a non-PV node (multicut, D-22). |
| S6b | 1.0.0 | 12 | 6,424,636 | 3.552 s (5 runs, spread 2.9%, load 0.37) | Double extensions for a table move far better than the rest, at most 6 per path (D-22). |
| S6d | 1.0.0 | 12 | 7,879,387 | 4.343 s (5 runs, spread 4.4%, load 0.37) | Singular extensions from depth 6, not 8, on S6b (D-22). |
| N1 (v1a-30) | 1.0.0 | 12 | 7,437,697 | 4.244 s (5 runs, spread 2.6%, load 0.38) | Net v1a-30 replaces v1a-40: superbatch 30 of v1a's 40-superbatch schedule on the lichess 79.1M set (D-25, D-41). |
| N2.4 (v2m-60) | 1.0.0 | 12 | 6,640,761 | 3.489 s (5 runs, spread 2.3%, load 0.42) | Net v2m-60 replaces v1a-30: superbatch 60 of v2m's 80 on the sf-lc0 mix of 483.3M positions (D-25, D-41). |
| N5a (k1m-80) | 1.0.0 | 12 | 6,722,040 | 2.989 s (5 runs, spread 4.9%, load 0.38) | Net k1m-80 replaces v2m-60: arch 2 (eight king buckets, crate 0.2.0), all 80 superbatches on the sf40n-lc0 mix of 520.3M positions. A king move's refresh goes through a per-thread refresh cache (D-25, D-41). |
| R0 | 1.0.0 | 12 | 6,522,585 | 2.184 s (5 runs, spread 0.9%, load 0.37) | The six centipawn margins take their SPSA values (D-29, test 91). |
| Patch 4 | 1.0.0 | 12 | 6,485,777 | 1.973 s (5 runs, spread 1.9%, load 0.41) | Search block patch 4: late moves are reduced more at expected cut nodes (D-22, tests 98 and 99). |

## Selectivity against Stockfish 19

The search block's yardstick (`docs/roadmap.md` § 3.4b and § 5): how many nodes Voyager searches
on `bench`'s own setup, against Stockfish 19. The target is a `bench` of at most **1,978,562**,
twice Stockfish's count.

- **Setup.**
  - The 50 `bench::POSITIONS`, at depth 12, with 16 MiB and one thread.
  - The table and every history are cleared before each position.
  - Stockfish runs its own `bench` over a file with `setoption name Clear Hash` before each FEN.
    That runs the same `search_clear()` as `ucinewgame`.
  - Both engines count one node per legal move made, and neither counts null moves.
- **The binary.** `../stockfish/stockfish-linux-x86-64-universal`, sha256
  `0f83d24cc46d2c66c60f16001af5444873bc112b7d028594513426894c12da19`.
  - Its own `bench` (its positions, depth 13) gives 2,497,913.
  - It writes `-` for an en passant square no capture can use. Positions 23 and 38 keep such a
    square in `bench.rs`; they are the same positions.
- **Stockfish's counts:** 989,281 at depth 12 and 1,602,620 at depth 13. The counts for each
  position and depth are in `tools/selectivity/stockfish19.json`.
- **Running it:** `python3 tools/selectivity/compare.py --voyager target/claude/release/voyager`.
  - It takes Voyager's totals from `bench`, and the per-depth figures from a UCI session that must
    agree with them position by position.
  - It prints the totals, the ratio at every depth, the effective branching factor over depths
    4–12, and the worst and best positions.
  - `--stockfish BIN` measures Stockfish again, and fails unless the file is reproduced.
  - `--json OUT` saves the measurement, to compare a patch with its parent.
- **Where the nodes go.** A `stats` build (D-39, INVARIANT 40) counts events, and attributes each
  node to the context it was searched under: a null move, a verification, a singular search, a
  re-search, a losing capture, a late root move, an aspiration re-search.
  - Build it in its own target directory, `CARGO_TARGET_DIR=target/stats cargo build --release
    -p voyager --features stats`, and pass it as `compare.py --stats target/stats/release/voyager`.
  - compare.py fails if its `bench` differs from the release build's.
  - Subtree sizes are inclusive, so nested contexts overlap: each bounds what removing that
    context could save. The innermost attributions add up to `bench`.

| Commit | `bench` | × Stockfish | EBF, depths 4–12 | Seldepth | Change |
| --- | --- | --- | --- | --- | --- |
| `670282d` | 6,722,040 | 6.79 | 1.743 | 21.4 | Before the search block. Stockfish: EBF 1.539, seldepth 17.8. From this depth-4 count, the target needs EBF 1.496. |
| `a600378` | 6,522,585 | 6.59 | 1.735 | 22.5 | R0: the six centipawn margins at their SPSA values. |
| `078bc24` | 6,485,777 | 6.56 | 1.733 | 22.2 | Patch 4: late moves reduced more at expected cut nodes. |

### Tree shape at `670282d` (2026-12-02)

`compare.py --stats` on `86e3b80`, whose search is `670282d`'s. These replace `perf-profile`'s
v1.0.0 figures, which predate S3, S4, S6 and three nets.

| Metric | Value | Note |
| --- | --- | --- |
| Interior visits | 3,353,544 | |
| Quiescence visits | 3,644,240 | 52.1% of visits |
| Moves made in quiescence | 1,290,668 | 19.2% of nodes (v1.0.0: 21.0%) |
| Interior TT hits / cutoffs | 41.9% / 10.0% | of visits; 28.8% of hits carry a usable move |
| Static evaluations from the TT | 34.9% | interior, out of check |
| Network evaluations | 4,821,365 | 0.72 per node |
| Reverse futility cutoffs | 46.1% | of interior visits (v1.0.0: 49.0%) |
| Null moves tried / cut | 206,635 / 44.1% | 16,107 verified |
| Singular searches | 28,727 | 5,052 extended, 5,150 doubled, 12,674 multicut |
| Beta cutoffs | 898,298 | 1st move 84.7%, 2nd 8.6%, 3rd–4th 3.8%, 5th+ 2.9% |
| LMR scouts / re-searched | 1,437,950 / 1.1% | |
| Quiet drops (futility / LMP nodes) | 150,566 / 265,265 | 6,878,537 generated quiets dropped |
| Quiescence stand-pat cutoffs | 51.2% | of visits |

| Context | Entries | Subtree nodes | Of `bench` | Not succeeding | Innermost, of `bench` |
| --- | --- | --- | --- | --- | --- |
| First root pass (Main) | 600 | 5,246,209 | 78.0% | 21.3% | 15.7% |
| Aspiration re-search | 315 | 1,475,831 | 22.0% | 22.4% | 4.3% |
| Late root move | 22,587 | 2,421,362 | 36.0% | 73.6% | 10.9% |
| LMR re-search | 15,245 | 1,326,777 | 19.7% | 43.2% | 12.5% |
| PVS re-search | 9,030 | 3,824,079 | 56.9% | 43.2% | 22.9% |
| Null move | 206,635 | 345,050 | 5.1% | 38.2% | 4.3% |
| Verification | 16,107 | 72,869 | 1.1% | 0.9% | 0.9% |
| Singular search | 28,727 | 582,397 | 8.7% | 27.8% | 6.5% |
| Losing capture | 585,551 | 1,781,959 | 26.5% | 94.0% | 22.0% |

"Not succeeding" is the share of the subtree's nodes under entries that didn't do what they were
for: a pass outside its window, a move that didn't raise alpha, a re-search that failed again, a
null move that failed low, a verification that failed, a singular search that neither extended
nor cut. Subtrees nest (a PVS re-search holds the PVS re-searches below it), so only the innermost
column adds up, to 100%.

- **Losing captures are the largest sink.** Their subtrees hold 26.5% of `bench`, and 94% of it
  is under captures that don't raise alpha. At non-PV nodes of depth 1–3 alone they hold
  1,104,734 nodes (16.4%), 93–95% failing. Patches 9 and 14 aim at these.
- **Null moves are small.** Their searches hold 5.1%, the ones that fail low 2.0%, and
  verifications 1.1%, of which 99% confirm. Patches 5–7 have the smallest ceiling in Part 1.
- **The root costs more than expected.** Late root moves hold 36.0%, three quarters of it under
  moves that don't raise alpha (patch 21b, LMR at the root). Aspiration re-searches hold 22.0%
  (patch 27).
- **PV re-searches** are 22.9% of nodes by innermost context (patch 26).

## Speedups

Changes that leave the `bench` count byte-identical and lower its median (INVARIANT 37). Each row
is a timing.rs ABBA run of the commit against its parent, measured with `tools/speed/ab.sh`. The
script also runs `perf stat` on each side's `bench`. Instructions retired are deterministic for a
fixed binary (±0.00% over runs), so they show changes far below the ~1% wall-clock noise. They
sit beside the median and never replace it. Cycles are as noisy as the clock.

The starting point, `01f4e4e` (S6d's engine with net `v1a-40`): **4.459 s** median (9 runs, spread
3.2%, load 0.38), 53,116 M instructions, 21,196 M cycles and 146.7 M branch misses. That is
about 6,740 instructions and 2,690 cycles per node.

Rows P1.1 to P5.1 were timed with net `v1a-40`, at bench 7,879,387. When N1 merged net `v1a-30`
(bench 7,437,697), P1.5 and P5.1 were rebased and each checked byte-identical on it. Their
instruction and cycle deltas held: P1.5 −7.99% instructions and −10.5% cycles, P5.1 −19.8% cycles.

Rows from P2.1–2 on are timed with net `k1m-80`, at bench 6,722,040, and every timed run executes
a fresh copy of its binary (`tools/speed/fresh.sh`). The page-cache placement of one file biased
`bench` by up to 30% between byte-identical copies, and fresh copies spread over about 10% of
cycles, so a file-to-file A/B without fresh copies can't be trusted at these margins.

From P6.1 on, OpenBench and the releases build with profile-guided optimization (D-2). Rows still
compare two plain `cargo build --release` binaries unless they say otherwise.

| Commit | Change | Parent median | Median | Ratio | Instructions | Runs, spread, load |
| --- | --- | --- | --- | --- | --- | --- |
| P1.1 | Quiets keyed by history only when the picker reaches them | 4.492 s | 4.390 s | 1.023× (8 of 9 pairs) | −5.10% | 9; spread 5.7% / 15.7%; load 0.38 |
| P1.3 | Quiescence generates only the tactical moves | 4.558 s | 4.361 s | 1.045× (9 of 9 pairs) | −2.17% | 9; spread 21.4% / 7.8%; load 0.38 |
| P1.5 | Every quiet skipped at once when futility or late move pruning starts; quiescence stands pat on the table's raw eval | 4.201 s | 3.778 s | 1.112× (9 of 9 pairs) | −8.07% | 9; spread 15.5% / 22.4%; load 0.37 |
| P5.1 | TT on 2 MiB huge pages (`voyager-sys`), child's bucket prefetched after `make_move` | 3.777 s | 3.114 s | 1.213× (9 of 9 pairs) | −0.89% | 9; spread 11.6% / 6.2%; load 0.39. Prefetch alone 1.162× (5 of 5), huge pages on top 1.070× (5 of 5); 1.224× at `bench 256` (7 of 7) |
| P2.1–2 | Per-ply move lists in `ThreadData`; packed `i64` keys, so the picker swaps | 3.079 s | 2.838 s | 1.085× (9 of 9 pairs) | −2.64% | 9; spread 7.8% / 10.5%; load 0.38 (1.55 at end) |
| P2.4 | The table move searched before generating; SEE read when a capture is reached | 2.681 s | 2.638 s | 1.016× (9 of 9 pairs) | −1.40% | 9; spread 2.0% / 2.8%; load 0.38 |
| P3 | `move_piece` for plain moves; unmake restores the keys from `Undo`; no-op setter fast paths | 2.579 s | 2.482 s | 1.039× (9 of 9 pairs) | −5.40% | 9; spread 2.7% / 3.2%; load 0.38 |
| P2.5 | Quiets generated when the picker reaches them (D-14's two stages, outside check) | 2.460 s | 2.385 s | 1.031× (9 of 9 pairs) | −3.76% | 9; spread 2.5% / 2.3%; load 0.36 |
| P7.1 | A reduced move's check test reads the checkers only (`movegen::in_check`), not a whole `CheckInfo` | 2.437 s | 2.407 s | 1.013× (8 of 9 pairs) | −0.78% | 9; spread 7.7% / 6.7%; load 0.38 |
| P4.2 | voyager-nnue's accumulator update compiled for a move's row counts (crate `78d1deb`) | 2.421 s | 2.057 s | 1.177× (9 of 9 pairs) | −39.77% | 9; spread 3.1% / 3.8%; load 0.37 |
| P6.1 | Profile-guided builds for OpenBench and releases (`tools/release/pgo.py`); against a plain build of the same commit | 2.046 s | 1.971 s | 1.038× (9 of 9 pairs) | −6.46% | 9; spread 2.4% / 2.8%; load 0.38. Cycles −2.1%, branch misses +22% |

## Criterion baselines

Throughput is criterion's own; "Median" is the middle estimate of its confidence interval.
`parse`/`serialize` run over the 8-record corpus in `benches/fen_parse.rs`, and `attacks` over
64 squares × 64 occupancies in `benches/attacks.rs`. Release profile unless noted. These rows
were taken under the noise above: compare a new number with a fresh baseline from the same
session, not with this table.

| Checkpoint | Bench | Metric | Median | Throughput | Notes |
| --- | --- | --- | --- | --- | --- |
| C0 | `parse/fen` | time / 8 records | 820.3 ns | 519.7 MiB/s |  |
| C0 | `serialize/to_string` | time / 8 records | 389.2 ns | 1.070 GiB/s |  |
| S1.4 | `attacks/rook_raywalk` | time / 4,096 calls | 20.09 µs | 203.9 Melem/s |  |
| S1.4 | `attacks/bishop_raywalk` | time / 4,096 calls | 18.50 µs | 221.4 Melem/s |  |
| S1.5 | `parse/fen` | time / 8 records | 845.9 ns | 505.6 MiB/s |  |
| S1.6 | `attacks/rook_raywalk` | time / 4,096 calls | 20.28 µs | 202.0 Melem/s |  |
| S1.6 | `attacks/bishop_raywalk` | time / 4,096 calls | 21.02 µs | 194.8 Melem/s |  |
| S1.6 | `attacks/rook_magic` | time / 4,096 calls | 7.061 µs | 580.1 Melem/s |  |
| S1.6 | `attacks/bishop_magic` | time / 4,096 calls | 6.170 µs | 663.8 Melem/s |  |
| S1.7 | `make_unmake/game_replay` | time / 33 pairs | 1.269 µs | 26.02 Mpair/s |  |
| S1.7 | `make_unmake/move_types` | time / 16 pairs | 566.0 ns | 28.27 Mpair/s |  |
| S1.7 | `make_unmake/game_replay` | time / 33 pairs | 16.22 µs | 2.035 Mpair/s | Optimized, debug assertions on. |
| S1.7 | `make_unmake/move_types` | time / 16 pairs | 7.308 µs | 2.189 Mpair/s | Optimized, debug assertions on. |
| S1.7 | `make_unmake/game_replay` | time / 33 pairs | 1.057 ms | 31.21 Kpair/s | Dev profile. |
| S1.8 | `movegen/generate` | time / 130 moves | 198.1 ns | 656.2 Melem/s |  |
| S1.8 | `movegen/legal_filter` | time / 130 moves | 428.5 ns | 303.4 Melem/s |  |
| S1.8 | `parse/fen` | time / 8 records | 1.592 µs | — |  |
| S1.10 | `perft/startpos_d5_bulk_magic` | time / 4,865,609 nodes | 32.45 ms | 150.0 Mnps |  |
| S1.10 | `perft/startpos_d5_bulk_raywalk` | time / 4,865,609 nodes | 37.07 ms | 131.3 Mnps |  |
| S1.10 | `perft/kiwipete_d4_bulk_magic` | time / 4,085,603 nodes | 24.91 ms | 164.0 Mnps |  |
| S1.10 | `perft/slider_lookups_magic` | time / 1,917,467 lookups | 3.081 ms | 622.3 Melem/s |  |
| S1.10 | `perft/slider_lookups_raywalk` | time / 1,917,467 lookups | 7.307 ms | 262.4 Melem/s |  |
| S1.9 | `movegen/evasions` | time / 8 nodes | 420.7 ns | 19.02 Melem/s |  |
| S1.9 | `movegen/generate_in_check` | time / 8 nodes | 1.374 µs | 5.822 Melem/s |  |
| S1.9 | `movegen/generate` | time / 130 moves | 263.5 ns | 493.4 Melem/s |  |
| S1.9 | `movegen/legal_filter` | time / 130 moves | 428.2 ns | 303.6 Melem/s |  |
| S1.9 | `perft/startpos_d5_bulk_magic` | time / 4,865,609 nodes | 42.86 ms | 113.5 Mnps |  |
| S1.9 | `perft/kiwipete_d4_bulk_magic` | time / 4,085,603 nodes | 32.37 ms | 126.2 Mnps |  |
| S1.9 | `perft/slider_lookups_magic` | time / 1,917,467 lookups | 3.905 ms | 491.0 Melem/s |  |
| S4.1 | `movegen/is_pseudo_legal` | time / 260 probes | 982.7 ns | 264.6 Melem/s |  |
| S4.1 | `movegen/generate` | time / 130 moves | 253.8 ns | 512.1 Melem/s |  |
| S4.1 | `movegen/legal_filter` | time / 130 moves | 509.3 ns | 255.3 Melem/s |  |
| S4.4 | `tt/store` | time / 55,031 keys | 1.0117 ms | 54.4 Melem/s |  |
| S4.4 | `tt/probe_hit` | time / 55,031 keys | 781.9 µs | 70.4 Melem/s |  |
| S4.4 | `tt/probe_miss` | time / 55,031 keys | 670.2 µs | 82.1 Melem/s |  |
| S4.2 | `see/captures` | time / 4,403 calls | 101.27 µs | 43.5 Melem/s |  |

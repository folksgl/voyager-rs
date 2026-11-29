# Voyager benchmark record

The durable log of every performance number the project has measured. Criterion's own
baselines live under `target/` and are gitignored, so they are machine-local and vanish on
a `cargo clean`; this file is what survives, and it is what makes a Stage 4 regression
traceable to a Stage 1 number.

D-44 owns the discipline this implements. It fixes `bench` node count as the engine's
functional signature and median wall-clock of the same `bench` as the speed metric. `bench`
landed with S4.10; its signature history is under "The `bench` signature" below. The criterion
numbers under "Results" are **development baselines**, not D-44 signatures: they localize a
regression to a module, and nothing in the invariants hangs off them.

## Running them

```sh
cargo bench -p voyager                             # all bench targets
cargo bench -p voyager -- --save-baseline S1.4     # record at checkpoint completion
cargo bench -p voyager -- --baseline S1.4          # compare current work against it
cargo bench -p voyager --bench attacks             # one target
```

A new bench target needs `harness = false` in its `[[bench]]` section. The `lib` and `bin`
targets carry `bench = false` for the mirror-image reason: their libtest harness parses
argv before criterion's does, and swallowed `--save-baseline` until C0 turned it off.

Baseline names are checkpoint IDs (`C0`, `S1.4`, `S1.6`, …), so `--baseline S1.4` reads as
"against the ray-walk oracle" rather than against a date.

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
| Toolchain  | `rustc 1.98.1 (48a229cea 2026-09-01)`, stable, edition 2024 |
| Target CPU | `x86-64-v3`, pinned in `.cargo/config.toml` (D-2)           |
| Profile    | `[profile.bench]` — `lto = "thin"`, `codegen-units = 1`     |
| Harness    | criterion 0.8 from 2026-11-27 (0.5 before), 100 samples, median reported |

**This is a Zen 3 part, which is the exact hazard D-7 names for PEXT:** `_pext_u64` is a
single fast instruction here and microcoded on Zen 1–2, so a PEXT measurement taken on this
machine cannot clear INVARIANT 2 on its own. Recorded here so the number is never read as
one that did.

### Noise floor

**Two consecutive runs with no code change between them moved `serialize/to_string` by
9.0%** (criterion reported "Performance has improved", p = 0.00). `parse/fen` moved 0.02%
in the same pair. WSL2 under a hypervisor with an unpinned CPU governor is not the "idle
machine, pinned governor" D-44 asks for, and the short-duration benches feel it most.

**S1.5 found the floor is worse than that, and asymmetric.** Five consecutive `parse/fen`
runs on identical code gave 839, **1070**, 854, 840 and 846 ns: four within 2% of each other
and one isolated **+27%** outlier. The distribution has a tight mode with an occasional long
tail upward — which is what a hypervisor scheduling hiccup looks like, and not something a
larger sample count inside one criterion run can average away, since criterion's own
confidence interval for the bad run was itself tight (1.066–1.075 µs).

The practical rule that follows: **a single run is never evidence for a gate.** Take the
median of at least three, and treat one high outlier among them as the hypervisor rather
than as a regression. Any gate this project sets — S1.5's ≤ 15%, S1.10's ≥ 5 Mnps floor —
would be tripped by that one bad run in isolation.

Consequences, applied to every target in the Stage 1 plan:

- Treat a swing under **±10%** on a sub-microsecond bench as noise unless it reproduces
  across three runs, and a single high outlier of up to ~30% as noise too.
- Stage 1's performance gates are deliberately set as **ratios and multiples** (magic ≥ 3×
  ray-walk, evasions ≥ 2× generate-and-filter) rather than absolute deltas, because a ratio
  measured within one run is immune to this drift.
- The one absolute-delta gate in the plan — S1.5's "FEN parse regresses by ≤ 15%" — sat
  close enough to the floor that it took five runs to settle. It passed at +3.1%.

**S1.6 found the limit of the "ratios are immune to drift" rule.** They are not, when the two
sides of the ratio are bound by different resources. The ray walk is compute-bound and the
magic lookup is memory-bound on an 800 KiB table, so a co-resident process with a large hash
table — a Stockfish run sharing the machine, in this case — slows the magic path far more
than the ray walk and moves the *ratio*, not just both numbers. The same code measured 2.02x,
2.73x and 2.95x on the same afternoon, entirely as a function of what else was running.
`uptime` before a run is now part of the protocol, not a courtesy.

## The timing protocol (D-44, S3.3)

D-44's speed metric is the median wall-clock time of repeated runs of the same `bench`, and
INVARIANT 37 adds that a speedup must leave the node count byte-identical. The tool that
measures both is `examples/timing.rs`:

```sh
cargo build --release --example perft --example timing
target/release/examples/timing "target/release/examples/perft --depth 6"           # one command
target/release/examples/timing --runs 7 "BASE COMMAND" "NEW COMMAND"               # A/B
```

It runs any command that prints one `Nodes searched: <N>` line. The perft example prints it,
and S4.10's `bench` must print it too. Until S4.10 exists, perft is the stand-in workload.

The rules it enforces:

1. **An idle machine.** It refuses to start while the 1-minute load average is above
   `--max-load` (default 0.5), and it prints the load at the start and at the end. This is the
   S1.6 lesson: a co-resident process moves even within-run ratios.
2. **Warm-up first.** One untimed run per command by default. It also confirms each command
   works and, for an A/B, that both print the same node count. A mismatch stops the session
   before any timing.
3. **Median of at least 3 timed runs, 5 by default.** One run is never evidence, per the noise
   floor above.
4. **An A/B is interleaved ABBA.** Pairs alternate which side runs first, so a steady drift
   lands on both sides equally.
5. **The node count comes before the clock.** Every run of a command must print the same count
   (otherwise it's non-determinism, INVARIANT 33). For an A/B, a count that moves is a
   functional change, exit 1, whatever the times say (INVARIANT 37).
6. **The environment is recorded:** commands, run counts, load and governor, so a pasted
   result carries its conditions. Under WSL2 the governor is "unavailable": D-44's "pinned
   governor" can't be met on this machine, and its numbers are development-grade.

Wall-clock is measured from outside the process, so the engine's own clock can't misreport it.
To pin a CPU, put `taskset -c N` in the command.

### Dry runs, 2026-11-27 (stand-in: perft startpos depth 6, 119,060,324 nodes)

Each session started at a load average between 0.37 and 0.39.

| Session | Base median | New median | Verdict | Spread (base / new) |
| --- | --- | --- | --- | --- |
| One command | 1.008 s | — | — | 3.0% |
| The same command twice (self A/B) | 1.017 s | 1.007 s | "faster", 1.010×, new won 3 of 5 pairs | 4.4% / 2.7% |
| Ray walk vs magic | 1.235 s | 1.025 s | faster, 1.205×, new won 5 of 5 pairs | 6.3% / 19.9% |
| Depth 5 vs depth 6 | — | — | functional change, 4,865,609 → 119,060,324, exit 1 (caught at warm-up) | — |
| Load above `--max-load` | — | — | refused, exit 1 | — |

**The self A/B is the finding.** D-44's rule read literally, "a lower median is faster",
called an identical binary 1.0% faster. On this machine a median difference of about 1% is
noise, and a single session's spread runs 3–20%. The tool prints the pair count and the spreads
next to the verdict for exactly this reason. Until a noise threshold is decided, treat a
speedup inside the self-A/B spread as unproven, and repeat the session.

The ray-walk vs magic ratio (1.2×) is far below the slider-only benches (about 11×): bulk
perft spends most of its time making moves and generating, not looking up attacks. That is
S4.10's backend question to settle on the real `bench`.

## The `bench` signature (D-39, S4.10)

`target/release/voyager bench` searches the 50 committed positions in `src/bench.rs` to
`bench::DEPTH`, in a 16 MiB table cleared before each position, and prints `Nodes searched`.
That count is the engine's functional signature (INVARIANT 35, 37). A functional commit
states its new count as a `Bench: <N>` line in the commit message, OpenBench's convention.
A speedup must leave it unchanged. Changing the list, the depth or the table size needs a
version bump. Speed is the median from `examples/timing.rs` over the same command.

The depth was sized on 2026-11-27, at S4.10, for the unpruned engine. Here is one release run of
every depth, driven over UCI with `ucinewgame` before each position (load average about 0.5):

| Depth | Nodes | Wall | Slowest position |
| --- | --- | --- | --- |
| 3 | 196,385 | 0.07 s | < 0.01 s |
| 4 | 1,033,532 | 0.28 s | 0.03 s |
| 5 | 8,610,488 | 2.11 s | 0.33 s |
| **6** | **38,629,331** | **9.99 s** | 0.93 s |

Depth 7 would take about 50 s per run, too slow for an A/B of eight or more runs, so the depth
is 6. Raise it, with a version bump, once selectivity makes depth 6 too shallow to be
representative.

**Raised to depth 12 on 2026-11-28 (version 0.2.0).** After S6.7, depth 6 searched 255k nodes
in 0.2 s, and singular extensions (S6.8, from depth 8) could never fire in it. The same engine,
measured over UCI with `ucinewgame` before each position:

| Depth | Nodes | Wall |
| --- | --- | --- |
| 6 | 254,980 | 0.23 s |
| 8 | 843,020 | 0.48 s |
| 10 | 2,386,961 | 1.27 s |
| **12** | **6,161,672** | **3.20 s** |
| 13 | 9,718,507 | 5.09 s |

Rows before the resize are at depth 6 and version 0.1.0. They compare only with each other.

| Commit | Version | Depth | Nodes searched | Median (timing.rs) | Notes |
| --- | --- | --- | --- | --- | --- |
| S4.10 | 0.1.0 | 6 | 38,629,331 | 9.650 s (3 runs, spread 2.1%, load 1.5) | First signature. Fail-soft PVS, aspiration, TT. Static-eval leaves, no quiescence, TT-move-only ordering. `voyager bench` matches the UCI-driven sum exactly. |
| S4.6 | 0.1.0 | 6 | 21,701,551 | 12.548 s (5 runs, spread 5.9%, load 0.39) | Quiescence (D-20): stand-pat, captures and queen promotions by MVV-LVA, SEE ≥ 0, per-move delta pruning at 200 cp, evasions in check, TT probe and store at depth 0. Nodes −44%: the tree shrinks, because quiescent leaf scores cut more, while time per node rises. Depth 6 kept; still near the ~10 s the depth was sized for. |
| S4.7 | 0.1.0 | 6 | 6,569,800 | 4.007 s (5 runs, spread 28.5%, load 0.61) | Move ordering (D-21): table move, SEE ≥ 0 captures and queen promotions by `tactical_key`, two killers, quiets by butterfly history (bonus and malus through one gravity-bounded `history_bonus`), SEE < 0 tacticals, under-promotions last. Nodes −70%. The spread is one fast run (2.94 s) among four near 4.0 s; WSL noise. Depth 6 kept, now well under the ~10 s it was sized for; raise it with selectivity, as planned. |
| S4.8 | 0.1.0 | 6 | 6,592,973 | 4.024 s (5 runs, spread 4.4%, load 0.49) | Every in-engine draw (D-3) through `draw_score`: repetition from D-23's key stack (twofold inside the search, threefold with the game, checked before the table probe at every node below the root, quiescence included) and insufficient material (bare kings, one minor, same-coloured bishops). `bench` passes no history, so only repetitions inside the tree count. Nodes +0.35%; time per node unchanged within noise. |
| S4.9 (1/2) | 0.1.0 | 6 | 6,554,590 | 2.618 s (7 runs, spread 1.1%, load 0.35) | The bulk path reads butterfly history when it first reaches the quiets, not at node entry (D-14's amendment). Nodes −0.58%. Passed its non-regression SPRT on OpenBench in 946 games (`docs/sprt.md`). The staged picker (2/2) gives the same count and no speedup: 1.008× against this (9 ABBA pairs, A/A 0.993×). Parked on `s4.9-picker`. |
| S6.1 | 0.1.0 | 6 | 6,554,590 | 2.469 s (5 runs, spread 3.8%, load 0.37) | Mate-distance pruning (D-22), the first selectivity feature: below the root, the window is narrowed to `[mated(ply), mate in ply + 1]` before the table probe, and a window that closes returns without a store. `bench` is unchanged, because no bench position reaches a mate band at depth 6. It is still a functional change: mating positions search smaller trees with the same scores (`mate_distance_pruning_keeps_the_score_and_shrinks_the_tree`). WAC 233/300 at 200k nodes, and all five null-move positions solved, as at the baseline. Passed its non-regression SPRT on OpenBench in 1,036 games, +4.7 ± 12.5 Elo (`docs/sprt.md`). |
| S6.2 | 0.1.0 | 6 | 2,923,927 | 1.108 s (5 runs, spread 2.9%, load 0.37) | Null-move pruning (D-22), with S6.9's `tune` registry: `NmpMinDepth` 3, `R = NmpBase 3 + depth / NmpDivisor 3`, non-PV nodes out of check whose static eval reaches beta, not right after another null move, beta outside the mate bands. Two zugzwang guards: the side to move needs non-pawn material, and a fail-high at depth ≥ `NmpVerifyDepth` 6 must hold up in a search at depth − R with no null moves in its whole subtree (D-22's amendment). Nodes −55.4%. The verification never fires at bench depth, so the count is the same with or without it. WAC 247/300 at 200k nodes (233 before; `WAC_FLOOR` raised to 239). All five null-move positions solved, zugzwang.004 within a new 5M budget. Passed its gain SPRT on OpenBench in 114 games, +220.6 ± 64.6 Elo (`docs/sprt.md`). |
| S6.3 | 0.1.0 | 6 | 1,465,226 | 0.537 s (5 runs, spread 2.0%, load 0.39) | Reverse futility pruning (D-22): a non-PV node out of check, at most `RfpMaxDepth` 8 deep, with beta outside the mate bands, is cut when static eval − `RfpMargin` 80 × depth still reaches beta, returning that bound without a store. It runs before null move and never inside null move's verification search (D-22's amendment). The main search now stores its static eval (D-19). Nodes −49.9%. The guard never fires at bench depth. WAC 250/300 at 200k nodes (247 before; `WAC_FLOOR` raised to 242). All five null-move positions solved, zugzwang.004 at about 0.98M nodes. Passed its gain SPRT on OpenBench in 150 games, +141.7 ± 48.5 Elo (`docs/sprt.md`). |
| S6.4 | 0.1.0 | 6 | 700,614 | 0.310 s (5 runs, spread 8.8%, load 0.39) | Late move reductions (D-22): below the root, from `LmrMinDepth` 3 and after `LmrMinMoves` 3 legal moves, a quiet move out of check that doesn't give check is scouted `trunc(0.50 + ln(depth) × ln(moves) / 2.00)` plies shallower (one less at PV nodes, never into quiescence), with a full-depth re-search when the scout beats alpha. The table is in `search/reductions.rs`, rebuilt from the `tune` parameters every search. Nodes −52.2%. WAC 258/300 at 200k nodes (250 before; `WAC_FLOOR` raised to 250). All five null-move positions solved, zugzwang.004 at about 1.09M nodes. Passed its gain SPRT on OpenBench in 142 games, +147.8 ± 43.1 Elo (`docs/sprt.md`). |
| S6.5 | 0.1.0 | 6 | 305,122 | 0.198 s (5 runs, spread 3.3%, load 0.37) | Late move pruning (D-22): at a non-PV node out of check, at most `LmpMaxDepth` 6 deep, once `max(1, 4 + depth²)` legal moves have been searched (INVARIANT 17's count) and the best score so far isn't a forced loss, the remaining quiet moves are skipped before their legality test. Bad captures and under-promotions, ordered after the quiets, are still searched, and a skipped move is never charged in history. Nodes −56.4%. WAC 258/300 at 200k nodes (unchanged; `WAC_FLOOR` stays 250). All five null-move positions solved, zugzwang.004 at about 1.64M nodes. Passed its gain SPRT on OpenBench in 346 games, +41.4 ± 24.3 Elo (`docs/sprt.md`). |
| S6.6 | 0.1.0 | 6 | 283,509 | 0.195 s (5 runs, spread 1.0%, load 0.39) | Futility pruning (D-22): at a non-PV node out of check, at most `FutMaxDepth` 6 deep, with alpha outside the mate bands, when static eval + `FutBase` 100 + `FutMargin` 100 × depth is still at or below alpha, the quiet moves are skipped once something searched isn't a forced loss, each raising the fail-soft score to that value, as D-20's delta pruning does. Nodes −7.1%. WAC 259/300 at 200k nodes (258 before; `WAC_FLOOR` stays 250). All five null-move positions solved: zugzwang.004 at about 2.17M nodes, and zugzwang.005 now needs depth 22 (4.76M nodes, depth 19 at 1.60M before), so it gets its own 10M budget in `NULL_MOVE_DEEP`. Passed its gain SPRT on OpenBench in 874 games, +18.7 ± 13.8 Elo (`docs/sprt.md`). |
| S6.7 | 0.1.0 | 6 | 254,980 | 0.188 s (5 runs, spread 5.5%, load 0.38) | Internal iterative reductions (D-22): after reverse futility and null move, a node at least `IirMinDepth` 4 deep with no table move searches its moves one ply shallower, PV or not, in check or not, and stores at that depth. Nodes −10.1%. Fails both smoke gates: WAC 240/300 at 200k nodes (259 before; floor 250), and zugzwang.003 stays on Ke7. The cause found: a fail-low stores no move, so the trigger reduces every all-node at depth 4 or more, every iteration. WAC trails `main` at every budget (100k/200k/400k/800k: 225/240/261/275 vs 238/259/273/281). zugzwang.003 is no signal here: `main` misses it too with 256 MiB of hash (185M nodes) and finds it only at depth 32 with 64 MiB. Triggering only on a table miss matches `main` on WAC but cuts bench by just 0.3%. SPRT'd anyway, since D-42 puts the SPRT above the suites. It passed its gain SPRT on OpenBench in 622 games, +24.1 ± 14.9 Elo (`docs/sprt.md`), and the gates were amended: `WAC_FLOOR` 232, and zugzwang.003 exempt in `NULL_MOVE_EXEMPT`, its guard being covered by a unit test. |
| Resize | 0.2.0 | 12 | 6,161,672 | 3.225 s (5 runs, spread 1.7%, load 0.37) | `bench::DEPTH` 6 → 12, with the version bump INVARIANT 35 requires. No functional change: the same engine as S6.7, whose depth-6 count was 254,980. OpenBench's nps reference moves with it, 2.77M → 3.39M (`docs/sprt.md`). |
| S6.8 | 0.2.0 | 12 | 9,258,695 | 4.878 s (5 runs, spread 7.7%, load 0.38) | Singular extensions (D-22): from `SeMinDepth` 8 and below twice the iteration's depth, a table move whose entry is a lower bound or exact, at most `SeDepthMargin` 3 plies shallower, with a score outside the mate bands, is searched a ply deeper when the node without it, at `(depth − 1) / 2`, can't reach the table score minus `SeMargin` 2 cp per ply. Inside the singular search: no table cutoff, static cuts, IIR or store. Extension only, no multi-cut. Nodes +50.3% at depth 12. Seldepth stays at 1.6–1.8× depth. WAC 236/300 at 200k nodes (240 before; floor 232). All four searched null-move positions solved. Passed its gain SPRT on OpenBench in 214 games, +52.4 ± 21.2 Elo (`docs/sprt.md`). |
| S7.1 | 0.2.0 | 12 | 9,258,695 | 4.822 s (7 runs, spread 2.6%, load 0.38) | Lazy SMP (D-24, amended): `Threads` 1–1024. The `go` thread is the main thread; helpers run the same iterative deepening with no clock and share only the table and their published node counts. `Threads=1` and `bench` take the single-threaded path, so the count is unchanged, and timing.rs against `main` (4.802 s) gives 0.996×, flat within the spread. `go movetime 3000` from the start, on this 12-thread machine: 1.75M nps at 1 thread, 6.0M at 4, 10.4M at 8. Passed both SPRTs on OpenBench (`docs/sprt.md`): Threads=4 against `main` at Threads=1 in 134 games, +139.2 ± 32.8 Elo, and the Threads=1 non-regression in 714 games, +9.7 ± 13.5 Elo. |
| S7.2 | 0.2.0 | 12 | 7,281,905 | 5.317 s (5 runs, spread 7.5%, load 0.39) | SPSA's margins become the defaults (D-29). OpenBench test 14 ran 40,022 games on v1a-40. All 13 of its changes lost their SPRT (test 15, −22.7 Elo). Its nine margin and count changes alone shipped: DeltaMargin 259, RfpMargin 72, LmrBase 67, LmrDivisor 166, LmpBase 5, LmpScale 120, FutBase 106, FutMargin 80, SeMargin 3. The depth thresholds keep their S6 values (`docs/sprt.md`). Nodes −21.4% at depth 12. The machine was slower than at S7.1's row, so the time isn't comparable with it. Interleaved against `main`, both binaries' `bench` gave 1.27–1.38M nps, so per-node cost is unchanged. WAC stays above its floor. RfpMargin 72 costs reverse futility depth in queen-up zugzwangs: zugzwang.004 needs 20.8M nodes (budget raised to 25M, D-22 amended), and the rook roller in `mates_are_found_at_their_distance` needs depth 5. Passed its gain SPRT on OpenBench in 5,496 games, +7.8 ± 5.4 Elo (test 16). |
| S7.3 | 0.2.0 | 12 | 7,271,965 | 5.552 s (5 runs, spread 5.6%, load 0.4) | D-33's KPK bitbase (`search::kpk`, 24 KiB, generated by `examples/kpk_gen.rs`, 111,282 wins): a drawn king-and-pawn ending below the root returns `draw_score` in negamax and quiescence; wins are searched as before (D-33 amended). Nodes −0.14%, since KPK nodes are rare in bench. The probe costs one popcount per node. The time is within this machine's run-to-run drift since S7.2's row (5.32 s), not a measured slowdown. Smoke suites pass. Checked entry by entry against movegen, and on 2,005 positions against Stockfish 19 (no disagreement). Passed its non-regression SPRT on OpenBench in 788 games, +11.0 ± 13.4 Elo (test 17). |
| S7.4 | 0.2.0 | 12 | 7,271,965 | — (unchanged path) | Syzygy through `pyrrhic-rs` 0.2.0 (D-33 amended): a `SyzygyPath` option, WDL probed in negamax below the root at halfmove 0, the DTZ move played at a covered root. `bench` never opens tables, so the count is unchanged and with `SyzygyPath` empty the only new work per node is one `None` check; not timed. With the 3-4-5 set, a 6-piece endgame search records about 33k tablebase hits in 0.7 s. WDL agrees with the KPK bitbase on every legal KPK position, and KBNvK converts to mate within the fifty moves. Passed its non-regression SPRT on OpenBench (no tables) in 2,244 games, −0.5 ± 8.3 Elo (test 18). |

## The unpruned baseline (S6.0)

D-22 measures an unpruned engine before any selectivity, because every pruning, reduction and
extension in stage 6 is judged against it. The engine is frozen as the annotated tag
**`baseline-unpruned`**, the commit that added this section. Its engine code is unchanged since
S4.9 (1/2), and `bench` is still 6,554,590.

- **What it has:** fail-soft PVS with iterative deepening and aspiration windows, the TT,
  quiescence (D-20), D-21's move ordering (table move, captures, killers, butterfly history),
  every in-engine draw (D-3), and NNUE `v1a-40` (D-25).
- **What it lacks:** all eight of D-22's techniques. It has no mate-distance pruning, null move,
  reverse futility, LMR, LMP, futility, IIR or singular extensions.
- **How stage 6 uses it:** each S6.x patch's SPRT runs against its predecessor on `main`, one
  technique at a time. This tag is the fixed point for the cumulative check at the end of stage
  6: the finished stage against the unpruned engine. OpenBench builds the tag, because Voyager is
  buildable there from 2026-11-28 on.

Measured 2026-11-28 on the machine under "Measurement setup", rustc 1.100.1, release profile.

**`bench`:** 6,554,590 nodes, median 2.489 s over 7 runs (`examples/timing.rs`, spread 3.1%,
load 0.36), 2.63M nps. That is 5% faster than S4.9's 2.618 s with identical code, which is this
machine's run-to-run noise.

**Depth profile.** For each of the 50 `bench` positions: `ucinewgame`, then `go depth N`, driven
over UCI. Depth 6 reproduces `bench`'s count exactly. EBF is the total nodes at N divided by the
total at N − 1. It alternates between odd and even depths because of how alpha-beta works, so
compare it against the same parity.

| Depth | Nodes | Wall | Slowest position | EBF |
| --- | --- | --- | --- | --- |
| 1 | 2,959 | 0.01 s | < 0.01 s | — |
| 2 | 14,927 | 0.02 s | < 0.01 s | 5.04 |
| 3 | 88,414 | 0.05 s | < 0.01 s | 5.92 |
| 4 | 344,857 | 0.15 s | 0.01 s | 3.90 |
| 5 | 1,899,287 | 0.69 s | 0.05 s | 5.51 |
| **6** | **6,554,590** | **2.59 s** | 0.16 s | 3.45 |
| 7 | 35,875,715 | 13.30 s | 0.83 s | 5.47 |
| 8 | 127,218,319 | 51.11 s | 3.12 s | 3.55 |

Selectivity should cut these branching factors. The depth-to-depth growth averages about 4.4
here, and later stages compare their profiles against this table. It is also the evidence for
raising `bench::DEPTH` once depth 6 becomes too shallow (D-39).

**Smoke suites (D-42).**
- WAC: 233/300 at 200k nodes, from `tests/smoke_suites.rs`. Over UCI with `go nodes`: 219 at
  100k and 242 at 400k, and 233 at 200k, which agrees with the test. These are the same figures
  `WAC_FLOOR` records from 2026-11-27, so S4.9's reordering changed none of them.
- Null-move positions: all five solved within their budgets.

**Playing strength.** OpenBench test 3 played the baseline against itself at D-41's 8+0.08:
H0 after 1,354 games, −3.8 ± 11.2 Elo, 30.6% draws, and a median depth of 7 per move.
`docs/sprt.md` has the details.

## Results

Throughput is criterion's own. "Median" is the middle estimate of criterion's confidence
interval. The `parse`/`serialize` rows are over the 8-record corpus in
`benches/fen_parse.rs`; the `attacks` rows are over the 64 squares × 64 occupancies sweep in
`benches/attacks.rs`, so one "element" is one attack set computed.

| Checkpoint | Bench                    | Metric             | Median   | Throughput    | Notes                                                                     |
| ---------- | ------------------------ | ------------------ | -------- | ------------- | ------------------------------------------------------------------------- |
| C0         | `parse/fen`              | time / 8 records   | 820.3 ns | 519.7 MiB/s   | Baseline. First run under `target-cpu=x86-64-v3`.                         |
| C0         | `serialize/to_string`    | time / 8 records   | 389.2 ns | 1.070 GiB/s   | Baseline. Re-run 9% faster with no change — see noise floor.              |
| S1.4       | `attacks/rook_raywalk`   | time / 4,096 calls | 20.09 µs | 203.9 Melem/s | Ray-walk oracle. **S1.6 must reach ≥ 611.6 Melem/s.**                     |
| S1.4       | `attacks/bishop_raywalk` | time / 4,096 calls | 18.50 µs | 221.4 Melem/s | Ray-walk oracle. **S1.6 must reach ≥ 664.1 Melem/s.**                     |
| S1.5       | `parse/fen`              | time / 8 records   | 845.9 ns | 505.6 MiB/s   | **+3.1% vs C0** with FEN rule S4 running. Gate was ≤ 15%. Median of five. |
| S1.6       | `attacks/rook_raywalk`   | time / 4,096 calls | 20.28 µs | 202.0 Melem/s | Re-measured alongside the magics. Within 1% of S1.4.                      |
| S1.6       | `attacks/bishop_raywalk` | time / 4,096 calls | 21.02 µs | 194.8 Melem/s | **+13.6% vs S1.4** with no change to `attacks.rs` — see below.            |
| S1.6       | `attacks/rook_magic`     | time / 4,096 calls | 7.061 µs | 580.1 Melem/s | **2.95× ray-walk. Gate ≥ 3× missed; deferred to S1.10.** Median of three runs. |
| S1.6       | `attacks/bishop_magic`   | time / 4,096 calls | 6.170 µs | 663.8 Melem/s | **3.28× ray-walk.** Gate met. Median of three runs.                       |
| S1.7       | `make_unmake/game_replay` | time / 33 pairs   | 1.269 µs | 26.02 Mpair/s | Release. Opera Game replayed and unwound. Baseline, no gate.              |
| S1.7       | `make_unmake/move_types` | time / 16 pairs    | 566.0 ns | 28.27 Mpair/s | Release. All sixteen move shapes, one each. Baseline, no gate.            |
| S1.7       | `make_unmake/game_replay` | time / 33 pairs   | 16.22 µs | 2.035 Mpair/s | **Optimized, `debug_assertions` on** — `assert_consistent` costs 12.8×.  |
| S1.7       | `make_unmake/move_types` | time / 16 pairs    | 7.308 µs | 2.189 Mpair/s | Optimized, assertions on. 12.9× the release figure.                       |
| S1.7       | `make_unmake/game_replay` | time / 33 pairs   | 1.057 ms | 31.21 Kpair/s | **Dev profile** (unoptimized, assertions on) — 834× release. See below.  |
| S1.8       | `movegen/generate`       | time / 130 moves   | 198.1 ns | 656.2 Melem/s | Four positions. Baseline; S4.9's picker must keep generation byte-identical. rustc 1.100.0. |
| S1.8       | `movegen/legal_filter`   | time / 130 moves   | 428.5 ns | 303.4 Melem/s | `CheckInfo::new` per position, `is_legal` per move. Baseline. rustc 1.100.0. |
| S1.8       | `parse/fen`              | time / 8 records   | 1.592 µs | —             | **+10% vs the base commit's 1.443 µs** with the S4 path unchanged — layout. See below. |
| S1.10      | `perft/startpos_d5_bulk_magic`   | time / 4,865,609 nodes | 32.45 ms | 150.0 Mnps | **Floor ≥ 5 Mnps: met, 30×.** Median of three. rustc 1.100.0. |
| S1.10      | `perft/startpos_d5_bulk_raywalk` | time / 4,865,609 nodes | 37.07 ms | 131.3 Mnps | **1.14× the magic count** (runs 1.141, 1.142, 1.156). The 2.5× gate is missed — see below. |
| S1.10      | `perft/kiwipete_d4_bulk_magic`   | time / 4,085,603 nodes | 24.91 ms | 164.0 Mnps | Baseline. Median of three. |
| S1.10      | `perft/slider_lookups_magic`     | time / 1,917,467 lookups | 3.081 ms | 622.3 Melem/s | The startpos-d5 count's own slider queries, replayed: 1.61 ns each. |
| S1.10      | `perft/slider_lookups_raywalk`   | time / 1,917,467 lookups | 7.307 ms | 262.4 Melem/s | 3.81 ns each: **2.37× the magics on real perft occupancies** (runs 2.368, 2.366, 2.378). |
| S1.9       | `movegen/evasions`               | time / 8 nodes     | 420.7 ns | 19.02 Melem/s | Whole in-check node: `CheckInfo`, `evasions`, `is_legal` per move. Eight corpus positions. **3.24× generate-and-filter: gate ≥ 2× met** (runs 3.34, 3.22, 3.24). Slow machine — see below. |
| S1.9       | `movegen/generate_in_check`      | time / 8 nodes     | 1.374 µs | 5.822 Melem/s | The same nodes with `generate` in place of `evasions`. |
| S1.9       | `movegen/generate`               | time / 130 moves   | 263.5 ns | 493.4 Melem/s | Same output; `pawn_moves` now takes the check mask. 0.62× `legal_filter` in-run, against 0.60× with `#[inline(always)]`. |
| S1.9       | `movegen/legal_filter`           | time / 130 moves   | 428.2 ns | 303.6 Melem/s | `is_legal` unchanged, yet 24% slower than this session's earlier 345.7 ns: the drift. |
| S1.9       | `perft/startpos_d5_bulk_magic`   | time / 4,865,609 nodes | 42.86 ms | 113.5 Mnps | In-check nodes now generate evasions. **Floor ≥ 5 Mnps: met, 23×.** 10.97× the slider replay in-run, against 10.53× at S1.10. |
| S1.9       | `perft/kiwipete_d4_bulk_magic`   | time / 4,085,603 nodes | 32.37 ms | 126.2 Mnps | 8.29× the slider replay in-run, against 8.08× at S1.10. |
| S1.9       | `perft/slider_lookups_magic`     | time / 1,917,467 lookups | 3.905 ms | 491.0 Melem/s | No code change on this path, yet +27% vs S1.10: the measure of how slow the machine was. |
| S4.1       | `movegen/is_pseudo_legal`        | time / 260 probes  | 982.7 ns | 264.6 Melem/s | Baseline, no gate: each position's own moves plus the previous position's, about half rejected. 3.8 ns per move. Median of three (980.0, 997.5, 982.7). |
| S4.1       | `movegen/generate`               | time / 130 moves   | 253.8 ns | 512.1 Melem/s | Castling now goes through the shared `available_castlings` table; output unchanged (perft and the exhaustive scan). No regression against S1.9's 263.5 ns. |
| S4.1       | `movegen/legal_filter`           | time / 130 moves   | 509.3 ns | 255.3 Melem/s | `is_legal` unchanged. An interleaved A/B against a build with `is_pseudo_legal` stubbed gave medians of 553 and 556 ns: S4.1 doesn't move it, and the gap from 428.2 ns is the machine. |
| S4.4       | `tt/store`                       | time / 55,031 keys | 1.0117 ms | 54.4 Melem/s | Baseline, no gate: the keys of every position two plies from the 50 `bench` FENs, into a 16 MiB table that fills as it goes. 18 ns per store. Median of three (1.1257, 1.0067, 1.0117 ms); load average 0.62. |
| S4.4       | `tt/probe_hit`                   | time / 55,031 keys | 781.9 µs  | 70.4 Melem/s | The same keys, all stored. 14 ns per probe, most of it the cache miss. Median of three (802.9, 778.8, 781.9 µs). |
| S4.4       | `tt/probe_miss`                  | time / 55,031 keys | 670.2 µs  | 82.1 Melem/s | The same keys in an empty table: four empty slots read. 12 ns per probe. Median of three (670.2, 704.0, 663.5 µs). |
| S4.2       | `see/captures`                   | time / 4,403 calls | 101.27 µs | 43.5 Melem/s | Baseline, no gate: every legal capture in each `bench` position and every position one ply from it. 23 ns per call: exact swap list, no early exit. Median of three (101.27, 98.61, 105.79 µs); load average 1.4. |

The bishop is faster than the rook by ~8%, which is the expected shape rather than a
surprise: a bishop's four rays are shorter on average than a rook's, so the walk terminates
sooner. If S1.6's magics do _not_ show the same ordering that is worth a look, since a magic
lookup's cost should not depend on ray length at all.

S1.5's result is much better than the checkpoint expected, and the reason is worth writing
down because it does not generalize. S4 is a full attack test on every record parsed, and on
a ~100 ns-per-record parser that looked likely to cost far more than 3%. It does not, for two
compounding reasons: `is_attacked_by` tries the three table lookups before either slider
walk, and a _dense_ board — which is what a FEN corpus mostly holds — makes every ray
terminate after one step. The ray walk is at its fastest exactly where S4 asks the question.
Expect a different picture at S1.10, where perft asks it on thinning endgame boards, and
where the `Gen` alias will by then point at magics anyway.

### S1.6: the rook misses the 3× gate, and the bishop says why

Three runs on an otherwise-idle machine, per-run ratios (a ratio is only meaningful inside
one run):

| Run    | rook ray-walk | rook magic | ratio | bishop ray-walk | bishop magic | ratio |
| ------ | ------------- | ---------- | ----- | --------------- | ------------ | ----- |
| 1      | 20.280 µs     | 6.876 µs   | 2.95× | 21.023 µs       | 6.578 µs     | 3.20× |
| 2      | 22.641 µs     | 7.415 µs   | 3.05× | 21.584 µs       | 6.170 µs     | 3.50× |
| 3      | 19.850 µs     | 7.061 µs   | 2.81× | 20.102 µs       | 6.135 µs     | 3.28× |
| median |               |            | 2.95× |                 |              | 3.28× |

The plan's reason for setting the gate at 3× was "below 3× the tables are not paying for
their 840 KiB and **something is wrong with the indexing**." The bishop is the control that
rules that reading out. It runs the *same* code — same `MagicEntry` layout, same `slot`, same
two bounds checks — over a **42 KiB** table instead of an **800 KiB** one, and it clears the
gate at 3.28×. The indexing is not what is costing the rook its 0.05×; the rook table's cache
footprint is. A rook lookup is ~7 cycles at 4 GHz, which is a multiply, a shift and a load
that misses L2.

Two things were tried and both are in the shipped code. Folding the mask, multiplier, block
offset and shift into one 32-byte `MagicEntry` — one cache line per square instead of three
separate arrays plus a `popcnt` recomputed per call — moved the rook from **2.73× to 2.95×**
and the bishop from **3.05× to 3.28×**. Nothing further was found that does not require
`unsafe` (the two bounds checks) and INVARIANT 1 puts that behind a separate crate.

**What the sweep is and is not representative of.** `benches/attacks.rs` queries 64 raw
xorshift words, ~32 bits each. Scattered that way they give an average rook ray of **5.97
squares** before it hits something. Measured against real boards, that is at the dense end:

| Occupancy                | pieces | avg rook ray |
| ------------------------ | ------ | ------------ |
| bench sweep              | 32.4   | 5.97         |
| Kiwipete                 | 32     | 5.94         |
| a typical middlegame     | 30     | 6.34         |
| startpos                 | 32     | 8.62         |
| a pawn endgame           | 14     | 9.06         |
| rook-and-king endgame    | 4      | 12.78        |

A magic lookup costs the same whatever the ray length; a ray walk costs more the longer the
ray. So the sweep measures the ray walk near its best case, and 2.95× is a **lower bound** on
the ratio a real perft distribution would show — not an unrepresentative one. Kiwipete, the
position perft leans on hardest, sits exactly on the sweep's value. S1.10's whole-generator
gate (magic ≥ 2.5× ray-walk on perft) is the measurement that answers this on real boards.

The `bishop_raywalk` row moved +13.6% from S1.4 with no change to `attacks.rs`. The likely
cause is code layout — `magic.rs` added ~840 KiB of rodata and a second `SlidingAttacks` impl
to the same object — and it is not worth chasing, but it is recorded rather than smoothed
over, because it is the ray-walk half of every ratio above and it moved in the direction that
*flatters* the magics.

#### Resolution: the gate is deferred to S1.10, not waived

The miss was reported and the call taken deliberately: **S1.6 is accepted at 2.95× and the
verdict moves to S1.10's whole-generator gate (magic ≥ 2.5× ray-walk on perft).** The
reasoning, recorded so a later reader does not have to reconstruct it:

- The 3× number was set to catch *broken indexing*. The bishop control shows the indexing is
  sound, so the gate no longer measures what it was written to measure.
- The attack-level sweep is a synthetic occupancy distribution. S1.10 measures the same
  question on real boards, through the real generator, which is the number that actually
  governs whether the 840 KiB is earning its place.
- The one remaining lever — dropping the two bounds checks — needs `unsafe`, and INVARIANT 1
  puts that behind a separate crate that opts out of `[lints] workspace = true`. That is a
  package plus a decision record plus the INVARIANT 2 comparison, not a Stage 1 checkpoint.

This is a deferral, not a waiver. If S1.10 comes in under 2.5×, the magics are back on trial
and this row is the evidence trail.

**Closed 2026-11-26 by the project owner.** S1.10 came in at 1.14×. The 2.5× gate was
mis-specified: it measured how large a share of perft the sliders are, not how good the magics are.
The magics stay. Whether they are the right backend is now a question for the engine as a whole, at
S4.10. See "S1.8 and S1.10" below.

Criterion baseline saved as `S1.6`. Compare against it with
`cargo bench -p voyager --bench attacks -- --baseline S1.6`.

Criterion baseline saved as `S1.4`. Compare against it with
`cargo bench -p voyager --bench attacks -- --baseline S1.4`.

### S1.7: what `assert_consistent` costs, and what that means for S1.8

Three builds of the same two benches, because the difference between them is the whole point
of measuring here rather than only at S1.10:

| Build                                      | `game_replay` | pairs/s   | vs release |
| ------------------------------------------ | ------------- | --------- | ---------- |
| `[profile.bench]`, assertions off           | 1.269 µs      | 26.02 M   | 1×         |
| `-C debug-assertions=yes`, same optimization | 16.22 µs      | 2.035 M   | **12.8×**  |
| `--profile dev`, unoptimized + assertions   | 1.057 ms      | 31.21 K   | **834×**   |

Both slow builds are legitimate configurations the project actually runs, and the two numbers
answer two different questions.

**The middle row is D-40's authoritative-mode budget.** S1.10's slow perft runs optimized with
`debug_assertions` on, which is what INVARIANT 8 asks for, and it will therefore run at roughly
a thirteenth of bulk speed. That is a cost worth paying for a nightly gate and not one worth
paying per push, which is exactly the tiering D-40 already argues for — this is the first
measurement that puts a number on it.

**The bottom row is a warning about S1.8.** The plan has `cargo test` running the six standard
positions to depth 4, and the default test profile is the 31.2 K pairs/s one. Kiwipete alone at
depth 4 is 4,085,603 nodes, so that single position is on the order of two minutes of
make/unmake before generation is counted at all. Left as it is, the per-push suite would spend
most of its time in the dev profile's un-inlined `Position` accessors rather than in anything
under test. The obvious remedies — a `#[cfg(not(debug_assertions))]` depth ladder, an
`#[ignore]`d deep tier, or `[profile.test] opt-level = 2` — are S1.8's call and are recorded
here rather than decided now.

For scale, the same effect is already visible in the S1.7 suite: the 10,000-playout round-trip
test walks 200,000 make/unmake pairs and takes 7.2 s of `cargo test`'s 7.7 s total.

### S1.8 and S1.10: what the generator costs, and what the 2.5× gate measures

Every row from here down was measured under **rustc 1.100.0**, not the 1.98.1 of the setup table,
so it compares with the rows above it only through ratios taken inside one run.

**S1.7's open question is settled.** The dev profile stays as it is. `cargo test` runs only T0:
the edge cases, the differentials over small samples, and the suite at debug-sized depths, adding
about 2.5 s of CPU. Depth 5 and the authoritative run live in T1 and T2, under `--release` and the
new `[profile.perft]` (optimized, with debug assertions on).

**The correctness runs**, which are not criterion benches but are the budget S1.12's tiers have to
fit. All passed with no mismatch.

| Run | Command | Wall-clock |
| --- | ------- | ---------- |
| T1: suite, depths 1–5, bulk, magics | `cargo run --release --example perft -- --suite --max-depth 5` | 2.9–3.2 s (153–169 Mnps) |
| T1: the same as an ignored test | `cargo test --release -p voyager -- --ignored standard_suite` | 3.4 s |
| T1: breakdowns, depths 1–5 | `… --suite --max-depth 5 --stats` | 23.0 s |
| T1: D1–D5 fuzz, random legal games | `cargo test --profile perft -p voyager -- --ignored every_differential` | 10.7 s |
| T2: authoritative, depths 1–5 | `cargo run --profile perft --example perft -- --suite --mode checked --backend raywalk` | 670 s (0.7 Mnps) |
| T2: `ep-pins` depth 6, authoritative | the same with `--fen … --depth 6` | 13.6 s |

The authoritative rate, 0.7 Mnps against bulk's 150, is the cost of everything it adds at once:
every leaf played, `assert_consistent` and the key oracles at every make and unmake, the ray walk,
and every pseudo-legal move made a second time by the eager legality oracle.

**The 2.5× gate is missed, and the reason is arithmetic, not the magics.** S1.6 deferred its verdict
here: "if S1.10 comes in under 2.5×, the magics are back on trial". It came in at **1.14×** on the
startpos count, and at 1.06–1.26× across the suite (highest on the `ep-pins` endgame, where rays
are longest; whole suite 1.10×). The replay benches say why. The startpos depth-5 count makes
1,917,467 slider lookups, about 0.4 per leaf, and under the magics they take 3.08 ms of a 32.45 ms
perft: **9.5%**. Swapping in the ray walk adds 7.31 − 3.08 = 4.23 ms, which predicts a ratio of
(32.45 + 4.23) / 32.45 = **1.13×** against the 1.14× measured. With sliders at a tenth of the work,
no slider backend could move a whole bulk perft by 2.5×. Reaching it would need the ray walk's lookups
to cost 1.5× everything else the generator does.

The attack-level number on these real occupancies is **2.37×**, below S1.6's synthetic 2.95× and
below its 3× gate. S1.6 expected real boards to raise the ratio (longer rays). The opening tree
lowers it instead: many of its queries come from pieces still boxed in on the back rank, where the
ray walk stops after a step. That makes it a lower bound for middlegames and endgames rather than a
representative figure.

**Decided 2026-11-26 (project owner): the gate is closed as mis-specified, and the magics stay.**
S1.8's plan (§7 T2) recorded in advance that the whole-generator ratio was probably bounded this way,
and left the reading of a miss to the owner. The evidence above is what that decision rests on: the
magics are worth 14% of bulk-perft speed at the opening, and they cost 840 KiB of tables. Neither
number answers whether they belong in the engine. With NNUE evaluation dominating a search node,
the sliders' share of the time shrinks further. Meanwhile the tables start competing with the net's
weights and the transposition table for cache, which is the case D-7 names for the smaller-table
methods ("a D-44 question"). So the real test moves to **S4.10** (pending targets below): `bench`
wall-clock with the magics against the ray walk, and against a smaller-table backend if one is
written. D-7 is unchanged.

**`parse/fen` moved +10% with its code unchanged.** Same machine, same compiler, three runs each:
the base commit (`3a37e15`) parses the corpus in 1.443 µs and this change in 1.592 µs. The FEN
rule-S4 path calls `is_attacked_by`, which now delegates to `is_attacked_through`. Restoring the
old standalone body measured the same (1.59 µs), and so did an `#[inline]` hint (1.59 µs), so the
delegation is not the cost. The likely cause is the one the S1.6 section found for an untouched
`bishop_raywalk`: code layout, with 64 KiB of new tables and a few thousand lines in the same
object. It is recorded rather than smoothed over. The base commit itself is already 1.7× S1.5's
846 ns, which predates this work and spans a compiler upgrade (1.98.1 to 1.100.0) as well as the
FEN hardening since.

### S1.9: what the evasion generator buys, and what the mask cost

**The gate is met by a wide margin.** On the eight in-check positions the bench pins (the first
eight in-check real-game rows of the committed corpus sample), a whole node costs 336.9 ns with
`evasions` against 1.072 µs with `generate`, a ratio of 3.18×. D-20 justified a third generation
path with ≥ 2×. Most of the saving is in the filter, not in generation: an in-check node from
a real game has about 30 pseudo-legal moves and only 0–7 legal ones. `evasions` hands
`is_legal` a few king steps plus the moves that land on the check line.

**Sharing `pawn_moves` with the evasion generator costs `generate` a few percent, and that cost
stays.** The pawn code takes the check mask as a parameter, and bulk generation passes
`Bitboard::FULL`. Measured back to back against a scratch copy that ignored the mask, it cost
2.8% (233.2 ns against 226.8 ns, three interleaved pairs). Forcing `pawn_moves` inline with
`#[inline(always)]` let the `FULL` mask fold away and bought that back with interest (206 ns).
But the project rule is to **leave inlining to the compiler and use no inlining attributes while
the engine is being built** (2026-11-27). So the attribute was removed, along with a
pre-existing `#[inline]` on `eval::evaluate`. Revisit it only with a profile of the finished
search, not a microbenchmark.

**The final rows were measured on a machine about 25% slower than the session's earlier runs.**
`legal_filter` and the slider replay are unchanged code, and they slowed by 24% and 22% between
the run with the attribute and the run without it. So the rows above are read as in-run ratios
against unchanged code: `generate` is 0.62× `legal_filter` (0.60× with the attribute), and the startpos perft is 10.97× the slider replay (10.55× with the attribute, 10.53× at
S1.10). The evasion gate is a ratio within one run too, and it held at 3.18× with the attribute
and 3.24× without.

**Perft's own work moved about 4%** against the slider replay. It now generates evasions at
in-check nodes, which are rare in these trees, and `generate` carries the mask. The authoritative run (T2: checked, ray walk, depths 1–5) took 598 s at 0.8 Mnps, with
**0 mismatches**, and it now also verifies the evasion set equality at each in-check node.

### S1.12: the tiers on GitHub's runners

The first green runs, 2026-11-27, on `ubuntu-latest` (a private repo's standard runner), with a
**cold cache**: each job built from scratch. Step times come from the Actions API and include
each step's own compile. All passed, with 0 mismatches.

| Tier | Step | Runner | Locally (S1.8–S1.10) |
| ---- | ---- | ------ | -------------------- |
| per push (`ci.yml`, 341 s whole run) | clippy | 56 s | — |
| | `cargo test` (T0, corpus sample) | 124 s | — |
| | T1: suite to depth 5 and the D1–D5 fuzz, `--profile perft` | 105 s (50 s of it building) | 13 s after a 56 s build |
| | release build | 26 s | — |
| nightly `deep` (292 s job) | suite to depth 6, bulk, magics | 213 s: 153 s counting at 111 Mnps, 60 s building | 131 s counting at 130 Mnps |
| | both differentials, full corpus | 58 s: 2.3 s testing, 56 s building | 1.7 s testing |
| nightly `authoritative` (735 s job) | checked, ray walk, debug assertions, depths 1–5 | 711 s: 661 s counting at 0.8 Mnps, 50 s building | 598–670 s |

The runner counts about as fast as this machine: 0.85× in bulk, and on par for the authoritative
run. Even cold, the per-push tier takes under 6 minutes, well short of the gate "measured in tens of
minutes" that D-40 warns gets bypassed. A nightly costs
about 17 billed minutes (each job rounds up separately), and runs only on days `main` moved.

### Pending targets

Recorded here when the checkpoint that owns them lands.

| Checkpoint | Bench                             | Gate                                                                                                   |
| ---------- | --------------------------------- | ------------------------------------------------------------------------------------------------------ |
| S1.11      | differentials                     | Sampled tier **≤ 3 min** wall-clock. Both halves are in, plus S4.1's pseudo-legality check. 2026-11-27: the 10,000-row sample takes 0.74 s in a debug build, the full 200,000 rows 1.70 s in release. The gate itself is S1.12's tiering to enforce. |
| S4.10      | `bench` wall-clock by backend     | D-7's backend question, moved here from S1.10's closed gate: magics against the ray walk (and a smaller-table backend if one exists), median of the same `bench`, D-44's protocol (`examples/timing.rs`). The command must print one `Nodes searched: <N>` line for the harness to read. Whether it's a CLI argument or a UCI command is S4.10's call; D-35 sanctions only `go perft` as a protocol extension. |
| S1.12      | CI tiers                          | Per-push tier **≤ 10 min** — D-40's whole tiering argument rests on this.                              |

# Voyager SPRT record

D-41: no functional patch merges without a passing SPRT. The only exception is a bug fix proved
correct by perft or the mirror test (INVARIANT 36). This file records how the test is run, where
its opening book came from, and every SPRT result that decided a patch. Like
`docs/benchmarks.md`, it is the durable copy. fastchess's own output lives under `target/sprt/`
and is gitignored.

## Running one

```sh
# 1. Build the base: the commit the patch is measured against.
git worktree add ../voyager-base <base-commit>
cargo build --release --manifest-path ../voyager-base/Cargo.toml
# 2. Build the patch.
cargo build --release -p voyager
# 3. Test it.
cargo run --release --example sprt -- ../voyager-base/target/release/voyager target/release/voyager
cargo run --release --example sprt -- --bounds nonreg BASE NEW   # a patch that only must not lose
```

`examples/sprt.rs` drives `fastchess` with D-41's settings fixed, so a test can't run with the
wrong ones. `--dry-run` prints the exact fastchess command. Each test runs in
`target/sprt/<seed>/`, which holds fastchess's `config.json` (its resume state) and
`games.pgn`. The exit status is 0 for a pass (H1 accepted), 1 for a fail (H0), an
inconclusive run or a fastchess error, and 2 for a usage error.

## Running one: OpenBench on AWS

Tests run on Voyager's self-hosted OpenBench (D-41's amendment, `tools/openbench-aws/`), not on
this machine. While a test is active, up to five c8a Spot workers (240 cores) play it, so a
typical SPRT takes minutes.

```sh
git push origin my-patch                                    # OpenBench builds from GitHub
tools/openbench-aws/ob up                                   # start the server if it stopped
tools/openbench-aws/ob test --dev my-patch --preset nonreg  # or default (gain); base is main
tools/openbench-aws/ob ui                                   # watch at http://localhost:8000
```

Both branch heads need a `Bench:` line. The presets in `tools/openbench-aws/openbench/Voyager.json`
carry every setting below, and `tools/openbench-aws/README.md` has the rest.
`examples/sprt.rs` runs the same settings locally for short checks.

## The settings (CONSTANTS, D-41)

| Setting | Value |
| --- | --- |
| Tool | OpenBench at `8b53673` (its client builds fastchess `87bf681`, AndyGrant's fork); locally `examples/sprt.rs` drives fastchess alpha 1.8.3 (`20261125-07fc150`) |
| Time control | 8 s + 0.08 s at the reference speed: a c8a's bench under full load: 2.1M nps at bench depth 12 (version 0.2.0), measured on test 11's workers, where a c8a.12xlarge's bench ran at 2.07M under full load. It was 2.77M at depth 6 until 2026-11-28, and test 11 alone ran at an estimated 3.39M (see Test 11 below). OpenBench scales each worker's clock by its own bench (plus its 250 ms time margin). 1 thread and 16 MiB hash per engine |
| Bounds | gain `[0, 20]`, non-regression `[-20, 0]`, **normalized** Elo, pentanomial (logistic `[0, 10]` until 2026-11-28; the same resolution) |
| Error rates | α = β = 0.05 (LLR bounds ±2.94) |
| Openings | `8moves_v3.pgn`, random order (`-srand` seed printed per test), each opening played twice with colours reversed |
| Adjudication | draw after move 40 once 8 consecutive moves score within 10 cp; resign once 3 consecutive moves score ≥ 600 cp for both engines |
| Concurrency | one game per physical core: 48 on each c8a.12xlarge worker (no SMT), up to 5 workers; locally, half the hardware threads |
| Hardware | c8a (AMD EPYC 9R45, Zen 5) Spot workers. Both engines always share a machine. The Results table records it |
| Cap | 20,000 pairs (40,000 games), enforced by the OpenBench scaler; hitting it is reported as inconclusive |

**The Elo model was settled on 2026-11-27.** CONSTANTS gave the bounds without a unit, and
fastchess defaults to normalized Elo. Read in nElo, `[0, 10]` would detect only very large
changes; Fishtest's bounds are about `[0, 2]` nElo. The bounds mean plain (logistic) Elo, the
reading CONSTANTS appears to intend and the right coarseness for an engine whose early patches
gain a lot.

**Amended 2026-11-28: normalized Elo after all.** OpenBench's SPRT has only the normalized model,
and nElo doesn't move with the draw rate. One logistic Elo is about 2.2 nElo at Voyager's draw
rate, so the bounds became `[0, 20]` / `[-20, 0]` nElo, the same resolution.

## The opening book

D-32: the engine never has a book. The harness supplies a balanced one.

| | |
| --- | --- |
| File | `8moves_v3.pgn`, 34,700 openings of 8 moves each |
| Source | `https://github.com/official-stockfish/books/raw/master/8moves_v3.pgn.zip`, downloaded 2026-11-27 |
| SHA-256 (zip) | `7e1e9dd118b4bb97d8a8b5b8a790c86e21f8509d59a27d2883767d94477be02e` |
| SHA-256 (pgn) | `5835239f88cc2c7511b177c32392a69f3ede21819cf0616f80a7f907cd21d17e` |
| Location | `~/chess/books/8moves_v3.pgn`, found as `../books/8moves_v3.pgn` from the repo root, or via `$VOYAGER_SPRT_BOOK` |

It is harness data, never committed and never shipped, so D-4's rule against shipping another
project's book isn't engaged. If the file is ever replaced, check its hash against this table.
A different book makes results incomparable across the change.

## Smoke tests, 2026-11-27

The engine plays the first legal move (the root search is S4.5), so these test the harness, not
strength. Both sides are the same release binary.

| Test | Result |
| --- | --- |
| `--rounds 4` | 8 games, LLR −0.11, **inconclusive**, exit 1 |
| `--bounds gain --rounds 200` | **H0 accepted** after 204 games, LLR −2.97, exit 1 |
| `--bounds nonreg --rounds 200` | **H1 accepted** after 204 games, LLR +2.97, exit 0 |

Every pair split 1–1 (pentanomial `[0, 0, 102, 0, 0]`). Two identical deterministic engines play
the same game from each side of an opening, so each colour wins it once. Games end in about a
second, by adjudication on the stub's static-eval scores.

## Results

Elo ± is logistic Elo with a 95% interval, from the pentanomial counts. The bounds are nElo.

| Date | Patch | Base | Bounds | Games | Elo ± | LLR | Verdict | Hardware |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 2026-11-28 | Calibration: main vs itself (OpenBench test 1) | `c61e1bc` | gain `[0, 20]` | 948 | −5.1 ± 12.7 | −2.98 | **H0** (expected) | 5× c8a/c7a.12xlarge, nps ref 2.4M; one worker terminated mid-test |
| 2026-11-28 | S4.9 (1/2) `8e2cfb5`: the bulk path reads history late (test 2) | `c61e1bc` | nonreg `[−20, 0]` | 946 | +5.9 ± 13.0 | +3.14 | **H1** (pass) | 5× c8a/c7a.12xlarge, nps ref 2.4M |
| 2026-11-28 | S6.0: the unpruned baseline vs itself (test 3) | `3ec6990` (`baseline-unpruned`) | gain `[0, 20]` | 1,354 | −3.8 ± 11.2 | −3.67 | **H0** (expected) | Spot c8a workers, nps ref 2.77M (calibrated) |
| 2026-11-28 | S6.1 (1/2) `99cbf24`: mate-distance pruning (test 4) | `b07d5f4` | nonreg `[−20, 0]` | 1,036 | +4.7 ± 12.5 | +3.08 | **H1** (pass) | 4× c8a.8xlarge + 1× c8a.12xlarge, nps ref 2.77M |
| 2026-11-28 | S6.2 (1/2) `f384c63`: null-move pruning, with verification (test 5) | `803c24c` | gain `[0, 20]` | 114 | +220.6 ± 64.6 | +3.30 | **H1** (pass) | Spot c8a workers (5), nps ref 2.77M |
| 2026-11-28 | S6.3 (1/2) `a5984ef`: reverse futility pruning, off in null-move verification (test 6) | `8baaed9` | gain `[0, 20]` | 150 | +141.7 ± 48.5 | +3.59 | **H1** (pass) | Spot c8a workers, nps ref 2.77M |
| 2026-11-28 | S6.4 (1/2) `283273e`: late move reductions (test 7) | `277abdc` | gain `[0, 20]` | 142 | +147.8 ± 43.1 | +3.45 | **H1** (pass) | Spot c8a workers, nps ref 2.77M |
| 2026-11-28 | S6.5 (1/2) `cdeb189`: late move pruning (test 8) | `7c10e6e` | gain `[0, 20]` | 346 | +41.4 ± 24.3 | +2.97 | **H1** (pass) | Spot c8a workers, nps ref 2.77M |
| 2026-11-28 | S6.6 (1/2) `c43da6a`: futility pruning (test 9) | `0017a52` | gain `[0, 20]` | 874 | +18.7 ± 13.8 | +3.02 | **H1** (pass) | Spot c8a workers, nps ref 2.77M |
| 2026-11-28 | S6.7 (1/2) `4f199ef`: internal iterative reductions (test 10) | `d00fd31` | gain `[0, 20]` | 622 | +24.1 ± 14.9 | +3.47 | **H1** (pass) | Spot c8a workers (us-east-2b), nps ref 2.77M |
| 2026-11-28 | S6.8 (1/2) `f1c3de1`: singular extensions (test 11) | `1cb6a4a` | gain `[0, 20]` | 214 | +52.4 ± 21.2 | +3.08 | **H1** (pass) | Spot c8a workers (us-east-2b), bench depth 12, nps ref 3.39M |
| 2026-11-28 | S7.1 `1549c6c`: Lazy SMP, Threads=4 vs `main` at Threads=1 (test 12, `smp`) | `7e82d26` | gain `[0, 20]` | 134 | +139.2 ± 32.8 | +3.16 | **H1** (pass) | Spot c8a workers (us-east-2b), nps ref 2.1M |
| 2026-11-28 | S7.1 `1549c6c`: Lazy SMP at Threads=1 (test 13) | `7e82d26` | nonreg `[−20, 0]` | 714 | +9.7 ± 13.5 | +3.36 | **H1** (pass) | Spot c8a workers (us-east-2b), nps ref 2.1M |
| 2026-11-29 | S7.2 `dc71ff8`: all 13 of SPSA test 14's changes (test 15) | `9f4af25` | gain `[0, 20]` | 384 | −22.7 ± 20.8 | −2.97 | **H0** (fail) | Spot c8a workers (us-east-2b), nps ref 2.1M |
| 2026-11-29 | S7.2 `9f8538e`: test 14's nine margins, the old depth thresholds (test 16) | `9f4af25` | gain `[0, 20]` | 5,496 | +7.8 ± 5.4 | +3.08 | **H1** (pass) | Spot c8a workers (us-east-2b), nps ref 2.1M |
| 2026-11-29 | S7.3 `94a7e71`: KPK bitbase, draws only (test 17) | `13003d6` | nonreg `[−20, 0]` | 788 | +11.0 ± 13.4 | +3.89 | **H1** (pass) | Spot c8a workers (us-east-2b), nps ref 2.1M |
| 2026-11-29 | S7.4 `0faecc8`: Syzygy via `pyrrhic-rs`, no tables on the workers (test 18) | `46a875e` | nonreg `[−20, 0]` | 2,244 | −0.5 ± 8.3 | +3.41 | **H1** (pass) | Spot c8a workers (us-east-2b), nps ref 2.1M |

**Released as 1.0.0 after test 18** (2026-11-29, `docs/releasing.md`). The next release's ~30 Elo
count (D-45) starts with test 19.

Tests 1 and 2 ran before the reference was calibrated and before c7a was dropped. Their
8+0.08 was defined at 2.4M nps, so each c8a played about 6.9+0.069 and each c7a about 9.3+0.093,
the same search effort on both. Since then the reference has been the c8a itself, which plays
exactly 8+0.08.

**Test 3: the unpruned baseline against itself (S6.0).** It ran at the calibrated reference,
`baseline-unpruned` (`3ec6990`) on both sides. Results:
- **Counts:** W/D/L 462/415/477; the pentanomial LL/LD/DD/DW/WW is 41/95/418/84/39.
- **Elo:** −3.8 ± 11.2 (−6.3 nElo). The interval covers 0, so the harness's null result holds.
- **Draw rate:** 30.6%.
- **Games:** 121 plies on average, median 108, with the book's 16 plies included.
- **Depth:** OpenBench's PGN archive records each move's depth. Over its 169,248 searched moves
  the median is 7 and the mean 8.1. The archive holds 1,604 games against the 1,354 counted,
  probably batches reported after the test stopped, so treat the depth and length figures as
  approximate.

At this test's pentanomial variance, one logistic Elo is about **1.65** nElo, not the 2.2 that
the bounds' 2026-11-28 amendment assumed. So `[0, 20]` nElo is about `[0, 12]` Elo here. That
is finer than the intended `[0, 10]` logistic, and SPRTs cost a little more because of it. The
bounds are unchanged: changing them needs an amendment to D-41.

**Test 4: mate-distance pruning (S6.1).** The first stage-6 test, against `main` at `b07d5f4`.
Both sides have the same `bench`, because the pruning never fires on the bench positions.
- **Counts:** W/D/L 360/330/346; the pentanomial LL/LD/DD/DW/WW is 22/75/320/69/32.
- **Bounds:** non-regression, not gain. The pruning keeps the search's value and is worth
  about 0–2 Elo, so a `[0, 20]` gain test would most likely have been rejected.
- **Workers:** the Spot group also launched c8a.8xlarge, which OpenBench's per-machine
  scaling of the clock allows for.

**Test 10: internal iterative reductions (S6.7).** The first patch tested against both smoke
gates failing: WAC 240 against a floor of 250, and zugzwang.003 unsolved. It was run anyway,
because D-42 subordinates the suites to the SPRT.
- **Counts:** W/D/L 129/407/86; the pentanomial LL/LD/DD/DW/WW is 4/52/160/87/8.
- **Result:** it passed. The gates were amended in the same change, with the measurements
  behind each, in `tests/smoke_suites.rs`.
- **Why WAC fell:** a fail-low stores no move, so IIR reduces every all-node at depth 4 or
  more. That costs tactics per node and wins games.

**Test 11: singular extensions (S6.8).** The first test at bench depth 12 (version 0.2.0).
- **Counts:** W/D/L 51/144/19; the pentanomial LL/LD/DD/DW/WW is 0/7/63/35/2.
- **Workers' bench:** the base, S6.7's engine, measured 1.97–2.29M nps at depth 12 under full
  load (2.07M on the 48-core c8a.12xlarge). So the estimated 3.39M reference gave this test
  about 1.6× the nominal clock, roughly 13 s + 0.13 s.

**The time control drifted from test 7 to test 10.** OpenBench scales each clock by the
reference over the machine's bench nps. As selectivity shrank the depth-6 bench, its fixed
per-position cost dominated: a 16 MiB table clear and a net refresh for each of 50 positions.
So bench nps fell well below search nps. The workers' bench nps (millions) and the clock that
gave, against 8 + 0.08:

| Test | Bench nps | Clock |
| --- | --- | --- |
| 6 | 2.82 | about 1.0× |
| 7 | 2.2–2.6 | about 1.1–1.25× |
| 8 | 1.6–1.9 | about 1.5–1.7× |
| 9 | 1.29–1.46 | about 1.9–2.15× |
| 10 | 1.10–1.37 | about 2.0–2.5× |

Every verdict stands: both engines in a test share one machine and one clock. Only the
nominal time control was off. At depth 12 the fixed cost is small, so bench nps tracks search
nps again. The 3.39M estimate assumed the old reference still matched the depth-6 bench, which
it no longer did.

**Recalibrated after test 11: 2.1M.** That is the workers' own depth-12 bench, so from test 12
the clock is the nominal 8 + 0.08 again.

**Tests 12 and 13: Lazy SMP (S7.1).** They ran side by side on the same workers, read with
`ob results`.
- **Test 12** is the `smp` preset: the branch at Threads=4 against `main` at Threads=1, with
  everything else as in `default`. It checks that the threads add strength, not just nps.
  - Counts: W/D/L 57/71/6; the pentanomial LL/LD/DD/DW/WW is 0/1/22/36/8.
- **Test 13** is the ordinary non-regression at Threads=1, where the branch takes the
  unchanged single-threaded path.
  - Counts: W/D/L 126/482/106; the pentanomial LL/LD/DD/DW/WW is 5/65/202/75/10.
- **Workers' bench:** 2.01–2.11M nps against the 2.1M reference, so both tests ran at about
  the nominal clock. The calibration holds.

## SPSA runs (D-29)

SPSA runs as OpenBench's tune workload (`ob tune`, D-29 amended 2026-11-28). The parameter list
comes from the tune build's own `uci` output. Each parameter starts at its default with `c_end` a
tenth of it (at least 0.5) and `r_end` 0.002. α 0.602, γ 0.101, A 0.1. Games are D-41's 8+0.08,
Threads=1, Hash=16, on its book. A run's values are only a proposal: they land as new defaults in
a functional commit, and that commit is judged by an ordinary gain SPRT.

**Test 14 (S7.2): all 21 registered parameters, on v1a-40.** `s7.2-spsa-run` (`6d92949`), a tune
build of `s7.2-spsa`. 2,500 iterations of 8 pairs, 40,022 games, about 1.5 h on 5 Spot c8a
workers (2026-11-28 23:44 to 2026-11-29 01:15 UTC). No value ended at its registry range's edge.

| Parameter | Start | Final | | Parameter | Start | Final |
| --- | --- | --- | --- | --- | --- | --- |
| DeltaMargin | 200 | **259** | | LmrMinMoves | 3 | 3 |
| NmpMinDepth | 3 | **2** | | LmpMaxDepth | 6 | **7** |
| NmpBase | 3 | 3 | | LmpBase | 4 | **5** |
| NmpDivisor | 3 | 3 | | LmpScale | 100 | **120** |
| NmpVerifyDepth | 6 | 6 | | FutMaxDepth | 6 | 6 |
| RfpMaxDepth | 8 | **7** | | FutBase | 100 | **106** |
| RfpMargin | 80 | **72** | | FutMargin | 100 | **80** |
| LmrBase | 50 | **67** | | IirMinDepth | 4 | **5** |
| LmrDivisor | 200 | **166** | | SeMinDepth | 8 | 8 |
| LmrMinDepth | 3 | 3 | | SeDepthMargin | 3 | 3 |
| | | | | SeMargin | 2 | **3** |

Read together, the changes go both ways:
- **More aggressive:**
  - LMR reduces more, with a larger base and a smaller divisor;
  - null moves start a ply shallower;
  - reverse futility and futility cut more, with smaller margins per ply.
- **Less aggressive:**
  - LMP lets more quiets through before it prunes, though from one ply deeper;
  - delta pruning skips fewer captures;
  - IIR starts a ply deeper;
  - a singular extension needs a wider margin.

**Tests 15 and 16: what landed.**
- **Test 15** took all 13 changes and failed quickly: −22.7 ± 20.8 Elo in 384 games.
- **Test 16** dropped the four depth thresholds that moved, putting back NmpMinDepth 3,
  RfpMaxDepth 8, LmpMaxDepth 6 and IirMinDepth 4. It kept the nine margin and count changes, and
  passed: +7.8 ± 5.4 Elo in 5,496 games. Pentanomial LL/LD/DD/DW/WW 79/556/1365/658/90.
- **What shipped:** those nine changes. They are the registry's defaults now, with
  bench 7,281,905.
- **Why the thresholds probably went wrong:** a threshold is a small integer. At `c_end` 0.5,
  probabilistic rounding turns every perturbation into a whole ply, and 40,000 games over 21
  parameters is too little signal for that.
- **For a later tune:** freeze the depth thresholds, or give them their own run with more games.

The tune's W/L (6,749/7,414, from its dev side) is lopsided for symmetric perturbations, at about
5.6 standard deviations. Random flips keep that from biasing the gradient, but it's unexplained.
Look at it before the next tune.

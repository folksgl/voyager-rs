# Voyager SPRT record

D-41: no functional patch merges without a passing SPRT. The only exception is a bug fix proved
correct by perft or the mirror test (INVARIANT 36). This file records how a test is run, its
settings and opening book, and every result that decided a patch.

## Running one

Tests run on Voyager's self-hosted OpenBench (`tools/openbench-aws/`, D-41 amended), never on a
development machine. While a test is active, up to 288 cores of c8a and m8a Spot workers play it, so
a typical SPRT takes minutes.

```sh
git push origin my-patch                                    # OpenBench builds from GitHub
tools/openbench-aws/ob up                                   # start the server if it stopped
tools/openbench-aws/ob test --dev my-patch --preset nonreg  # or default (gain), ltc, ltc-nonreg; base is main
tools/openbench-aws/ob ui                                   # watch at http://localhost:8000
tools/openbench-aws/ob results                              # read finished tests and tunes
```

Both branch heads need a `Bench:` line. The presets in `tools/openbench-aws/openbench/Voyager.json`
carry every setting below (`smp` plays the branch at Threads=4 against `main` at Threads=1), and
`tools/openbench-aws/README.md` has the rest. Use `default` (gain) for a patch meant to gain and
`nonreg` for one that must only not lose, such as a refactor that moves `bench` or a feature
invisible at these settings. Time-management and extension patches also run `ltc` (or
`ltc-nonreg`) after passing at STC. `smp-ltc` plays both sides at Threads=4, for patches to
the parallel search. `cyclic` plays a repeating 40 moves in 20 s (at the reference speed), for
time-management changes that only a `movestogo` exercises, such as CCRL 40/15 and CEGT 40/20
send.

`examples/sprt.rs` drives `fastchess` locally with the same settings fixed (`--dry-run` prints
the command). It is for checking the harness only.

## The settings (CONSTANTS, D-41)

| Setting | Value |
| --- | --- |
| Tool | OpenBench at `8b53673` (its client builds fastchess `87bf681`, AndyGrant's fork) |
| Time control | STC: 8 s + 0.08 s at the reference speed, 2.1M nps: a c8a.12xlarge's depth-12 `bench` under full load. OpenBench scales each worker's clock by its own bench, plus its 250 ms margin. 1 thread and 16 MiB hash per engine. LTC (`ltc`, `ltc-nonreg`): 40 s + 0.4 s, 64 MiB hash. `smp-ltc`: LTC with both engines at 4 threads and 256 MiB |
| Bounds | gain `[0, 10]`, non-regression `[-10, 0]`, **normalized** Elo, pentanomial (`[0, 20]` / `[-20, 0]` until 2026-11-29; D-41's 2026-11-29 amendment). At Voyager's draw rates one logistic Elo is 1.65–2.2 nElo, so `[0, 10]` is about `[0, 5–6]` Elo |
| Error rates | α = β = 0.05 (LLR bounds ±2.94) |
| Openings | `8moves_v3.pgn`, random order, each opening played twice with colours reversed |
| Adjudication | draw after move 40 once 8 consecutive moves score within 10 cp; resign once 3 consecutive moves score ≥ 600 cp for both engines |
| Concurrency | one game per physical core (no SMT), up to 288 cores: 32 or 64 a worker since 2026-12-03, 48 on each c8a.12xlarge before |
| Hardware | c8a (AMD EPYC 9R45, Zen 5) Spot workers. Both engines always share a machine |
| Cap | 100,000 pairs (200,000 games), enforced by the OpenBench scaler from `openbench/scaler.json`; hitting it is reported as inconclusive (20,000 pairs until 2026-11-29) |
| Spend | the scaler holds the workers at 0 past $X in a month or $X since November 2026, pricing fleet time at $0.012/vCPU-h (`openbench/scaler.json`; the $X budget, `docs/roadmap.md` § 6). `ob status` shows its estimate |

**Keep the reference calibrated.** After each test, compare the workers' bench nps (OpenBench's
machine `base_mnps`) with the 2.1M reference. A change to `bench` that moves its per-position
fixed cost (the depth, the table clear, the net refresh) moves bench nps away from search nps
and silently stretches or shrinks every clock. Verdicts survive such drift, because both engines
share one machine and one clock, but the nominal time control doesn't.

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

## Results

Elo ± is logistic Elo with a 95% interval, from the pentanomial counts. The bounds are nElo.
Tests 1 and 3 are harness calibrations (an engine against itself, expected H0). Test 12 measures
4 threads against 1. OpenBench's test pages have the full counts.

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
count (D-45) starts with the first patch test after it. OpenBench tests 19–28 were the
performance profile's fixed-games gauntlet against Stash. They tested no patch, so they are
recorded in `perf-profile/elo/`, not here.

| Date | Patch | Base | Bounds | Games | Elo ± | LLR | Verdict | Hardware |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 2026-11-30 | Calibration: main vs itself at the new bounds (test 29) | `e96135a` | gain `[0, 10]` | 3,786 | −2.5 ± 6.2 | −2.95 | **H0** (expected) | 6× c8a Spot (us-east-2b), nps ref 2.1M; resolved in about 10 min |
| 2026-11-30 | S1.1 (1/2) `42e0e5e`: the soft time limit below the hard one (test 30) | `e96135a` | gain `[0, 10]` | 1,452 | +17.2 ± 10.0 | +3.10 | **H1** (pass) | 6× c8a Spot, nps ref 2.1M |
| 2026-11-30 | S1.1 at LTC, 40+0.4, Hash 64 (test 34) | `b52440b` | gain `[0, 10]` | 1,552 | +13.0 ± 8.0 | +2.98 | **H1** (pass) | 6× c8a Spot, nps ref 2.1M |
| 2026-11-30 | S1.5 `07fbcd9`: `movestogo` at face value plus 2, cyclic 40/20 (test 35) | `42e0e5e` (S1.1) | gain `[0, 10]` | 948 | −16.9 ± 11.3 | −2.95 | **H0** (fail; dropped) | 6× c8a Spot, nps ref 2.1M |
| 2026-11-30 | Calibration at LTC, 40+0.4, Hash 64: main vs itself (test 31) | `e96135a` | gain `[0, 10]` | 6,670 | −0.2 ± 3.8 | −3.01 | **H0** (expected) | 6× c8a Spot, nps ref 2.1M; about 3.5 h while sharing the fleet with up to seven tests |
| 2026-11-30 | S1.2 (1/2) `04ab5a3`: best-move stability scales the soft limit (test 32) | `42e0e5e` (S1.1) | gain `[0, 10]` | 5,010 | +6.9 ± 5.3 | +3.19 | **H1** (pass) | 6× c8a Spot, nps ref 2.1M |
| 2026-11-30 | S1.3 (1/2) `0eae299`: the best move's node share scales the soft limit (test 33) | `04ab5a3` (S1.2) | gain `[0, 10]` | 5,966 | +6.0 ± 4.8 | +3.01 | **H1** (pass) | 6× c8a Spot, nps ref 2.1M |
| 2026-11-30 | S1.2 at LTC (test 36) | `42e0e5e` (S1.1) | gain `[0, 10]` | 7,778 | +4.4 ± 3.5 | +2.97 | **H1** (pass) | 6× c8a Spot, nps ref 2.1M |
| 2026-11-30 | S2a `f5f8795`: improving flag in reverse futility (test 37) | `88e8ea8` | gain `[0, 10]` | 16,940 | +1.6 ± 2.9 | −3.09 | **H0** (fail) | 6× c8a Spot, nps ref 2.1M |
| 2026-11-30 | S1.3 at LTC (test 38) | `04ab5a3` (S1.2) | gain `[0, 10]` | 2,238 | +9.9 ± 6.7 | +3.03 | **H1** (pass) | 6× c8a Spot, nps ref 2.1M |
| 2026-11-30 | S2b `0faf44b`: late move pruning at two thirds when not improving, on S2a (test 39) | `f5f8795` (S2a) | gain `[0, 10]` | 2,560 | +10.5 ± 7.3 | +3.00 | **H1** (pass) | 6× c8a Spot, nps ref 2.1M |
| 2026-11-30 | S3 (1/2) `440ddef`: continuation history at one and two plies (test 40) | `88e8ea8` | gain `[0, 10]` | 1,154 | +21.1 ± 11.3 | +3.08 | **H1** (pass) | 6× c8a Spot, nps ref 2.1M |
| 2026-11-30 | S4 (1/2) `ed7ee56`: pawn correction history (test 41) | `88e8ea8` | gain `[0, 10]` | 1,792 | +14.7 ± 9.5 | +2.95 | **H1** (pass) | 6× c8a Spot, nps ref 2.1M |
| 2026-11-30 | S4 at LTC, **invalid** (test 42): the base had S1.1 and the branch didn't | `2a98262` | gain `[0, 10]` | 3,918 | +6.8 ± 5.2 | +2.99 | H1, void | 6× c8a Spot, nps ref 2.1M |
| 2026-11-30 | S3 at LTC, **invalid** (test 43): the base had S1.1 and the branch didn't | `2a98262` | gain `[0, 10]` | 14,030 | +1.1 ± 2.7 | −3.01 | H0, void | 6× c8a Spot, nps ref 2.1M |
| 2026-11-30 | S2b at LTC, on S2a (test 44) | `f5f8795` (S2a) | gain `[0, 10]` | 1,432 | +14.3 ± 8.4 | +3.05 | **H1** (pass) | 6× c8a Spot, nps ref 2.1M |
| 2026-11-30 | S2 `4a60c44`: the improving flag in late move pruning alone (test 46) | `2a98262` | gain `[0, 10]` | 6,540 | −0.3 ± 4.7 | −2.97 | **H0** (fail) | 6× c8a Spot, nps ref 2.1M |
| 2026-11-30 | S4 rebased onto S1.1 (`73280ea`), at LTC (test 47) | `2a98262` (pinned) | gain `[0, 10]` | 796 | +24.9 ± 11.7 | +2.99 | **H1** (pass) | c8a Spot, 4–6 workers; Spot capacity in us-east-2b ran short for most of the day |
| 2026-11-30 | S3 rebased onto S1.1 (`6d01bc8`), at LTC (test 48) | `2a98262` (pinned) | gain `[0, 10]` | 1,110 | +16.9 ± 8.7 | +3.19 | **H1** (pass) | c8a Spot, 4–6 workers |
| 2026-11-30 | S5 (1/2) `4175e04`: capture history orders the tactical moves (test 49) | `f97fe40` (pinned) | gain `[0, 10]` | 4,166 | −2.2 ± 5.8 | −3.08 | **H0** (fail) | c8a Spot, 2–6 workers; Spot capacity short again |
| 2026-11-30 | S6a (1/2) `cdd49af`: multicut, a singular search above beta cuts the node (test 50) | `f97fe40` (pinned) | gain `[0, 10]` | 18,046 | +4.0 ± 2.8 | +3.20 | **H1** (pass) | c8a Spot, 2–6 workers |
| 2026-11-30 | S7a (1/2) `203e793`: late move reductions read quiet history (test 51) | `f97fe40` (pinned) | gain `[0, 10]` | 6,544 | −0.3 ± 4.7 | −3.02 | **H0** (fail) | c8a Spot, 2–6 workers |
| 2026-11-30 | S6b (1/2) `503a82d`: double extensions, on S6a (test 53) | `cdd49af` (S6a) | gain `[0, 10]` | 16,536 | +4.1 ± 3.0 | +3.19 | **H1** (pass) | c8a Spot, 2–6 workers |
| 2026-11-30 | S5q (1/2) `f3ee361`: S5, and quiescence orders its captures by capture history too (test 54) | `f97fe40` (pinned) | gain `[0, 10]` | 1,592 | −9.6 ± 9.1 | −3.03 | **H0** (fail; S5 dropped) | c8a Spot, 2–6 workers |
| 2026-11-30 | S7a2 (1/2) `569957b`: S7a, with reductions in 1/1,024 ply (test 55) | `f97fe40` (pinned) | gain `[0, 10]` | 6,458 | −0.4 ± 4.7 | −3.09 | **H0** (fail; S7a parked) | c8a Spot, 2–6 workers |
| 2026-11-30 | S6a at LTC, 40+0.4, Hash 64 (test 52) | `f97fe40` (pinned) | gain `[0, 10]` | 10,944 | +3.8 ± 3.0 | +2.95 | **H1** (pass) | c8a Spot, 2–6 workers |
| 2026-11-30 | S6b at LTC, on S6a (test 56) | `cdd49af` (S6a) | gain `[0, 10]` | 2,538 | +8.9 ± 6.3 | +2.96 | **H1** (pass) | c8a Spot, 2–6 workers |
| 2026-11-30 | S6c (1/2) `93a2ecd`: negative extensions, on S6b (test 57) | `503a82d` (S6b) | gain `[0, 10]` | 15,110 | +1.4 ± 3.0 | −3.11 | **H0** (fail; dropped) | c8a Spot, 2–6 workers |
| 2026-11-30 | S6d (1/2) `614a62a`: singular extensions from depth 6, on S6b (test 58) | `503a82d` (S6b) | gain `[0, 10]` | 2,750 | +10.0 ± 7.1 | +3.01 | **H1** (pass) | c8a Spot, 2–6 workers |
| 2026-12-01 | S6d at LTC, on S6b (test 59) | `503a82d` (S6b) | gain `[0, 10]` | 16,198 | +3.3 ± 2.5 | +3.01 | **H1** (pass) | c8a Spot, 2–6 workers |
| 2026-12-02 | N1 `8c8e3e2`: net v1a-30 (superbatch 30 of `v1a`'s 40) replaces v1a-40 (test 60) | `2376ac1` (pinned) | gain `[0, 10]` | 4,850 | +7.0 ± 5.5 | +2.96 | **H1** (pass) | 6× c8a Spot; queued about 8 h for Spot capacity in us-east-2b |
| 2026-12-02 | N1 `7e3add6`: net v1b-20 (20 superbatches, the cosine completed) replaces v1a-40 (test 61) | `2376ac1` (pinned) | gain `[0, 10]` | 1,402 | −13.6 ± 11.1 | −3.16 | **H0** (fail; dropped) | 6× c8a Spot, shared with tests 62–63 |
| 2026-12-02 | N1 `88a907e`: net v1c-20 (20 superbatches, WDL to 0.5) replaces v1a-40 (test 62) | `2376ac1` (pinned) | gain `[0, 10]` | 672 | −34.8 ± 16.6 | −3.23 | **H0** (fail; dropped) | 6× c8a Spot, shared with tests 61, 63 |
| 2026-12-02 | N1 `20f78b6`: net v1a-20 (superbatch 20 of `v1a`'s 40) replaces v1a-40 (test 63) | `2376ac1` (pinned) | gain `[0, 10]` | 3,504 | −3.3 ± 7.0 | −3.02 | **H0** (fail; dropped) | 6× c8a Spot, shared with tests 61–62 |
| 2026-12-02 | N1 at LTC, 40+0.4, Hash 64: net v1a-30 replaces v1a-40 (test 64) | `2376ac1` (pinned) | gain `[0, 10]` | 7,094 | +4.8 ± 3.9 | +3.02 | **H1** (pass) | c8a Spot in us-east-2b and 2a, 0–6 workers; stalled on 2b capacity until 2a was added |
| 2026-12-02 | N1.8 `24feacb`: net v1d-40 (40 superbatches, full cosine, WDL weight to 0.2) replaces v1a-30 (test 66) | `2ce3947` (pinned) | gain `[0, 10]` | 1,046 | +22.0 ± 11.8 | +2.95 | **H1** (pass; sets the WDL end, not merged) | 6× c8a.8xlarge Spot in us-east-2a, preempting the T9.4 DATAGEN pilot |
| 2026-12-02 | N1.8 `299f1e4`: net v1e-40 (40 superbatches, full cosine, WDL weight to 0.1) replaces v1a-30 (test 67) | `2ce3947` (pinned) | gain `[0, 10]` | 1,922 | +14.8 ± 9.3 | +3.14 | **H1** (pass; not merged) | as test 66 |
| 2026-12-02 | N2.4 `db66f0d`: net v2s30-40 (v1a-30, then 40 superbatches on LC0's 404.2M positions, WDL to 0.1) replaces v1a-30 (test 69) | `2ce3947` (pinned) | gain `[0, 10]` | 556 | +54.8 ± 18.9 | +3.49 | **H1** (pass) | as test 66 |
| 2026-12-02 | N2.4 `a1c1219`: net v2m-60 (superbatch 60 of 80 on the 483.3M sf-lc0 mix) replaces v1a-30 (test 70) | `2ce3947` (pinned) | gain `[0, 10]` | 382 | +74.8 ± 23.6 | +3.09 | **H1** (pass) | as test 66 |
| 2026-12-02 | N2.4 at LTC, 40+0.4, Hash 64: net v2m-60 replaces v1a-30 (test 71) | `2ce3947` (pinned) | gain `[0, 10]` | 344 | +67.5 ± 19.2 | +2.95 | **H1** (pass; merged) | as test 66 |
| 2026-12-02 | D1.3 `9c9b659`: net v1f-40 (N1.8's recipe on the lichess M₁ 40 / M₂ off re-filter, 116.1M) against v1d-40 (the same recipe, M₂ 50) (test 72) | `24feacb` (`nnue-v1d-40`) | gain `[0, 10]` | 272 | +119.5 ± 28.8 | +3.09 | **H1** (pass; a recipe verdict, not merged) | as test 66 |
| 2026-12-02 | D1.3 at LTC, 40+0.4, Hash 64: net v1f-40 against v1d-40 (test 73) | `24feacb` (`nnue-v1d-40`) | gain `[0, 10]` | 302 | +89.4 ± 21.8 | +2.98 | **H1** (pass; a recipe verdict, not merged) | as test 66 |
| 2026-12-02 | N5a.6 `e64575d`: net k1m-80 (arch 2: 8 king buckets, crate 0.2.0; 80 superbatches on D1's 520.3M sf40n-lc0 mix) with a refresh cache, replacing v2m-60 (test 74) | `5765d30` (pinned) | gain `[0, 10]` | 358 | +76.9 ± 21.0 | +3.16 | **H1** (pass) | as test 66 |
| 2026-12-02 | N5a.6 at LTC, 40+0.4, Hash 64: net k1m-80 replaces v2m-60 (test 75) | `5765d30` (pinned) | gain `[0, 10]` | 416 | +59.0 ± 17.7 | +3.09 | **H1** (pass; merged) | as test 66 |
| 2026-12-02 | D1 `8c8ab34`: net v1f-40 (lichess M₁ 40 / M₂ off) against v2m-60, the direct test the user asked for (test 76) | `c79c723` (pinned) | gain `[0, 10]` | 386 | +69.3 ± 20.1 | +3.20 | **H1** (pass; a recipe verdict, not merged: `main`'s net became k1m-80 while it ran) | as test 66 |
| 2026-12-02 | Speed batch 2 `c04ab79`: P2.1–2 per-ply move lists and packed keys, P2.4 table move first and lazy SEE, P3 `move_piece` and keys restored on unmake; all bench-identical, about 1.15× nps (test 77) | `55d5507` (pinned) | nonreg `[−10, 0]` | 1462 | +10.2 ± 8.5 | +3.18 | **H1** (pass) | 6× c8a Spot |
| 2026-12-02 | Speed batch 3 `3c13cd3`: P2.5 quiets generated when the picker reaches them, P7.1 a reduced move's check test reads the checkers only; both bench-identical, about 1.044× nps (test 78) | `42754f6` (pinned) | nonreg `[−10, 0]` | 2320 | +5.1 ± 6.7 | +3.02 | **H1** (pass) | 6× c8a Spot |
| 2026-12-02 | Speed batch 4 `7e15e2b`: P4.2 voyager-nnue `78d1deb`'s update kernel compiled for a move's row counts, P6.1 profile-guided OpenBench and release builds; both bench-identical, about 1.22× nps (test 79) | `b4fbf45` (pinned) | nonreg `[−10, 0]` | 1,336 | +12.0 ± 8.9 | +3.31 | **H1** (pass) | 6× c8a Spot |
| 2026-12-02 | Speed batch 1 `a88cb65`: P1.1 quiets keyed when reached, P1.3 tactical-only quiescence generator, P1.5 quiets skipped at once and quiescence on the table's eval, P5.1 TT prefetch and huge pages; all bench-identical, about 1.4× nps (test 68) | `541aa19` (`2ce3947` without P1.1 and P1.3) | nonreg `[−10, 0]` | 388 | +58.8 ± 18.2 | +3.23 | **H1** (pass) | 6× c8a Spot, shared with DATAGEN test 65 (priority −1) |
| 2026-12-02 | A.1: `main`'s engine `81015d8` (net k1m-80) against v1.0.0 (net v1a-40), STC, the direct measurement (test 89) | `8bbdf9f` (v1.0.0, `base-v1.0.0`) | none: 10,000 fixed games | 10,016 | +297.8 ± 6.3 | — | W 7,099, L 140, D 2,777 | 6× c8a/m8a Spot, shared with gauntlet tests 85–88 |
| 2026-12-02 | A.1 at LTC, 40+0.4, Hash 64 (test 90) | as test 89 | none: 4,000 fixed games | 4,010 | +244.8 ± 8.4 | — | W 2,474, L 39, D 1,497 | as test 89 |
| 2026-12-03 | R0 `ed64f13`: the six centipawn margins at their SPSA values (test 91's) (test 92) | `18e16f3` (pinned) | gain `[0, 10]` | 2,596 | +10.0 ± 6.5 | +3.33 | **H1** (pass) | Spot workers |
| 2026-12-03 | R0 at LTC, 40+0.4, Hash 64 (test 93) | `18e16f3` (pinned) | gain `[0, 10]` | 2,534 | +8.2 ± 5.8 | +2.96 | **H1** (pass; merged) | Spot workers |
| 2026-12-03 | Search block patch 14 `80056ec`: late move reductions also reduce losing captures (test 97) | `438f4e8` (pinned) | gain `[0, 10]` | 1,136 | −15.0 ± 10.5 | −3.19 | **H0** (fail; parked) | Spot workers |
| 2026-12-03 | Search block patch 4 `de32c2b`: late moves reduced 2 plies more at expected cut nodes (test 98) | `668fb28` (pinned) | gain `[0, 10]` | 6,218 | +5.4 ± 4.3 | +3.01 | **H1** (pass) | Spot workers |
| 2026-12-03 | Search block patch 4 at LTC, 40+0.4, Hash 64 (test 99) | `668fb28` (pinned) | gain `[0, 10]` | 5,558 | +4.6 ± 3.7 | +2.99 | **H1** (pass; merged) | Spot workers |
| 2026-12-03 | Search block patch 8 `cd71e41`: the improving flag in reverse futility and late move pruning (test 101) | `e6e4778` (pinned) | gain `[0, 10]` | 6,920 | −0.3 ± 4.0 | −3.21 | **H0** (fail; parked) | Spot workers |
| 2026-12-03 | Search block patch 10 `a284ea4`: futility pruning of quiets at their own depth (test 102) | `070ec4e` (pinned) | gain `[0, 10]` | 7,576 | −0.3 ± 4.0 | −3.48 | **H0** (fail; parked) | Spot workers |
| 2026-12-03 | Search block patch 21 `c0d117c`: root moves ordered by node counts (test 103) | `c2b0464` (pinned) | gain `[0, 10]` | 7,218 | −0.5 ± 4.0 | −3.63 | **H0** (fail; parked) | Spot workers |
| 2026-12-03 | S4 `b60b7cc`: non-pawn correction history (test 104) | `0019c0b` (pinned) | gain `[0, 10]` | 2,266 | +11.0 ± 7.3 | +3.12 | **H1** (pass) | Spot workers |
| 2026-12-03 | S4 `b60b7cc`: non-pawn correction history, at LTC (test 105) | `0019c0b` (pinned) | gain `[0, 10]` | 6,164 | −0.4 ± 3.6 | −3.05 | **H0** (fail; parked) | Spot workers |

**A.1: `main` against v1.0.0, directly** (tests 89 and 90, the user's go-ahead on 2026-12-02).
- **What played.** Both sides are pinned branches: `base-81015d8`, `main`'s engine when the
  roadmap was revised (net k1m-80, bench 6,722,040), and `base-v1.0.0` (net v1a-40, bench
  7,271,965). Each was built by its own Makefile, so `main`'s side is profile-guided, as releases
  are, and v1.0.0's is plain.
- **How.** `ob test` makes only SPRTs, which stop within a few hundred games at a gap this size.
  So both are fixed-games tests made with `tools/gauntlet/gauntlet create`, with Voyager as the
  base engine. They use the SPRT presets' book, adjudication, Threads=1, Hash and 2.1M nps
  reference, with no tablebases.
- **The results.**
  - STC: **+297.8 ± 6.3** (score 84.7%, 27.7% draws).
  - LTC: **+244.8 ± 8.4** (score 80.4%, 37.3% draws).
- **The chained SPRT sums.**
  - At STC, search, nets and speed summed to about +329, 31 above the direct number.
  - The speed batches were never tested at LTC. There, search and nets summed to about +216, 29
    below the direct number. The speed work's LTC share is in that gap, net of overlap between
    the items.
  - From here on, the direct numbers are the ones cited (roadmap § 1).
- **The roadmap's stage A milestone.** Its Elo half asks for +200 at STC and +150 at LTC over
  v1.0.0, confirmed directly, and both are met. Its list-proxy half is met too: 3560 ± 11 CCRL Blitz
  against a 3430 target (tests 85–88, `docs/gauntlet.md`).

**Speed batch 1 passes.** The speed track merges each speedup once D-44's timing shows it faster
with `bench` unchanged (INVARIANT 37), and runs one `nonreg` per batch as the end-to-end check.
Batch 1's four commits were already on `main`. The base is `main` with the two that `2ce3947`
already held reverted, on the same net, so the test weighs all four. About 1.4× the nps bought
+58.8 Elo at STC. The timings are in `docs/benchmarks.md`'s Speedups table.

**Speed batch 2 passes.** Its three commits, on net `k1m-80`, together run `bench` about
1.15× faster (1.085×, 1.016× and 1.039× in turn), and bought +10.2 ± 8.5 Elo at STC against
`main` without them. The timings are in the Speedups table.

**Speed batch 3 passes.** Its two commits run `bench` about 1.044× faster (1.031× and 1.013×)
and bought +5.1 ± 6.7 Elo at STC against `main` without them.

**Speed batch 4 passes.** The crate's fixed-count update kernel (1.177×) and the profile-guided
build (1.038× on top) run `bench` about 1.22× faster and bought +12.0 ± 8.9 Elo at STC. The base
is `main` before the kernel, built plain by its own Makefile; the dev side was the first build of
the Makefile's profile-guided `make` on OpenBench's workers, which added `llvm-tools` themselves.
Every test with a base from `7e15e2b` on builds both sides profile-guided (D-41).

**N1: the first net-against-net tests** (`~/chess/nnue/docs/PLAN-nnue-strength.md`). Each
candidate replaces only the embedded net on `base-2376ac1`, with the same `voyager-nnue` rev. Of
four candidates from the lichess set, only `v1a-30` passed STC. That is the same run as v1a-40,
stopped at superbatch 30 with the WDL weight at about 0.22. A full 20-superbatch schedule lost
(test 61), and so did raising the final WDL weight to 0.5 (test 62, badly). Stopping earlier, at
superbatch 20, didn't help (test 63). So the last ten superbatches of v1a's schedule, where the
WDL weight rises from 0.22 to 0.3, cost strength, and a higher WDL weight costs more.
`v1a-30` then passed at LTC (test 64) and is merged: it is Voyager's net from `main` at the
N1 merge on.

**N1.8: the WDL weight with the full anneal.** Both nets ran `v1a`'s 40-superbatch schedule with
the learning rate fully annealed, ending the WDL weight at 0.2 (`v1d-40`) and 0.1 (`v1e-40`)
instead of 0.3. Both beat `v1a-30` at STC, `v1d-40` by more. So what cost `v1a-40` strength was
the WDL weight's last rise, not the anneal. By the rule the user set on 2026-12-02, an N1.8
passer only fixes the WDL end later runs use (0.2, `v1d-40`'s) and becomes D1's base; it gets an
LTC and a merge only if no N2 candidate is adopted.

**N2.4: Leela-scored data.** Both nets that add LC0's 404.2M Leela-scored positions beat
`v1a-30` by far more than any lichess-only net: the mixed run (`v2m-60`) by +74.8 and the staged
one (`v2s30-40`, fine-tuned from `v1a-30` on LC0 alone) by +54.8. `v2m-60`, the higher, passed
its LTC too (test 71, +67.5) and is merged: it is Voyager's net from `main` at the N2 merge on.

**D1: the quiet filter.** `v1f-40` and `v1d-40` share the recipe and differ only in the
lichess filter: M₁ 40 with M₂ off (116.1M positions) against M₁ 40 with M₂ 50 (79.1M). M₂
rejected positions whose static eval and 40k-node score differ by more than 50 cp, and dropping it
won by +119.5 at STC and +89.4 at LTC (tests 72, 73). The base, `nnue-v1d-40`, doesn't hold
`main`'s net, so this decides the data rather than adopting `v1f-40`. LC0's set already uses
M₁ 40 with no M₂, so the next mix is `train-m40n.bin` with the existing LC0 file. (The M₁ 60
candidate, `v1g-40`, failed a release gate and was never tested.)

S1.5 failed because the old clamp was consistent with the rest of time management. Under
sudden death, `remaining / 20` is already about twice the even share of the moves really left,
and the soft limit's 60% is calibrated around that. Clamping `movestogo` at 20 gives a 40-move
period the same ratio, and dividing by `movestogo + 2` halved it. The clamp stays.

**S1.2 and S1.3 merged** after their STC and LTC passes (tests 32, 33, 36, 38).

**Tests 42 and 43 are void.** S1.1 was merged into `main` while they were being queued. Their
branches predated S1.1, so each measured its patch minus S1.1's LTC gain (+13.0 ± 8.0). S3 and
S4 were rebased onto `main` with S1.1 (`s3-conthist-v2`, `s4-correction-v2`) and re-tested at
LTC against a pinned base branch, `base-2a98262`, which no merge moves. From here on, every test
uses a pinned base.

**S4 merged** after its STC (test 41) and LTC (test 47) passes. The first S4 commit is `ed7ee56`.
The rebased commit's message cites it as `4c3c2ed`, which is wrong.

**S3 merged** after its STC (test 40) and LTC (test 48) passes, on top of S4. Together they move
the null-move suite's zugzwang.004 to 28.6M nodes, so its budget rose from 25M to 35M (D-22).

**S2 is parked.** The improving flag in reverse futility gained too little to confirm (test 37).
In late move pruning it helped only on top of that change (tests 39, 44), and alone it did
nothing (test 46). The pair was tested against `main` on 2026-12-03, as search block patch 8, and
gained nothing (test 101), though it cut nodes on real-game positions by 17.5%. The branch is
`p8-improving`.

**S5 is dropped.** Capture history ordering the main search's tactical moves inside their SEE
bands was neutral to slightly negative (test 49), and it cost about 2% nps. Its one variant,
which also ordered quiescence's captures by the table, was worse (test 54). The branches
`s5-capture-history` and `s5q-capture-history-qs` keep both. S5b, the SEE threshold by capture
history, needed S5 merged and lapses with it.

**S7a is parked.** Late move reductions reading quiet history (history / 8,192 plies off a late
quiet) changed nothing measurable, in whole plies (test 51) or in 1/1,024 ply (test 55). The
term returns with stage B's LMR overhaul (S7), where the other terms and S15's SPSA can retune
the divisor together. The branches `s7a-lmr-history` and `s7a2-lmr-fractional` keep both.

**Search block patch 14 is parked.** Reducing losing captures like quiets in the same place cut
`bench` by 10.5% and nodes on 1,000 real-game positions by 5.8%, and lost Elo at STC (test 97), so
LTC was not run. Fewer nodes did not mean more strength here. The offset was 0 plies, the first of
the three planned; 1 and 2 were never tested. The branch is `p14-lmr-captures`.

**S6 runs as a stack on one pinned base**, each step tested against the one below it: S6a on
`base-f97fe40`, S6b on `s6a-multicut`, S6c on `s6b-double-ext`.

**S6a and S6b merged** after their STC and LTC passes (tests 50, 52, 53, 56): multicut and double
extensions. **S6c is dropped.** The negative extension gained too little to confirm at STC
(test 57). S6d, `SeMinDepth` 6, was built on S6c and re-tested on S6b as `s6d2-se-min-depth`
(`614a62a`). **S6d merged** after its STC and LTC passes (tests 58, 59).

**S5, S6 and S7a, as planned on 2026-11-30, are done.** S6 merged three of its four steps:
multicut, double extensions and `SeMinDepth` 6. Their LTC gains, each over the step below it,
were +3.8, +8.9 and +3.3. S5 and S7a failed in two forms each.

## SPSA runs (D-29)

SPSA runs as OpenBench's tune workload (`ob tune --dev BRANCH`, on a branch whose Makefile sets
`FEATURES ?= tune`). The parameter list comes from the tune build's own `uci` output. Each
parameter starts at its default with `c_end` a tenth of it (at least 0.5) and `r_end` 0.002;
α 0.602, γ 0.101, A 0.1. Games are D-41's 8+0.08, Threads=1, Hash=16, on its book. A run's values
are only a proposal: they land as new defaults in a functional commit, judged by an ordinary
gain SPRT.

**Test 14 (S7.2): all 21 registered parameters, on v1a-40.** 2,500 iterations of 8 pairs, 40,022
games, about 1.5 h on 5 workers. No value ended at its range's edge.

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

All 13 changes together failed (test 15). The nine margin and count changes alone passed
(test 16) and are the defaults now; the four depth thresholds kept their old values.

**For the next tune:**
- Freeze the depth thresholds, or give them their own run with more games. A threshold is a
  small integer, and at `c_end` 0.5 probabilistic rounding turns every perturbation into a
  whole ply; 40,000 games over 21 parameters was too little signal for that.
- Re-tune after a new net if its eval scale moved: the margins are in the net's centipawns.
- Use the `MULTIPLE` distribution (the tune preset does since 2026-11-30, D-29). Test 14's
  `SINGLE` drew one perturbation per workload of about 768 games, so its 40,022 games held about
  52 independent perturbations, not 2,500.
- **Test 14's lopsided W/L is explained (Phase 0 T3, 2026-11-30): it is not a bias.** The dev
  side's W/L was 6,749 / 7,414, which is −665, or 5.6σ if the games were independent.
  - In `SINGLE` mode they weren't: each machine's games shared a handful of perturbations.
  - The per-machine W−L, −106, −342, −249, +110 and −78 over 5,952–10,216 games each, scatters
    11.2 times more than binomial noise (χ² 44.7 on 4 dof).
  - Corrected for that dispersion, the asymmetry is −1.7σ.
  - OpenBench's perturbations are exchangeable between the two sides (`spsa_utils.py:156-170`:
    the same flips, a shared rounding draw, symmetric clipping), so no parameter effect can
    favour dev in expectation.
  - No crashes or time losses were recorded on any machine.
  - The next tune, in `MULTIPLE` mode with about 2,500 independent perturbations, will show a
    symmetric W/L if this is right. *It did: test 91's was 5,695 / 5,552, +1.3σ.*

**Test 91 (R0): the six centipawn margins, on k1m-80.** The first tune over a subset
(`ob tune --params`), with the depth thresholds and counts frozen: 2,500 iterations of 8 pairs,
40,048 games, about 75 minutes. No value ended at its range's edge.

| Parameter | Start | Final | | Parameter | Start | Final |
| --- | --- | --- | --- | --- | --- | --- |
| DeltaMargin | 259 | **263** | | FutMargin | 80 | **76** |
| RfpMargin | 72 | **66** | | SeMargin | 3 | **2** |
| FutBase | 106 | **99** | | SeDoubleMargin | 20 | **19** |

All six together passed STC (test 92) and LTC (test 93) and are the defaults now. `SeMargin` is a
small integer that a tune can move only in whole steps, so its own share of the gain is unknown.

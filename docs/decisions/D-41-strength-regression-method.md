---
id: D-41
title: Strength regression method
group: H
group_name: Testing and development process
hard_to_reverse: false
status: settled
decided: 2026-09-04
amended_by:
- D-25
ratifies_existing_code: false
one_line: SPRT self-play with fast-chess locally, then self-hosted OpenBench; no functional patch merges without one
depends_on:
- D-1
- D-22
- D-29
- D-31
- D-32
- D-35
- D-39
- D-40
constrains:
- D-22
- D-45
- D-44
refs:
- Sequential_Probability_Ratio_Test.md
- OpenBench.md
- Cutechess-cli.md
- Match_Statistics.md
- LOS_Table.md
- Engine_Testing.md
---

## Decision

**SPRT self-play**, with `fast-chess` locally from the day the engine plays legal moves under time
control, moving to a self-hosted OpenBench once more than one machine is available. Bounds, time
control, opening book and the tightening schedule are in CONSTANTS; adjudication on.

**No functional patch merges without a passing SPRT** (see INVARIANTS). The only exception is a bug
fix proved correct by perft or a mirror test. A new net, or a new version of the inference crate,
carries no exemption (amended 2026-10-02 by D-25). The net is embedded in the binary and moves `bench`
like any other functional change.

## Amendment

**Amended 2026-11-28: the harness is the self-hosted OpenBench, on AWS Spot, with bounds in
normalized Elo.** "More than one machine" arrived as rented Spot capacity. A test takes hours on
the development machine, which can't be given up for that long. `tools/openbench-aws/` runs
upstream OpenBench, pinned to a commit:
- a private server that stops itself when idle;
- 0–5 c8a.12xlarge Spot workers (Zen 5, one core per vCPU, 240 cores), started only while a
  test is active.

A typical SPRT now takes minutes, at about $0.012 a core-hour.

- **Bounds are normalized Elo**, the only model OpenBench's SPRT has (its `stats.py`
  `PentanomialSPRT`): gain `[0, 20]`, non-regression `[-20, 0]`.
  - The 2026-11-27 settlement had read CONSTANTS' unitless `[0, 10]` as logistic Elo. At
    Voyager's draw rate one logistic Elo is about 2.2 nElo (smoke run: −10.4 Elo = −22.8 nElo),
    so `[0, 20]` nElo keeps the resolution the logistic bounds gave.
  - nElo doesn't depend on the draw rate, which logistic Elo does.
  - `examples/sprt.rs` uses the same bounds with fastchess's `model=normalized`, so a local
    test means the same thing.
- **Time control.** 8+0.08 is defined on the reference speed, a c8a's bench under full load
  (`nps` 2,770,000 in `openbench/Voyager.json`). OpenBench scales each machine's clock by its
  own bench, so every worker spends the same search effort. Because a slower core then plays
  longer games, the workers are c8a only: a c7a cost about 1.9× as much per game.
- **The cap** (20,000 pairs) is enforced by `tools/openbench-aws`'s scaler. OpenBench caps
  only fixed-game tests.
- **The rest is unchanged:**
  - the book (`8moves_v3.pgn`, the same file);
  - adjudication;
  - Threads=1, Hash=16;
  - α = β = 0.05;
  - "no functional patch merges without a passing SPRT".

The calibration on 2026-11-28 was an identical-engine test, which accepted H0 in 948 games
while one worker was terminated mid-test. Then S4.9's first commit passed its non-regression
test in 946 games. `docs/sprt.md` records both.

## Why

- SPRT guarantees statistical significance without a pre-chosen sample size, which is why virtually
  every competitive engine uses it.
- The wiki is explicit that many new engines stall at the bottom of rating lists precisely because of
  absent or improper testing — that is the failure mode this decision exists to prevent, and it has
  to be made before the search exists, because it defines what "done" means for every change after
  it.
- `fast-chess` first is a sequencing judgment, not a preference between tools: OpenBench's real value
  is distributing tests across machines and enforcing the `bench`-signature workflow, and on a single
  machine with no patch history yet, that is infrastructure work standing between the project and its
  first measurement.
- D-22 fixes the first reference point from this side: the harness must exist before the first
  selectivity patch, because the **unpruned** PVS + TT + quiescence + ordering baseline is what every
  later pruning test regresses against, and it cannot be reconstructed once selectivity is in.

## Rejected

- **Fixed-game matches** — a sample size chosen in advance, and games wasted proving what SPRT would
  have stopped early.
- **Test positions only** — no statistical claim about playing strength and no time-management
  coverage; D-42 keeps them as a secondary signal for exactly this reason.
- **Standing up OpenBench first** — enforces the workflow from day one, at the cost of front-loading
  server and worker setup before there is an engine to test.

## Constrains

The engine's entire improvement rate.

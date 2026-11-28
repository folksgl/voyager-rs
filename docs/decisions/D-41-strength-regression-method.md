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

**Amended 2026-11-28: the harness also runs on rented Spot hardware.** The settings above are
unchanged. Only the machine is. A test takes hours, and the local machine can't be given up for
that long. `tools/sprt-aws/` runs the same `examples/sprt.rs` on one c8a Spot instance: AMD
Zen 5, one core per vCPU, the core count minus 2 games at a time. It resumes from fastchess's
saved state after a Spot interruption and keeps to one CPU family, so per-core speed doesn't
change mid-test. Both engines always share the hardware, which is what an SPRT compares.
`docs/sprt.md` records the hardware of each result. The self-hosted OpenBench this decision
plans for, once more than one machine is available, is still the later step.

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

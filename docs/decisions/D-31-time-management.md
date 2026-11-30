---
id: D-31
title: Time management model
group: F
group_name: Time management and external knowledge
hard_to_reverse: false
status: settled
decided: 2026-09-04
ratifies_existing_code: false
one_line: The simple cap, structured as a soft and a hard limit from the first line, stability multiplier stubbed at 1.0
depends_on:
- D-18
- D-26
- D-36
- D-37
constrains:
- D-41
refs:
- Time_Management.md
- Getting_Started.md
- Sequential_Probability_Ratio_Test.md
---

## Decision

The simple cap (see CONSTANTS) in v1, but **structured as a soft limit and a hard limit from the
first line**, with the stability multiplier stubbed at 1.0. The soft limit is checked between
iterations (do not *start* a new iteration past it); the hard limit is checked inside the search,
subtracting D-36's `Move Overhead`. `go` supports `wtime`/`btime`/`winc`/`binc`, `movetime`, `depth`,
`nodes`, `infinite`, and `movestogo`.

Aborting: the flag (D-37) is polled every 1024 nodes and unwinds through returns, never mid-update.
The partially-completed iteration is discarded **except for its root best move**. And one rule the
options never stated: **the abort flag is checked before a transposition-table store**, not only at
the return (see INVARIANTS).

## Amendment 2026-11-30: the soft limit below the hard one (S1.1)

**Amended 2026-11-30: soft and hard become different fractions of one base allocation.** v1
set both to the simple cap, so an iteration could start just before the cap and be aborted at
it. That discarded all of that iteration except its root best move.
- **The base allocation** stays `remaining / 20 + increment / 2`.
- **The soft limit** is 60% of the base.
- **The hard limit** is 200% of the base, but never more than 80% of the remaining time.

The engine therefore stops starting iterations well before it must stop searching, and the
iterations it does start usually finish.

The three percentages are D-36 parameters (`TmSoftPct`, `TmHardPct`, `TmMaxPct`), so SPSA can
tune them (S15). The stability multiplier stays stubbed at 1.0 until the next step.

This is the first of the deferred improvements this record anticipated. Its SPRTs, at STC and
LTC, are in `docs/sprt.md` (S1.1).

## Amendment 2026-11-30: repeating controls (S1.5)

**Amended 2026-11-30: a GUI's `movestogo` is taken at face value.** v1 clamped `movestogo` to
20. Under a repeating 40-move control (CCRL 40/15, CEGT 40/20), the engine therefore spent
twice the even share early in each period.
- The base allocation divides the remaining time by `movestogo + 2`, with `movestogo` capped
  at 50.
- The margin of 2 keeps the last moves before a control from taking the whole bank: with one
  move to go, the base is a third of what remains.

Sudden death, with no `movestogo`, keeps its divisor of 20. Its SPRT runs at a repeating
control, recorded in `docs/sprt.md` (S1.5).

## Why

- The simple cap is enough to compete and enough to run SPRT, which is all v1 needs from it; the
  soft/hard structure costs nothing to write now and turns every later improvement — best-move
  stability, score-drop scaling, node-fraction scaling — into a parameter change instead of a
  restructuring. Stubbing the multiplier at 1.0 makes that literal.
- Keeping the aborted iteration's root best move is not a detail: a depth-*N* search that completed
  its first root move and failed high knows something depth *N-1* did not, and throwing it away loses
  real information at exactly the moment the clock is tightest.
- **The TT rule bites silently.** A score returned from a subtree abandoned mid-search is not a bound
  on anything — it is whatever the search had accumulated when the flag flipped. Storing it puts a
  fabricated bound into a table that survives the rest of the game. Checking the flag at the return
  but not before the store is the natural way to write this and the wrong one.
- The score-drop comparison, when unstubbed, reads D-26's `Score` and must special-case the mate and
  tablebase bands: a swing from `+300` to *mate in 4* is not a 31,000-centipawn drop, and treating it
  as one makes the multiplier behave randomly at the moments it matters most.

## Rejected

- **The simple cap with no internal structure** — fewer lines now, and it means rewriting time
  management rather than tuning it.
- **Full stability and node-fraction scaling in v1** — real strength, unmeasurable before D-41 exists
  and untunable before D-36 does.
- **Aborting by unwinding a panic or a separate mechanism** — a flag polled at a fixed node interval
  is what D-37 and D-39's reproducibility both already assume.

## Constrains

Whether D-41's harness can run the engine at all, and how abort interacts with the PV and the table.

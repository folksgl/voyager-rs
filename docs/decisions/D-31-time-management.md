---
id: D-31
title: Time management model
group: F
group_name: Time management and external knowledge
hard_to_reverse: false
status: settled
decided: 2026-09-04
amended_by:
- D-46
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

## Amendment 2026-11-30: best-move stability (S1.2)

**Amended 2026-11-30: the stability multiplier is no longer stubbed.** After every completed
iteration, the soft limit is rescaled by how long the best move has held:
- 140% of S1.1's soft limit when the best move just changed;
- 15 points less for each further completed iteration ending with the same move;
- 70% at the least.

The scaled soft limit never exceeds the hard one. A `movetime` search is never scaled.

The search spends longer when it is still changing its mind and stops sooner when the answer is
settled. Only the main thread keeps time, so helpers are unaffected (D-24).

The three numbers are D-36 parameters (`TmStabMax`, `TmStabStep`, `TmStabMin`). Its SPRTs are in
`docs/sprt.md` (S1.2).

## Amendment 2026-11-30: node-fraction scaling (S1.3)

**Amended 2026-11-30: the share of root nodes the best move took also scales the soft
limit.** The root search counts the main thread's nodes under each move. After each completed
iteration, the soft limit (already scaled for stability) is multiplied by
`(150% − share) × 1.35`:
- 81% when the best move took 90% of the nodes;
- 135% at half;
- 162% at 30%.

A best move that absorbed nearly all the effort is settled. One that took little, beside
alternatives that took a lot, is not. The scaled limit still never exceeds the hard one.

The two numbers are D-36 parameters (`TmNodeBase`, `TmNodeMul`). Its SPRTs are in
`docs/sprt.md` (S1.3).

## Amendment 2026-12-05: a strength search keeps nothing from an aborted iteration (D-46)

**Amended 2026-12-05: in a strength search the aborted iteration is discarded whole.** INVARIANT 29
keeps an aborted iteration's root best move, because a root move proved better at depth *N* is real
information. A strength search plays a move drawn from the last *completed* iteration's root
scores, and its replay rule (D-46) needs the move to depend on nothing else: a partly searched
iteration has scores for some root moves only, and which ones depends on where the budget fell. So
it keeps none of it, depth 1 included, which a strength search may abandon because its static depth
0 stands in. A search without `Limits::strength` is unchanged.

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

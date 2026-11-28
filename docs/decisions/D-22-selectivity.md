---
id: D-22
title: 'Selectivity: what prunes, reduces, and extends — and when it lands'
group: D
group_name: Search architecture
hard_to_reverse: false
status: settled
decided: 2026-09-04
ratifies_existing_code: false
one_line: Measure an unpruned baseline first, then add eight techniques one SPRT at a time in a fixed order
depends_on:
- D-10
- D-12
- D-16
- D-17
- D-19
- D-21
- D-26
- D-41
constrains:
- D-41
- D-36
refs:
- Null_Move_Pruning.md
- Depth_Reduction_R.md
- Late_Move_Reductions.md
- Futility_Pruning.md
- Internal_Iterative_Reductions.md
- Multi-Cut.md
- Mate_Distance_Pruning.md
- Extensions.md
- Check_Extensions.md
- Improving.md
---

## Decision

A *process* decision, not a technical one. Build a correct, **unpruned** PVS + TT + quiescence +
move-ordering baseline and SPRT-measure it **first**. Then add, one SPRT test at a time and in this
order: mate-distance pruning → null-move pruning → reverse futility → late move reductions → late
move pruning → futility → internal iterative reductions → singular extensions.

Every selectivity feature ships with a UCI-exposed parameter (D-36) so it is SPSA-tunable later, and
no selectivity feature enters without a passing SPRT (D-41).

A feature with nothing to tune, mate-distance pruning first among them, registers nothing; the
registry lands with null-move pruning (D-36, amended 2026-11-28).

## Why

- Selectivity is where engines gain most of their strength and where they lose it silently. Every
  technique trades correctness for depth; none can be evaluated by reading the code, and several look
  like improvements while costing Elo.
- The ordering is by strength-per-risk: mate-distance pruning is provably safe, null move is the
  largest single gain, and singular extensions are last because they are the hardest to get right and
  depend on everything above them being stable.
- Null-move pruning needs a "side has non-pawn material" query for its zugzwang guard, which D-10's
  incremental per-kind material counts already answer directly.
- Under D-17's fail-soft convention, a null-move fail-high returns a score from a search of a
  position that cannot legally arise — it must never be stored as a mate bound, which is exactly what
  D-17's single-store-site rule prevents.
- Late move pruning must count moves that **passed `is_legal`** (D-12), not moves the picker iterated
  past, or the tuned thresholds stop meaning what they were tuned to mean (see INVARIANTS).

## Rejected

- **Building selectivity alongside the baseline search** — faster to a strong-looking engine, and it
  makes every subsequent measurement meaningless, because there is no unpruned reference point to
  regress against.
- **Adding several techniques per SPRT** — cheaper in machine time, and it makes an Elo loss
  unattributable.

## Constrains

How much of the engine's strength is verifiable at all. D-41's harness must exist before the first
selectivity patch, which is why it sits earlier in the build order.

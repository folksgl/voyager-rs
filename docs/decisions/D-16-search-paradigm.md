---
id: D-16
title: Search paradigm
group: D
group_name: Search architecture
hard_to_reverse: true
status: settled
decided: 2026-09-04
ratifies_existing_code: false
one_line: Depth-first negamax alpha-beta; every other search decision assumes it
depends_on: []
constrains:
- D-17
- D-18
- D-19
- D-20
- D-21
- D-22
refs:
- Alpha-Beta.md
- Negamax.md
- Minimax.md
- Monte-Carlo_Tree_Search.md
- Best-First.md
---

## Decision

Depth-first negamax alpha-beta.

## Why

- Not a live fork once Groups B and C are settled. A best-first tree expands by policy rather than by
  cutoff, so the machinery Groups C and D exist to exploit is dead weight to it: D-12's lazy legality
  filter buys nothing without beta cutoffs, and D-14's staged picker and all of D-21's ordering have
  nothing to order for. Choosing MCTS would strand D-12 – D-15 and D-21 as a block.
- MCTS would also invalidate D-25's evaluation, an NNUE built for alpha-beta's many cheap static
  evaluations: MCTS without a policy-and-value network is not competitive, and that network implies
  GPU inference and a training pipeline D-1's target does not fund.
- Transposition tables, null move, late move reductions, and quiescence exist only inside alpha-beta.

## Rejected

- **MCTS / best-first** — the AlphaZero and Leela lineage; viable only with a policy+value net, and
  it strands Groups C and D.
- **Hybrids (MCαβ, B\*, conspiracy numbers)** — research interest rather than competitive practice,
  and no reference material to build against.

## Constrains

Literally the rest of the engine.

---
id: D-10
title: What is maintained incrementally
group: B
group_name: Board representation
hard_to_reverse: false
status: settled
decided: 2026-09-04
amended_by:
- D-25
departs_from_recommendation: true
ratifies_existing_code: false
one_line: Zobrist keys and per-kind material counts incremental; no PST accumulator, the NNUE accumulator is search-owned
depends_on:
- D-6
- D-9
- D-44
constrains:
- D-27
- D-26
- D-22
- D-30
- D-33
- D-40
refs:
- Incremental_Updates.md
- Zobrist_Hashing.md
- Material.md
- Game_Phases.md
---

## Decision

Incremental inside make/unmake: the **main, pawn, and material Zobrist keys** (D-11) and **per-kind
material counts**. Nothing derived from them is stored. Check and pin masks are recomputed per
node, into a node-local `CheckInfo` value passed to generation and to D-12's `is_legal`; they are
**not** carried in the undo record, because recomputed state has no inverse to apply (D-9,
amended). There is **no piece-square-table accumulator**, and D-25's NNUE accumulator is not board
state: it lives in the search thread's `ThreadData` (D-24). Every incremental field carries a
`debug_assert!` recompute (see INVARIANTS).

**Amended 2026-10-02 by D-25.** The PST accumulator was deferred to a D-44 profile; with NNUE in v1
there is no PST term left for it to hold, so it is dropped. Game phase is no longer an evaluation
input (D-26). The material counts stay because D-30's drawish-material recognition and D-33's
bitbase read them.

## Departure

Two departures from a recommendation that listed a stored phase value and a packed mg/eg PST score
among the incremental fields. Neither ships.

## Why

- Zobrist keys are not a choice at all — recomputing a key is 32-plus XORs per node, and
  incrementality is the entire point of the scheme.
- Material counts change only on captures and promotions, exactly the irreversible events
  `StateInfo` already snapshots, so the inverse is one increment.
- Anything that is a pure function of those counts is cheaper to derive than to store with an
  inverse.
- The NNUE accumulator changes on **every** move rather than only on irreversible ones, and updating
  it needs the net's weights. Keeping it in the search thread rather than in `Position` keeps `board`
  and `movegen` free of evaluation state and keeps `Undo` small (D-9).

## Rejected

- **Zobrist keys only** — the smallest correctness surface, but pushes material and phase
  recomputation into eval, which runs at nearly every node.
- **A stored phase field** — buys nothing, adds an inverse to get wrong.
- **The PST accumulator** — first deferred to D-44, then made moot by NNUE in v1 (D-25).
- **Incremental check and pin masks** — "incremental" is a misnomer: pins change on any slider move
  and on any move of a blocking piece, so the inverse degenerates into recomputation, and D-12 may
  require them at every node anyway.

## Constrains

The cost of make/unmake, and what D-30 and D-33 can read cheaply from the position.

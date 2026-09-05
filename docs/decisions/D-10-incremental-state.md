---
id: D-10
title: What is maintained incrementally
group: B
group_name: Board representation
hard_to_reverse: false
status: settled
decided: 2026-09-04
departs_from_recommendation: true
ratifies_existing_code: false
one_line: Zobrist keys and per-kind material counts incremental; phase derived; PST accumulator deferred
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
parked_on_d44:
- incremental piece-square-table accumulator
refs:
- Incremental_Updates.md
- Zobrist_Hashing.md
- Material.md
- Game_Phases.md
---

## Decision

Incremental inside make/unmake: the **main, pawn, and material Zobrist keys** (D-11) and **per-kind
material counts**. **Game phase is derived from those counts, not stored.** Check and pin masks are recomputed per node, into a node-local `CheckInfo` value passed to
generation and to D-12's `is_legal`; they are **not** carried in the undo record, because
recomputed state has no inverse to apply (D-9, amended). The **piece-square-table accumulator is deferred** to a profile (D-44) rather
than shipped in v1. Every incremental field carries a `debug_assert!` recompute (see INVARIANTS).

## Departure

Two departures from a recommendation that listed a stored phase value and a packed mg/eg PST score
among the incremental fields. Neither ships.

## Why

- Zobrist keys are not a choice at all — recomputing a key is 32-plus XORs per node, and
  incrementality is the entire point of the scheme.
- Material counts change only on captures and promotions, exactly the irreversible events
  `StateInfo` already snapshots, so the inverse is one increment.
- Phase is a pure function of those counts — four multiply-adds over N/B/R/Q. Storing it separately
  buys nothing and adds an inverse to get wrong.
- The PST accumulator is the one field that changes on **every** move rather than only on
  irreversible ones, so it carries by far the largest inverse surface. It buys v1 a single lookup in
  place of a 32-square loop where eval runs at nearly every quiescence leaf — a genuine win — but it
  becomes dead code when NNUE lands (D-25), and D-25 forces a per-ply accumulator slot into
  make/unmake regardless. PST can land in that slot later at the same cost as building it now, so a
  profile decides rather than an argument.

## Rejected

- **Zobrist keys only** — the smallest correctness surface, but pushes material and phase
  recomputation into eval, which runs at nearly every node.
- **A stored phase field** — buys nothing, adds an inverse to get wrong.
- **The PST accumulator in v1** — deferred to D-44, not rejected outright.
- **Incremental check and pin masks** — "incremental" is a misnomer: pins change on any slider move
  and on any move of a blocking piece, so the inverse degenerates into recomputation, and D-12 may
  require them at every node anyway.

## Constrains

The cost of make/unmake; whether eval can be made lazy (D-27); and the shape of D-26's game-phase
model, which must be a pure function of the material counts.

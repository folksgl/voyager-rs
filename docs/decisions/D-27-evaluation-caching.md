---
id: D-27
title: Evaluation caching
group: E
group_name: Evaluation
hard_to_reverse: false
status: settled
decided: 2026-09-04
amended_by:
- D-25
ratifies_existing_code: false
one_line: No evaluation cache beyond D-19's stored static eval; no pawn hash, no lazy evaluation
depends_on:
- D-10
- D-11
- D-19
- D-24
- D-25
- D-44
constrains:
- D-44
refs:
- Pawn_Hash_Table.md
- Material_Hash_Table.md
- Evaluation_Hash_Table.md
- Lazy_Evaluation.md
- Material_Tables.md
---

## Decision

**No evaluation cache of Voyager's own.** D-19's transposition table already stores the static
evaluation, so D-22's pruning heuristics never recompute it. There is **no pawn hash, no material
table, no full evaluation hash, and no lazy evaluation.**

## Amendment

**Amended 2026-10-02 by D-25.** This record previously settled a per-thread pawn hash from the
start, parked on a D-44 timing check. A pawn hash caches pawn-structure terms of a hand-crafted
evaluation; with NNUE in v1 there are none. The NNUE accumulator is incremental state, not a cache,
and lives in `ThreadData` under D-25. D-11's pawn and material keys stay: D-30 and D-33 read the
material key, and the pawn key costs nothing to keep.

## Why

- No full eval hash: D-19 already stores the static evaluation in the TT entry precisely so D-22's
  pruning heuristics never recompute it.
- No lazy evaluation: it introduces evaluation errors indistinguishable from bugs and interacts
  badly with exactly those heuristics that read `staticEval`. An NNUE forward pass is also cheap
  enough once the accumulator is current that lazy evaluation saves little.
- An eval cache in front of the net would cache a pure function that is already fast. If a profile
  (D-44) ever says otherwise, it is a pure cache and must leave `bench` byte-identical.

## Rejected

- **A per-thread pawn hash** (the original decision): the highest-value cache for a hand-crafted
  evaluation, and nothing to cache once the evaluation is a net (D-25).
- **A shared pawn hash**: better hit rate under SMP, at the cost of a second lock-free structure and
  D-24's single-shared-table invariant.
- **A full evaluation hash**: subsumed by D-19's stored static eval.
- **Lazy evaluation**: a real speedup in engines that can afford the risk; here it makes evaluation
  errors and bugs indistinguishable.
- **A material imbalance table**: there are no imbalance terms for it to hold.

## Constrains

The contract that evaluation is a pure function of the position and the current accumulator.

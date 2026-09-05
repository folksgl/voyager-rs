---
id: D-27
title: Evaluation caching
group: E
group_name: Evaluation
hard_to_reverse: false
status: settled
decided: 2026-09-04
ratifies_existing_code: false
one_line: Per-thread pawn hash table from the start; no full eval hash, no lazy evaluation
depends_on:
- D-10
- D-11
- D-19
- D-24
- D-25
- D-44
constrains:
- D-44
parked_on_d44:
- pawn hash table (pure cache — must leave bench byte-identical)
refs:
- Pawn_Hash_Table.md
- Material_Hash_Table.md
- Evaluation_Hash_Table.md
- Lazy_Evaluation.md
- Material_Tables.md
---

## Decision

A pawn hash table from the start, **per-thread, in D-24's `ThreadData`**. It caches only terms that
are a pure function of the pawn structure (see INVARIANTS). The material table is unblocked — D-11
already provides its key — but is not v1. **No full evaluation hash and no lazy evaluation.**

## Why

- Pawn structure depends only on pawns, so the pawn hash hits very often (above 90%) and is the
  highest-value cache in the engine; D-11 already settled the separate pawn key.
- Caching matters marginally more here than it otherwise would, because D-10 deferred the incremental
  piece-square accumulator and the evaluation recomputes that term until a profile (D-44) says
  otherwise.
- Per-thread keeps D-24's invariant intact: D-19's TT is the only *search data* shared between
  threads, which holds the concurrency audit surface to one table. A shared pawn hash would hit more
  often — Lazy SMP threads search heavily overlapping trees — but would need the same lock-free
  verification treatment as the TT for a table small enough to duplicate per thread at single-digit
  megabytes.
- The purity rule is the bug this cache is famous for: a passed-pawn term that accounts for a
  blockading knight is *not* a function of the pawn structure, and caching it produces wrong
  evaluations only in positions where the key collides with a different piece placement.
- No full eval hash: D-19 already stores the static evaluation in the TT entry precisely so D-22's
  pruning heuristics never recompute it. No lazy evaluation: it introduces evaluation errors
  indistinguishable from bugs and interacts badly with exactly those heuristics that read
  `staticEval`.

## Rejected

- **A shared pawn hash** — better hit rate under SMP, at the cost of a second lock-free structure and
  D-24's single-shared-table invariant.
- **A full evaluation hash** — subsumed by D-19's stored static eval.
- **Lazy evaluation** — a real speedup in engines that can afford the risk; here it makes evaluation
  errors and bugs indistinguishable.
- **A material imbalance table in v1** — unblocked but premature, since there are no imbalance terms
  yet.

## Constrains

The contract that evaluation is a pure function of the position, and one more `ThreadData` field.
Nothing here reopens the board: D-11 already provided both keys.

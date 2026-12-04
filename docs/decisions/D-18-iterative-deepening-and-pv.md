---
id: D-18
title: Iterative deepening and PV extraction
group: D
group_name: Search architecture
hard_to_reverse: false
status: settled
decided: 2026-09-04
ratifies_existing_code: false
one_line: Mandatory iterative deepening from depth 1; PV in a triangular table in heap ThreadData
depends_on:
- D-16
- D-24
- D-26
constrains:
- D-24
- D-37
- D-39
refs:
- Iterative_Deepening.md
- Triangular_PV-Table.md
- Principal_Variation.md
- PV-Move.md
---

## Decision

Iterative deepening from depth 1, mandatory — it is what feeds D-21's ordering and what makes D-31's
time management possible. The principal variation is collected in a **triangular PV table**, copied
up at PV nodes. `MultiPV = 1` in v1, with the root move list kept as a first-class structure so
MultiPV is an additive change rather than a search rewrite.

The table lives in D-24's heap-allocated `ThreadData`, **not** on the search stack (see INVARIANTS;
size in CONSTANTS).

**Amended 2026-12-03: the root's other moves are ordered by node count (search block patch 21).** The
root searched the last iteration's best move first and left the others in generation order. They now
follow by the nodes the last iteration searched under each, most first, summed over its aspiration
passes: a move that was expensive to refute came closest to being best. The counts live in
`ThreadData`. On 3,000 real-game positions at depth 11 the node count doesn't move (−0.4% ± 1.1%).

## Why

- Walking D-19's table from the root to recover the PV needs no bookkeeping at all, which is its
  entire appeal, and it is wrong often enough to be a debugging liability: bucket replacement plus
  aging overwrites interior entries, so the reported line is routinely truncated and sometimes
  belongs to a different position.
- D-39 makes `info` output the primary debugging instrument, and an instrument that lies
  occasionally is worse than one that costs a copy at PV nodes only — a vanishing fraction of nodes.
- The placement rule follows arithmetic fixed elsewhere: D-15 already puts ~393 KB of move and score
  arrays on the stack at full depth, and adding the PV table to the same stack is how a search
  thread discovers Rust's 2 MiB default the hard way. On the heap it costs nothing and is per-thread
  by construction.

## Rejected

- **Walking the TT from the root** — no bookkeeping, unreliable output.
- **MultiPV in v1** — real value for analysis, but it changes root search structure and D-39's `info`
  contract while adding nothing to playing strength; keeping the root move list first-class buys the
  option without paying for it now.

## Constrains

D-39's `info` correctness, D-37's ponder-move extraction, and the `ThreadData` layout in D-24.

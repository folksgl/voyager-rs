---
id: D-44
title: Speed measurement and profiling discipline
group: H
group_name: Testing and development process
hard_to_reverse: false
status: settled
decided: 2026-09-04
amended_by:
- D-25
ratifies_existing_code: false
one_line: bench node count is the functional signature; median wall-clock of the same bench is the speed metric
depends_on:
- D-14
- D-27
- D-34
- D-39
- D-41
constrains:
- D-6
- D-10
- D-14
- D-27
refs:
- Optimization.md
- Search_Statistics.md
- Nodes_per_Second.md
---

## Decision

`bench` at fixed depth (D-39) is the functional signature; the **median wall-clock time** of N runs of
that same bench, on an otherwise idle machine with a pinned CPU governor, is the speed metric. A
speedup patch must leave the node count **byte-identical** and reduce median time; if it changes the
node count it is functional and needs an SPRT (D-41) — see INVARIANTS. The position set and depth
never change without a version bump, because every historical comparison hangs off them.

Two questions are parked here rather than left open, and are the first work this discipline exists
for: D-6's packed `[u8; 64]` mailbox and D-14's staged move picker. (Amended 2026-10-02 by D-25: D-10's
incremental piece-square accumulator and D-27's pawn hash were also parked here, and were dropped
when NNUE moved into v1. Amended 2026-12-02: D-14's question is answered, since the search now
generates its quiets only when it reaches them.)

## Why

- NPS alone is a misleading metric — a change that searches more nodes per second while searching
  worse nodes looks like an improvement. Splitting the two measurements makes "faster" and "stronger"
  separately falsifiable, and the byte-identical rule enforces the split mechanically rather than by
  judgment.
- The parked two are parked for the same reason: each is a speedup that leaves `bench` untouched —
  the picker by explicit construction — so timing alone decides them and no argument can. Any pure
  cache added later gets the same double duty: a cache that changes the node count is a *wrong*
  cache, so `bench` equality is simultaneously its sharpest correctness test.

## Rejected

- **NPS as the headline metric** — intuitive and confounded.
- **A single timing run rather than a median** — faster to collect, and dominated by scheduler noise
  at the effect sizes that matter.
- **Allowing "obviously faster" patches without measurement** — the category that contains most
  performance regressions.

## Constrains

Comparability of every performance measurement in the project's history.

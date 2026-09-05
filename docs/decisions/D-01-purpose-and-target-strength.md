---
id: D-1
title: Purpose and target strength
group: A
group_name: Project frame
hard_to_reverse: false
status: settled
decided: 2026-09-04
ratifies_existing_code: false
one_line: Competitive engine, staged — v1 ≈ 2000 Elo single-threaded HCE, v2 adds NNUE and Lazy SMP
depends_on: []
constrains:
- D-41
- D-25
- D-24
refs:
- Getting_Started.md
- Playing_Strength.md
---

## Decision

Voyager is a **competitive engine** with a staged target: **v1 ≈ 2000 Elo, single-threaded,
hand-crafted evaluation**; **v2 adds NNUE and Lazy SMP**.

## Why

- It is the only choice that makes the rest of the decision set binding rather than advisory.
- A learning vehicle can decline NNUE, SMP, and a testing budget and still succeed; a competitive
  engine cannot, and "clean" is allowed to lose to "fast" when an SPRT says so.

## Rejected

- **Learning vehicle** — correctness and clarity dominate, no obligation to adopt NNUE, SMP, or
  tablebases; makes every decision below advisory.
- **Research platform** — optimizes for swappable components and instrumentation, at a measurable
  cost in NPS.
- **Competitive with no stated ceiling** — same obligations, nothing to measure the roadmap against.

## Constrains

SPRT self-play becomes mandatory for every functional patch (D-41), and its CPU-hours are a real
project cost. NNUE is on the roadmap (D-25), so the board must carry a per-ply accumulator even in
v1. Multithreading is on the roadmap (D-24), so no global mutable search state may ever exist.

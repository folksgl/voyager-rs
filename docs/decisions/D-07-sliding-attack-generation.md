---
id: D-7
title: Sliding-piece attack generation
group: B
group_name: Board representation
hard_to_reverse: true
status: settled
decided: 2026-09-04
ratifies_existing_code: false
one_line: Classical ray-walk kept permanently as a perft oracle; fancy magic bitboards shipped; PEXT never default
depends_on:
- D-2
- D-6
- D-8
constrains:
- D-40
refs:
- Magic_Bitboards.md
- Best_Magics_so_far.md
- Looking_for_Magics.md
- Kindergarten_Bitboards.md
- Hyperbola_Quintessence.md
- Classical_Approach.md
- Kogge-Stone_Algorithm.md
- Space-Time_Tradeoff.md
---

## Decision

A **classical ray-walk** first, kept permanently as a perft oracle; **fancy magic bitboards** as the
shipped path behind the same trait; `PEXT` behind a compile-time feature that is never the default
(see INVARIANTS). Magic constants are **checked in as literals**, and the attack tables are built
from them by `const fn` at compile time (see CONSTANTS for the table size). An offline developer
binary searches for magics; a test re-verifies every checked-in constant against the ray-walk.

## Why

- Magics are one multiply, one shift, and one load — the fastest common choice — and the ray-walk is
  trivially correct, so keeping both hands D-40 a differential oracle for free rather than as extra
  work.
- `PEXT` cannot be the default even though D-2's `x86-64-v3` baseline makes `_pext_u64`
  unconditionally available: it is microcoded and slow on AMD Zen 1–2, which are themselves v3
  parts, and the Zen 3 development machine would hide that regression.
- Searching for magics is too slow for const evaluation and must never happen at startup, so the
  constants are literals. Deriving the tables from them is cheap, deterministic const work, keeping
  the derived data out of both the repository and a build script.

## Rejected

- **`PEXT` as the shipped path** — fast on Intel and Zen 3+, microcoded on Zen 1–2.
- **Black-magic fixed-shift variants** — ≈692 KiB against ≈840 KiB; a memory optimization to measure
  later, not a starting point.
- **Kindergarten / hyperbola quintessence** — far smaller tables and better cache behavior for a few
  more operations per query; the right answer if the attack tables turn out to be the cache problem,
  which is a D-44 question.
- **Kogge-Stone fills** — branchless and computes many sliders at once, but suited to whole-board
  eval patterns rather than per-piece movegen.
- **Ray-walk as the shipped generator** — far too slow; retained as the oracle instead.
- **`build.rs` generation** — a build-time step in every dependent crate and slower cold builds, for
  no reproducibility gain over const evaluation.
- **Startup magic search** — non-deterministic startup cost and a moving `bench` baseline.

## Constrains

Movegen inner loops, attack-table memory footprint and cache profile, whether the optional `v4`
build can differ from the v3 baseline, and D-40's differential perft.

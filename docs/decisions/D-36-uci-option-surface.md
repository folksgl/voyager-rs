---
id: D-36
title: UCI option surface
group: G
group_name: Interface, I/O, and observability
hard_to_reverse: false
status: settled
decided: 2026-09-04
ratifies_existing_code: false
one_line: Hash, Threads, Move Overhead, Ponder in v1, plus a tune-only parameter registry compiled out of releases
depends_on:
- D-3
- D-22
- D-24
- D-29
- D-35
constrains:
- D-29
refs:
- UCI.md
- SPSA.md
---

## Decision

v1 exposes `Hash`, `Threads` (capped at 1 until D-24's Lazy SMP ships), `Move Overhead`, and `Ponder`
(defaults and ranges in CONSTANTS). `MultiPV` and `SyzygyPath` appear when those features land.
`UCI_Chess960` never appears, per D-3.

A small parameter registry — name, default, min, max, live value — declares the tunable options and
is compiled out of release builds behind a `tune` feature. Per D-29 it holds **search parameters
only**: evaluation weights are generated `const` tables, outside the feature, outside SPSA, and
inside the `bench` signature. Per D-22, every selectivity feature ships with a registered parameter,
so each margin is SPSA-ready the day it passes its SPRT.

One constraint the options never stated: **`tune` options must not appear in a release build's `uci`
output** (see INVARIANTS) — two builds that advertise different option sets are two different engines
to a harness, and `bench` comparability depends on there being one release surface.

## Why

- Deciding the registry now means new pruning margins are automatically tunable rather than hardcoded
  and dug out by hand later — and "later" means after they have been tuned by hand once, badly.
- `Threads` is declared but capped at 1 so the option surface does not change when SMP arrives; only
  the cap does.

## Rejected

- **Hardcoded parameters, exposed when SPSA needs them** — less machinery now, and it guarantees a
  mechanical pass over every margin later.
- **Exposing eval weights too** — symmetric and wrong, since D-29 tunes them offline against an
  objective SPSA does not have.
- **The registry compiled into release builds** — one binary instead of two, at the cost of an option
  surface that varies with a feature flag.

## Constrains

How painful SPSA tuning is, and whether the harness can vary parameters per test.

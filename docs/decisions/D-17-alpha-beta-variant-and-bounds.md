---
id: D-17
title: Alpha-beta variant, bound convention, and root windows
group: D
group_name: Search architecture
hard_to_reverse: false
status: settled
decided: 2026-09-04
ratifies_existing_code: false
one_line: Principal variation search with fail-soft bounds; aspiration windows at the root once stable
depends_on:
- D-16
- D-21
constrains:
- D-19
- D-22
- D-26
refs:
- Principal_Variation_Search.md
- MTD(f).md
- Fail-Soft.md
- Fail-Hard.md
- Aspiration_Windows.md
- Bound.md
---

## Decision

Principal variation search — a full window on the first move, null-window scouts on the rest,
re-search on fail-high — with **fail-soft** bounds. Aspiration windows at the root (see CONSTANTS
for the initial width) once the search is otherwise stable.

One constraint comes with fail-soft and is not optional: **the TT bound flag is derived at a single
store site** from comparing the returned score against the original window (see INVARIANTS).

## Why

- PVS is near-free given the move ordering D-21 provides, and it is the variant every pruning and
  reduction technique in D-22 is written against.
- Fail-soft's payoff is concrete: a fail-low node returns the best score it actually found instead of
  just `alpha`, giving D-19's table a tighter upper bound and an aspiration re-search a real value to
  re-center on.
- Fail-soft's cost is equally concrete, which is why the single-store-site rule is part of the
  decision. The classic bug is returning a *pruned* score — from null-move, futility, or reverse
  futility — as though it were a genuine bound on the subtree. It does not crash, does not fail
  perft, and shows up only as strength the engine never had.
- Fail-soft constrains D-26: scores legitimately return from outside `[alpha, beta]`, so `INFINITE`
  must sit strictly above `MATE` with headroom and clamping happens only at the root.

## Rejected

- **Plain alpha-beta** — strictly fewer cutoffs than PVS for no simplicity gain once ordering exists.
- **MTD(f)** — repeated null-window probes; heavy pressure on D-19's replacement policy, awkward with
  an unstable evaluation and with D-31's time management, and its re-search pattern makes D-39's
  `bench` node count hard to reason about.
- **Fail-hard** — clamping every return into the window is substantially harder to get wrong and
  makes a mislabeled pruning return impossible, but it discards information at every TT store and
  leaves aspiration re-searches blind; converting to fail-soft afterwards means re-auditing every
  return path and every store, making fail-hard effectively permanent.

## Constrains

D-19's bound semantics, all of D-22's pruning margins, aspiration and re-search logic, and D-26's
sentinel headroom.

---
id: D-25
title: Evaluation architecture
group: E
group_name: Evaluation
hard_to_reverse: true
status: settled
decided: 2026-09-04
departs_from_recommendation: true
ratifies_existing_code: false
one_line: Hand-crafted eval as a concrete evaluate(&Position) -> Score; NNUE is phase two, needing only a per-ply accumulator slot
depends_on:
- D-1
- D-2
- D-4
- D-6
- D-9
- D-20
- D-24
constrains:
- D-29
- D-27
- D-24
- D-2
refs:
- Evaluation.md
- Evaluation_Function.md
- Evaluation_Philosophy.md
- NNUE.md
- Neural_Networks.md
- Automated_Tuning.md
---

## Decision

A hand-crafted evaluation for v1 — material, piece-square tables, pawn structure, mobility, king
safety — exposed as a **concrete function**, `evaluate(&Position) -> Score`. No trait, no `dyn`, no
indirection at the call site (see INVARIANTS). NNUE is Voyager's second phase, and the only thing it
requires of the design now is a **per-ply accumulator slot**, which D-24's `ThreadData` already
provides as heap-allocated per-ply state.

## Departure

Dropping the trait boundary departs from the recommendation. A `dyn` boundary costs an indirect call
at the leaf of every search path — the single hottest call in the engine — in a v1 that has exactly
one implementation to dispatch to. D-44's timing discipline would flag it immediately with nothing to
do about it short of removing the trait. NNUE does not need a `dyn` boundary to land: it needs the
accumulator slot, a different mechanism that already exists. If two implementations ever have to
coexist in one binary, a monomorphized generic gives the same structure at no runtime cost, and that
is the change to make then rather than the cost to pay now.

## Why

- HCE first is debuggable, explainable, tunable with a few hundred parameters by D-29's offline
  tuner, and it remains useful after NNUE arrives as a labeller and a sanity check.
- NNUE is what closed the gap to AlphaZero-class play for CPU engines, and it is also a training
  pipeline, a data pipeline, and a quantized SIMD inference path — none buildable before there is an
  engine strong enough to generate the data.
- Two Group A constraints shape the second phase: per D-4, Stockfish-lineage nets and trainer outputs
  may never be used, so Voyager's net is trained end to end from its own pipeline (D-29); and per
  D-2, AVX2 is in the baseline, so inference needs no second code path. The inference crate is
  expected to be the **first** crate in the workspace that needs `unsafe` at all, since D-19 resolved
  the TT off D-2's allowlist.
- The accumulator slot is load-bearing twice over: D-10 deferred the HCE piece-square accumulator
  into it, so if a profile (D-44) says v1 wants one, it lands in the same slot rather than in a
  second mechanism.

## Rejected

- **NNUE in v1** — a much stronger evaluation and an impossible one to build first, since it needs
  data that only a working engine produces.
- **The eval behind a `dyn` trait** (the recommendation) — runtime switchability v1 has no use for,
  paid for at the hottest call site in the engine.
- **A monomorphized generic now** — no runtime cost, but it forces the eval type into every search
  signature before a second implementation exists to justify it.

## Constrains

D-29's tuning method, D-27's caching (largely irrelevant once NNUE lands), D-4's position on nets,
and the per-ply state layout in D-24.

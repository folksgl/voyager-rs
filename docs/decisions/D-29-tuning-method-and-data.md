---
id: D-29
title: Tuning method and the data pipeline behind it
group: E
group_name: Evaluation
hard_to_reverse: false
status: settled
decided: 2026-09-04
amended_by:
- D-25
ratifies_existing_code: false
one_line: SPSA for search parameters (runtime registry); net weights come trained from the separate net project
depends_on:
- D-4
- D-5
- D-20
- D-25
- D-26
- D-36
- D-42
- D-43
constrains:
- D-36
- D-41
refs:
- Automated_Tuning.md
- Point_Value_by_Regression_Analysis.md
- SPSA.md
- CLOP.md
- Supervised_Learning.md
- Temporal_Difference_Learning.md
- Reinforcement_Learning.md
---

## Decision

**SPSA tunes search parameters**, which live in D-36's runtime registry behind the `tune` feature
and are compiled out of release builds. **Evaluation weights are not tuned here at all**: they are
the net, trained, quantized and validated in the separate net project and shipped as a committed,
hash-pinned file (D-25). There is no Texel tuner and no in-repo trainer.

## Amendment

**Amended 2026-10-02 by D-25.** This record previously settled Texel-style tuning for hand-crafted
evaluation weights, emitted as generated `const` Rust source, with its first pass labelled from
`derived.db`'s `sf_cp` / `sf_mate` and later replaced by self-play labels. It also planned NNUE
gradient training with a Voyager-owned trainer after v1. NNUE in v1, trained elsewhere, removes all
of that. What remains is SPSA, and D-5's tuner package shrinks to an SPSA driver.

## Why

- Search parameters have no offline objective and must be measured over games, which is what SPSA is
  for and why it is expensive. They must vary across live games within a single binary, which is
  what a runtime registry is for.
- The net's training objective, data and validation belong with the trainer. Splitting tuning across
  two repositories would put one artifact's provenance in two places.
- The net still lands inside the `bench` signature, which is *correct*: a new net is a functional
  change and needs an SPRT (D-41).

## Rejected

- **Texel tuning of a hand-crafted evaluation** (the original decision): replaced along with the
  evaluation it tuned (D-25).
- **An in-repo NNUE trainer**: the net project owns training end to end.
- **All parameters as compile-time constants**: the simplest story about what a binary contains,
  and it makes SPSA impractical without a rebuild per configuration.
- **CLOP**: suited to a handful of parameters, superseded by SPSA here.

## Constrains

What D-36's registry contains, and that a new net enters only through an SPRT.

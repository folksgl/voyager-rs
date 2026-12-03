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

**Amended 2026-11-28: the SPSA driver is OpenBench's, so there is no tuner package (S7.2).** D-41's
harness, the self-hosted OpenBench on AWS Spot, already runs SPSA as a "tune" workload on the same
workers, cores and time control that judge the SPRTs. Writing `crates/voyager-tuner` around
fastchess would have rebuilt that, and would still have needed remote cores to finish in hours.
How a tune runs:
- **The engine.** The branch is a tune build. One unmerged commit sets `FEATURES ?= tune` in the
  Makefile, because OpenBench's workers run a plain `make`. Its bench equals the release bench,
  since the registry's defaults are the release constants.
- **What gets tuned.** `ob tune` reads the parameter list from that build's own `uci` output, so
  D-36's registry is the only list. Each parameter starts from its default and keeps its registry
  range.
- **Settings.** `c_end` is a tenth of the default, at least 0.5. `r_end` is 0.002. α 0.602, γ 0.101,
  A 0.1 of the iterations. 2,500 iterations of 8 pairs, so 40,000 games, at D-41's 8+0.08, Threads=1,
  Hash=16, on its book. These are the SF/OpenBench conventions.
- **Landing the result.** The run's final values, rounded, become the registry's defaults in a
  normal functional commit. That commit changes `bench` and is judged by a gain SPRT against
  `main`, like any other patch.

**The first run (S7.2, OpenBench test 14)** moved 13 of the 21 parameters. As a set they lost
their SPRT (test 15, −22.7 Elo). The nine margin and count changes alone passed (test 16, +7.8 Elo)
and shipped, and the four depth thresholds stayed where they were. An integer threshold perturbed
by `c_end` 0.5 moves a whole ply with every probabilistic rounding, so a later tune freezes the
thresholds or gives them a longer run of their own. Every run's result is a proposal for an SPRT,
never a commit in itself.

The margins are tuned in v1a-40's centipawns. A later net gets its own SPRT first, then a re-tune
if its evaluation scale differs.

## Amendment 2026-11-30: one perturbation per game pair, not per workload

**Amended 2026-11-30: tunes use OpenBench's `MULTIPLE` distribution.** Test 14 ran with `SINGLE`.
In that mode OpenBench draws one perturbation per *workload*: 2 × `workload_size` ×
concurrency rounds, about 768 games on a 48-core worker. All of a workload's games share it
(`OpenBench/workloads/get_workload.py` and `spsa_utils.py` at `8b53673`). So test 14's "2,500
iterations" were about 52 independent perturbations: far too few for 21 parameters. That
explains why its full result lost its SPRT.

It also explains test 14's lopsided W/L. Counted as independent games, the dev side's −665 was
5.6σ. But the games on each machine were strongly correlated: the per-machine results scatter
11 times more than binomial noise allows (χ² 44.7 on 4 degrees of freedom). Corrected for that,
it is −1.7σ, consistent with no bias (Phase 0 item T3, `docs/sprt.md`).

`MULTIPLE` gives each runner of two concurrent games its own perturbation, so a 40,000-game run
evaluates about 2,500 perturbations, as the settings above intended.

## Amendment 2026-12-01: self-play data from OpenBench DATAGEN

**Amended 2026-12-01: part of the net's training data is Voyager's own self-play.** Net weights
still come trained from the net project. From the NNUE plan's T9 and N3 items
(`nnue/docs/PLAN-nnue-strength.md`), OpenBench DATAGEN workloads also play Voyager against itself,
at 5,000 nodes, from `genfens` openings (D-39's 2026-12-01 amendment). The net project converts
the uploaded PGNs' search scores and results into training records. Those labels are Voyager's
own, so they import no other engine's biases. The Stockfish and Leela sources keep D-43's rule,
and each source is recorded in the net's `PROVENANCE.json`.

## Amendment 2026-12-03: a run can tune a subset

**Amended 2026-12-03: `ob tune --params A,B,…` tunes only the named parameters.** Test 14 showed
that the depth thresholds should be frozen, and until now a run took the whole registry. The
registry is still the only list: a name it doesn't hold is refused. The roadmap's R0, the six
centipawn margins, is the first run to use it. Its six values passed STC and LTC (tests 91–93)
and are the defaults.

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

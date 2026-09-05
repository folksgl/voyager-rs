---
id: D-29
title: Tuning method and the data pipeline behind it
group: E
group_name: Evaluation
hard_to_reverse: false
status: settled
decided: 2026-09-04
ratifies_existing_code: false
one_line: Texel for eval weights (as generated const tables), SPSA for search parameters (runtime registry)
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

Texel-style supervised tuning for evaluation weights; SPSA for search parameters; NNUE gradient
training only after v1 is SPRT-stable, with a trainer and data that are Voyager's own (D-4).

Storage is a **split** (see INVARIANTS): Texel-tuned **evaluation weights become generated `const`
tables**, emitted by the tuner as Rust source and committed; **search parameters live in D-36's
runtime registry**, behind the `tune` feature and compiled out of release builds.

The first Texel pass labels against `derived.db`'s `sf_cp` / `sf_mate` — not the upstream
`evaluation` column — and is then replaced by self-play data Voyager labels itself.

## Why

- The two methods exist for different problems: evaluation weights have an offline objective (squared
  error against game results over a labelled corpus) and can be tuned hundreds at a time in minutes;
  search parameters have no offline objective at all and must be measured over games, which is what
  SPSA is for and why it is expensive.
- The storage split follows the same line. Eval weights change rarely, in batches, offline — `const`
  tables cost nothing at runtime, constant-fold into the evaluation, and land inside the `bench`
  signature, which is *correct*: changing a weight is a functional change and needs an SPRT (D-41).
  Search parameters must vary across live games within a single binary, which is what a runtime
  registry is for.
- Generated-and-committed Rust source has a property a data file does not: the binary's evaluation is
  reproducible from the repository alone, with nothing external to lose or version-skew.
- **Sequencing constraint:** Texel tuning needs quiescent positions, so it cannot start before D-20's
  quiescence search exists — either every corpus position is run through qsearch and the resulting
  leaf is tuned, or positions are filtered to those where the qsearch score equals the static
  evaluation.
- **D-4 question, settled:** supervised learning from another engine's labels is not transcription of
  a "tuned parameter set" — no Stockfish parameter, table, or line of code enters Voyager. What it
  does cost is real but different: it imports that engine's biases and caps improvement at its level,
  which is why replacement by self-play labels is planned rather than optional.
- Both databases stay read-only, and the `meta` row (engine, depth, source hash, build date) is
  recorded alongside any tuned parameter set that ships.

## Rejected

- **All parameters as compile-time constants** — simplest story about what a binary contains, and it
  makes SPSA impractical without a rebuild per configuration.
- **All parameters runtime-loadable** — tunable without rebuilding, at the cost of an indirection on
  every evaluation term and a `bench` signature that depends on an external file rather than on the
  binary.
- **CLOP** — suited to a handful of parameters, superseded by SPSA here.
- **Labelling the first pass with the upstream `evaluation` column** — available, but of unknown
  provenance and depth next to `derived.db`'s recorded Stockfish 16.1 / depth 14 / `Threads=1`.

## Constrains

How evaluation weights ship, what D-36's registry contains, and when the first tuning pass can run.

---
id: D-26
title: Score units, tapering, and the game-phase model
group: E
group_name: Evaluation
hard_to_reverse: false
status: settled
decided: 2026-09-04
departs_from_recommendation: true
ratifies_existing_code: false
one_line: 'Centipawns externally; struct Score { mg: i16, eg: i16 } internally; continuous 0–24 tapering'
depends_on:
- D-6
- D-10
- D-17
- D-19
- D-33
constrains:
- D-29
- D-19
- D-22
- D-33
- D-39
- D-31
refs:
- Tapered_Eval.md
- Game_Phases.md
- Piece-Square_Tables.md
- Centipawns.md
- Millipawns.md
- Evaluation_Discontinuity.md
- Point_Value.md
---

## Decision

Centipawns externally, as UCI requires. Internally a plain **`struct Score { mg: i16, eg: i16 }`**
with derived arithmetic — not a packed word. Tapering is continuous, by a 0–24 phase value
**derived** on each call from D-10's incremental material counts. **Search arithmetic is `i32`** even
though every value fits in an `i16`. The sentinel layout and the phase formula are in CONSTANTS.

## Departure

Dropping the packed score departs from the recommendation and the standard C++ idiom. Packing eg into
the high half of an `i32` and mg into the low half lets both accumulate in one add, which is why the
trick exists. Extraction then needs a sign correction, because the low half borrows from the high
half — and getting that subtly wrong produces an evaluation off by one in the midgame half, completely
plausible in every position, that passes every test not specifically written to catch it. Two named
`i16` fields cost one extra instruction the compiler will very likely vectorize away, and they match
a workspace running `clippy::pedantic` with `unsafe_code = "forbid"`.

## Why

- Mostly arithmetic rather than preference: D-33 needs a tablebase band distinct from mate scores and
  normal scores; D-17's fail-soft means scores legitimately return from outside `[alpha, beta]`, so
  `INFINITE` must sit strictly above `MATE` with headroom and clamping happens only at the root;
  D-19 adjusts mate scores by ply on store and probe and the TB band must be exempt, because a
  tablebase win is not a distance to mate; D-10 makes phase a pure function of the material counts.
- The layout satisfies all four at once: everything fits in `i16` with room to spare so negation
  never overflows, and the bands are ordered so a single comparison classifies a score.
- The `i32` rule is easy to get wrong later rather than now: scores fit in 16 bits, but *intermediate
  expressions* do not, because D-22's futility and reverse futility compute `alpha + margin`, and a
  margin tuned upward by SPSA will eventually push that past `i16::MAX`.
- Continuous interpolation rather than discrete buckets is not a close call: buckets create
  evaluation discontinuities, and the search's entire job is finding and exploiting discontinuities.

## Rejected

- **Packed `Score(i32)`** (the recommendation) — one instruction cheaper, one sign-correction bug
  class more expensive.
- **Millipawns or arbitrary internal units scaled at output** — more resolution for the tuner, at the
  cost of a conversion on every UCI report and a constant translation burden when reading any
  external reference.
- **Discrete phase buckets** — cheaper than interpolation, and it hands the search discontinuities to
  exploit.
- **A single untapered term set** — simpler, and it cannot express that a king belongs in a corner in
  the opening and in the centre in the endgame.

## Constrains

Every evaluation term, the PST layout, D-29's parameter vector, D-19's and D-22's mate arithmetic,
D-33's reserved band, and D-39's `score cp` / `score mate` reporting.

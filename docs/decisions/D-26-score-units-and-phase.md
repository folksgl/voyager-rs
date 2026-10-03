---
id: D-26
title: Score units and the sentinel layout
group: E
group_name: Evaluation
hard_to_reverse: false
status: settled
decided: 2026-09-04
amended_by:
- D-25
departs_from_recommendation: false
ratifies_existing_code: false
one_line: Centipawns externally and internally as one i16 value; search arithmetic i32; the net's output clamped below the TB band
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

Centipawns externally, as UCI requires, and **centipawns internally as a single value**: `evaluate`
returns the net's output already scaled to centipawns by the inference crate (D-25), **clamped
strictly inside the normal-eval band** so it can never be mistaken for a tablebase or mate score.
Scores are stored as `i16`; **search arithmetic is `i32`** even though every value fits in an
`i16`. The sentinel layout is in CONSTANTS.

## Amendment

**Amended 2026-10-02 by D-25.** This record previously settled an internal
`struct Score { mg: i16, eg: i16 }`, continuous tapering by a 0–24 phase derived from D-10's material
counts, and a departure from the packed-`i32` idiom for that pair. NNUE in v1 removes the midgame and
endgame terms: the net outputs one value, and any phase handling is internal to the net (output
buckets, for instance). The pair, the tapering, the phase formula and the departure all go. The
sentinel bands and the `i32` rule stand unchanged, because their reasons never involved the HCE.
The clamp is new: a hand-crafted eval stays far from the bands by construction, but nothing bounds a
net's output except a clamp.

## Why

- Mostly arithmetic rather than preference: D-33 needs a tablebase band distinct from mate scores and
  normal scores; D-17's fail-soft means scores legitimately return from outside `[alpha, beta]`, so
  `INFINITE` must sit strictly above `MATE` with headroom and clamping happens only at the root;
  D-19 adjusts mate scores by ply on store and probe and the TB band must be exempt, because a
  tablebase win is not a distance to mate; a net's output has no natural bound and must be clamped.
- The layout satisfies all of these at once: everything fits in `i16` with room to spare so negation
  never overflows, and the bands are ordered so a single comparison classifies a score.
- The `i32` rule is easy to get wrong later rather than now: scores fit in 16 bits, but *intermediate
  expressions* do not, because D-22's futility and reverse futility compute `alpha + margin`, and a
  margin tuned upward by SPSA will eventually push that past `i16::MAX`.

## Rejected

- **`struct Score { mg, eg }` with continuous 0–24 tapering** (the original decision): right for a
  hand-crafted eval, with nothing left to taper once the net produces one value (D-25).
- **Packed `Score(i32)`**: one instruction cheaper, one sign-correction bug class more expensive, and
  moot along with the pair it packed.
- **Millipawns or arbitrary internal units scaled at output**: more resolution, at the cost of a
  conversion on every UCI report. The net's own scale is the inference crate's business; it hands
  Voyager centipawns.
- **Returning the net's output unclamped**: one comparison cheaper, and a large enough output would
  land in the TB or mate band and be reported as a forced result.

## Constrains

D-19's and D-22's mate arithmetic, D-33's reserved band, and D-39's `score cp` / `score mate`
reporting.

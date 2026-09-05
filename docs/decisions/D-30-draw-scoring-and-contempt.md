---
id: D-30
title: Draw scoring, contempt, and drawish-material recognition
group: E
group_name: Evaluation
hard_to_reverse: false
status: settled
decided: 2026-09-04
ratifies_existing_code: false
one_line: A draw is exactly 0 in v1, returned through a single draw_score(ply) choke point
depends_on:
- D-3
- D-10
- D-23
- D-28
- D-33
constrains:
- D-39
refs:
- Draw_Evaluation.md
- Contempt_Factor.md
- Interior_Node_Recognizer.md
- Bishops_of_Opposite_Colors.md
- KPK.md
---

## Decision

A draw is worth exactly **0** in v1, and every draw return goes through a single `draw_score(ply)`
function — the fifty-move, repetition, stalemate, and insufficient-material returns D-3 settled as
in-engine adjudications, including D-23's twofold return (see INVARIANTS). Contempt and the small
odd-ply offset that discourages accepting draws are added there, later, in one place.
Drawish- and scaled-material recognition reads D-10's incremental per-kind material counts directly.
Endgame scale factors — opposite-coloured bishops and the wrong rook-pawn first — arrive as
SPRT-tested evaluation changes. Interior-node recognizers wait for D-33.

## Why

- The choke point is the whole decision: retrofitting one later means auditing four different return
  paths at once, in code that by then has pruning and extensions layered over it, and the cost of
  building it now is a function call.
- The default must stay exactly 0 for a concrete reason beyond taste: D-39 makes the `bench` node
  count the engine's functional signature, and that signature is only reproducible if the draw score
  is.
- Reading D-10's material counts rather than hashing a material key is both cheaper and
  collision-free; D-11's material key stays in reserve for a material hash table if one is ever built.
- Scale factors are the right shape for drawishness because they are multiplicative on an evaluation
  rather than an absolute score — a rook ending a pawn up is not *drawn*, it is worth less than the
  material says.
- Interior-node recognizers for KPK, KRK and KBNK are mostly subsumed by Syzygy, so deciding them
  before D-33 would be deciding them twice.

## Rejected

- **A nonzero v1 contempt** — a real technique against weaker opposition, and it breaks `bench`
  reproducibility before there is anything to measure.
- **A randomized small draw value** — avoids repetition blindness, and makes every result
  irreproducible.
- **Absolute scores for drawish endings instead of scale factors** — simpler, and wrong in exactly
  the positions where the extra material still matters.
- **Interior-node recognizers in v1** — a genuine strength gain in endgames, largely duplicated work
  once D-33 lands.

## Constrains

Where draws are scored, which is a single site by construction; D-39's `bench` reproducibility; and
D-28's rule that contempt never touches the evaluation.

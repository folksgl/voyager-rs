---
id: D-23
title: Repetition and graph-history interaction
group: D
group_name: Search architecture
hard_to_reverse: false
status: settled
decided: 2026-09-04
ratifies_existing_code: false
one_line: One key stack for game history and search path, scanned back by the halfmove clock; twofold draws
depends_on:
- D-3
- D-9
- D-11
- D-24
constrains:
- D-30
- D-38
- D-39
refs:
- Repetitions.md
- Graph_History_Interaction.md
- Halfmove_Clock.md
- Irreversible_Moves.md
---

## Decision

A single stack of D-11 main keys, shared by the game history and the search path, living in D-24's
`ThreadData`. It is a **separate** structure from D-9's undo records, and necessarily so: those are
linear per-ply `Undo` tokens held in recursion frames, and they stop at the search root, whereas
repetition must see the positions played before the search began. It is scanned backward by at most the halfmove clock.
A position repeated **once** above the root — twofold, not threefold — returns a draw score, and that
return goes through D-30's single `draw_score(ply)` function rather than a hardcoded zero.

## Why

- Irreversible moves bound the scan, which is what makes the naive backward walk cheap enough to do
  at every node: the halfmove clock is an exact upper bound on how far back a repetition can be.
- One stack rather than two removes the class of bug where the game history and the search path
  disagree about what has been seen.
- Twofold is standard and technically wrong — a position seen once above the root is not yet drawn —
  but waiting for the third occurrence makes the engine repeat a position it could have avoided,
  burning tempo to discover a draw it already had the information to predict. Graph-history
  interaction means D-19's entries can be wrong about draws regardless; nearly every engine accepts
  this, and the cost of not accepting it is a much more complicated table.
- Routing through `draw_score(ply)` costs nothing now and makes D-30's contempt a one-function change
  instead of an audit of the repetition, fifty-move, stalemate, and insufficient-material paths at
  once. The default stays exactly 0, which D-39's `bench` reproducibility requires.

## Rejected

- **A hash-indexed repetition table** — constant time instead of a bounded scan, at the cost of extra
  state to keep synchronized through make/unmake and across D-24's threads; the bounded scan is
  already cheap.
- **Threefold semantics inside the search** — rule-correct, loses tempo.
- **Separate game-history and search-path structures** — clearer ownership, one more invariant to
  violate.

## Constrains

The search signature (it needs the ply and the game-history offset), D-38's `position … moves`
handling, and D-30's draw-scoring choke point.

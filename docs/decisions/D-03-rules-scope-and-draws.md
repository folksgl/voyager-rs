---
id: D-3
title: Rules scope and draw adjudication
group: A
group_name: Project frame
hard_to_reverse: true
status: settled
decided: 2026-09-04
departs_from_recommendation: true
ratifies_existing_code: true
one_line: Standard chess only; all three draw types adjudicated in-engine
depends_on: []
constrains:
- D-13
- D-36
- D-38
- D-40
- D-23
- D-30
refs:
- Castling_Rights.md
- Chess960_Perft_Results.md
- Fifty-move_Rule.md
- Repetitions.md
- Draw.md
---

## Decision

**Standard chess only.** Castling may be hardcoded to the E1/G1/C1 squares with fixed rook files;
the existing 4-bit `CastlingRights` encoding stands.

Draw handling is an independent axis, all three types adjudicated **in-engine**: the **fifty-move
rule** (halfmove clock in the irreversible state), **repetition** (**twofold** inside the search,
**true threefold** at the root), and **insufficient material**. Stalemate is not a fourth rule — it
falls out of move generation — but its return joins the others at D-30's single `draw_score(ply)`
site.

## Departure

Departs from the recommendation of a Chess960-capable representation from day one. The trade: a
simpler generator, move encoding, and FEN surface now, against a costly retrofit if Chess960 is ever
wanted — one that touches move generation, make/unmake, Zobrist, and perft simultaneously. Recorded
deliberately so it is not silently re-litigated.

## Why

- Twofold-in-search is standard: waiting for a true threefold inside the tree loses tempo and
  mis-scores forced repetitions, while the root needs real threefold to match the rules of the game
  being played.

## Rejected

- **Chess960-capable representation from the start** — castling as king-takes-own-rook with
  arbitrary start files, X-FEN/Shredder FEN fields, `UCI_Chess960` later; rejected for the simpler
  generator, move encoding, and FEN surface.
- **Full Chess960 in v1** — same, plus the Chess960 perft suite and protocol option up front.
- **Deferring any of the three draw types to the GUI**, or **waiting for true threefold inside the
  search** — loses tempo and mis-scores forced repetitions.

## Constrains

| Downstream | Chess960-assuming recommendation | What D-3 makes it |
| --- | --- | --- |
| D-13 move encoding | Castling as king-takes-own-rook | King-to-G1/C1 |
| D-36 UCI options | Expose `UCI_Chess960` | Not applicable |
| D-38 notation | X-FEN / Shredder castling fields; `e1h1` | Standard FEN field; always `e1g1` |
| D-40 perft | Standard suite **plus** Chess960 positions | Standard suite only |

D-23 (repetition detection) and D-30 (draw scoring) inherit the draw semantics above.

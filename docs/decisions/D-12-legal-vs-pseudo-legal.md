---
id: D-12
title: Legal vs. pseudo-legal move generation
group: C
group_name: Move generation and representation
hard_to_reverse: true
status: settled
decided: 2026-09-04
departs_from_recommendation: true
ratifies_existing_code: false
one_line: Pseudo-legal generation with a lazy is_legal(m) test applied as the picker yields each move
depends_on:
- D-10
constrains:
- D-14
- D-19
- D-20
- D-22
- D-39
- D-40
- D-15
refs:
- Legal_Move.md
- Pseudo-Legal_Move.md
- Move_Generation.md
- Checks_and_Pinned_Pieces_(Bitboards).md
- Pin.md
---

## Decision

**Pseudo-legal generation with a lazy `is_legal(m)` test**, applied as the move picker yields each
move, so moves never reached after a beta cutoff are never verified. Checker and pin masks are still
computed once per node (D-10). En passant is special-cased.

## Departure

A deliberate departure from the recommendation of fully legal generation. **The cost it accepts:**
perft stops being an independent oracle — perft must apply the same `is_legal` filter the search
applies, so a filter bug agrees with itself and perft still passes. The mitigation is not optional:
`derived.db`'s `movegen` blob holds, for each of 200,000 real FENs (D-43), **one 512-byte array of
64 legal-move bitboards indexed by from-square**, merged across *both* colours — each occupied
square's entry generated with the turn set to that piece's own colour, which collides with nothing
because a from-square holds at most one piece. It is produced by **python-chess**, an independent
implementation, and never exposed to Voyager's filter. (Corrected: this previously read "64
bitboards … for both colours", which invites reading it as 128 bitboards, and credited Stockfish,
which produces the `eval` table but not this one — `build_derived.py`'s `static_rows` is
"everything derivable without the engine".) D-40 requires
that differential rather than suggesting it. D-7's ray-walk oracle does not substitute — it
validates attack generation, not legality.

**Amended 2026-11-26:** `derived.db` is gone. The differential now runs over D-43's position corpus:
python-chess's exact legal moves for the side to move, row by row, over real-game and random-playout
positions. D-40's amendment gives its new shape, and the blob described above no longer exists. The
mitigation itself, and this departure's cost, are unchanged.

## Why

- Both options need the same absolute-pin bitboard: the cheap legality test — "is this piece pinned,
  and is it moving off its pin ray" — reads exactly the masks constrained generation would have
  read. The fork is not "compute pins or not"; it is whether generation is narrowed by them or moves
  are verified on the way out.
- Verifying lazily compounds with D-14's staged picker: with reasonable ordering roughly 90% of
  cut-nodes cut on the first move, so one or two moves get tested instead of thirty-five. It is also
  the path Stockfish takes.
- En passant is the one case no pin mask predicts under either option: capturing en passant removes
  **two** pieces from a single rank, so it can expose a horizontal discovered check on the king. It
  is the classic perft bug and needs its own test rather than falling out of the mask logic.

## Rejected

- **Fully legal generation** — nothing illegal is ever produced, node counts are exact without
  filtering, evasion generation falls out for D-20, and perft stays an independent oracle; rejected
  for the per-node cost it pays at every node whether or not the moves are ever tried.
- **Pseudo-legal with an eager check after make** — the simplest generator, but pays a make/unmake
  for every generated move including the ones a cutoff never reaches.
- **Staged legality as a separate mechanism** — this is what the chosen option already is, once
  D-14's picker exists.

## Constrains

Node-count semantics (D-39, see INVARIANTS), the shape of the generator, quiescence check-evasion
handling (D-20), how much D-14's staging can skip, and what perft can and cannot prove (D-40).

---
id: D-9
title: Make/unmake vs. copy-make
group: B
group_name: Board representation
hard_to_reverse: true
status: settled
decided: 2026-09-04
ratifies_existing_code: false
one_line: Make/unmake against a single mutated Position with an explicit StateInfo stack
depends_on:
- D-6
constrains:
- D-15
- D-24
- D-25
- D-10
refs:
- Make_Move.md
- Unmake_Move.md
- Copy-Make.md
- Irreversible_Moves.md
- Incremental_Updates.md
---

## Decision

**Make/unmake** against a single mutated `Position`, with an explicit `StateInfo` stack holding the
irreversible fields: castling rights, en-passant square, halfmove clock, the Zobrist keys (D-11),
the captured piece, and the checkers and pin masks.

## Why

- Copy-make is trivially correct and genuinely competitive while a position is ~200 bytes, but the
  comparison inverts the moment NNUE accumulators arrive (D-25), which D-1 puts on the roadmap.
- Choosing copy-make now means paying to convert later, at exactly the point where the search is
  hardest to keep stable.
- The inverse bugs make/unmake invites are silent, but they are precisely what perft (D-40) catches,
  and D-10 puts a `debug_assert!` recompute on every incremental field.

## Rejected

- **Copy-make** — no unmake code at all, but the copy cost grows with the accumulator.
- **Hybrid** (copy the small irreversible state, mutate the boards, restore by unmake) — this is
  what `StateInfo` already is; the distinction is naming, not design.

## Constrains

The search recursion signature; the threading model (D-24 — each thread needs its own `Position`
**and** its own `StateInfo` stack, since neither can be shared); the NNUE accumulator strategy; and
move-list storage (D-15), which becomes per-ply on a stack.

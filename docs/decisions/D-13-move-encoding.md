---
id: D-13
title: Move encoding
group: C
group_name: Move generation and representation
hard_to_reverse: false
status: settled
decided: 2026-09-04
ratifies_existing_code: false
one_line: Packed 16-bit Move(u16) — from, to, flag — with castling encoded king-to-G1/C1
depends_on:
- D-3
- D-6
- D-8
constrains:
- D-19
- D-21
refs:
- Encoding_Moves.md
- Moves.md
- Castling.md
- Promotions.md
---

## Decision

Packed 16-bit `Move(u16)` — `from` (6 bits), `to` (6 bits), `flag` (4 bits) — with the standard flag
layout: bit 3 marks a promotion, bit 2 marks a capture, and the low two bits carry the promotion
piece. Castling is encoded **king-to-G1/C1** (per D-3). `Move::NONE` is `Move(0)`, the a1→a1-quiet
encoding, which movegen can never produce. Ordering scores live in a parallel array, never inside
the move.

## Why

- Sixteen bits is what the consumers want: D-19's TT entry budgets 16 bits for the best move, and
  D-21's killer, countermove, and continuation tables are large enough that doubling the element
  size is real memory.
- The moving and captured pieces are one array load from the D-6 mailbox, which is a large part of
  what that mailbox is for.
- The standard flag layout makes `is_capture` and `is_promotion` single-bit tests and the promotion
  piece a two-bit field, which matters because D-21 evaluates them on every move it scores.
- A sentinel rather than a type niche keeps `Move::new` infallible and const-constructible.

## Rejected

- **32-bit or struct `Move`** carrying moving piece, captured piece, and an ordering score — fewer
  mailbox loads, at double the size in every move list and TT entry.
- **`Move(NonZeroU16)`** — a niche-optimized `Option<Move>` two bytes wide and a stronger type that
  stops `NONE` being read as a real move, at the cost of a fallible constructor for the single
  unreachable a1→a1-quiet encoding, which the workspace's no-`unwrap` rule makes awkward.
- **King-takes-rook castling** — not required once D-3 excluded Chess960.

## Constrains

TT entry layout (D-19), killer and countermove tables (D-21), and the `bench` signature indirectly,
since move ordering reads the flag bits. D-3 already accepted that adding Chess960 later would mean
re-encoding castling and re-auditing movegen, make/unmake, Zobrist, and perft together.

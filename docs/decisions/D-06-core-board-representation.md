---
id: D-6
title: Core board representation
group: B
group_name: Board representation
hard_to_reverse: true
status: settled
decided: 2026-09-04
ratifies_existing_code: true
one_line: Piece-centric bitboards plus a redundant [Option<Piece>; 64] mailbox, eight-board layout
depends_on:
- D-44
constrains:
- D-7
- D-9
- D-10
- D-11
- D-13
- D-21
- D-25
- D-26
parked_on_d44:
- packed [u8; 64] mailbox
refs:
- Board_Representation.md
- Bitboards.md
- Mailbox.md
- 10x12_Board.md
- 0x88.md
- 8x8_Board.md
- Quad-Bitboards.md
---

## Decision

Piece-centric **bitboards plus a redundant `[Option<Piece>; 64]` mailbox** and per-color occupancy.
The existing eight-board layout stands: two color boards at `0..2`, six colorless piece-kind boards
at `2..8`, with `pieces(color, kind)` the intersection of the two.

The mailbox element type stays `Option<Piece>` — 2 bytes via a niche in `PieceKind`, so 128 B and
two cache lines. The packed `[u8; 64]` form is parked on D-44, not rejected.

## Why

- The redundancy is standard practice, not a compromise: bitboards answer "where are the rooks"
  set-wise, the mailbox answers "what is on e4" in one load, and each is a poor substitute for the
  other.
- The mailbox pays for itself in make/unmake (D-9), SEE (D-21), and D-21's moving-piece lookup; the
  bitboards are what make evaluation and NNUE input generation tractable at all (D-25).
- The eight-board layout costs one extra AND per query against twelve color×kind boards, and buys
  the colorless queries — "every rook" for pin detection, "every pawn" for the pawn key — for free.
- Packing to `[u8; 64]` saves one cache line of residency pressure, not one per node (the mailbox is
  not copied per node under make/unmake); the field is private behind `piece_at` and `put` in
  `crates/voyager/src/board/position.rs`, so the packed form stays a ten-line change behind an unchanged
  `piece_at` signature. It does not move the `bench` signature, which makes it D-44's call.

## Rejected

- **10x12 mailbox** — the simplest correct generator, hopeless at the set-wise eval queries an HCE
  and NNUE both need.
- **0x88** — free square-relation lookups from a coordinate difference, dated on 64-bit hardware and
  no help to eval.
- **Bitboards with no mailbox** — forces a six-board scan for "what is on this square", the hottest
  lookup in the engine.
- **Packed `[u8; 64]` mailbox** — 64 B and one cache line; deferred to D-44, not rejected.
- **Colorless `[Option<PieceKind>; 64]`** — also 64 B with no encoding, but puts a bitboard
  load-and-test inside `piece_at`, and NNUE feature indices need `(color, kind, square)` anyway.

## Constrains

Every remaining decision in this group, the attack generator (D-7), evaluation structure (D-25,
D-26), and NNUE feasibility. The most expensive decision in the set to reverse.

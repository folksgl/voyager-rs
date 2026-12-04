---
paths:
  - "crates/voyager/src/board/**/*.rs"
---

# Board representation decisions

Settled in `docs/decisions/` — D-6 (bitboards + redundant mailbox, eight-board layout), D-8 (LERF
square mapping), D-9 (make/unmake with a linear per-ply `Undo` token), D-10 (what is incremental), D-11 (three
Zobrist keys). Read the record before changing any of them; they are the least reversible decisions
in the project.

Binding here (full list in `docs/decisions/INVARIANTS.md`):

- No raw `<<8` or bare direction shift outside the named shift-helper module (D-8).
- Every incrementally maintained field carries a `debug_assert!` recompute, enabled in perft and test
  builds (D-10).
- The en-passant file is hashed only when a pseudo-legal en-passant capture actually exists (D-11).
- The mailbox stays private behind `piece_at` / `put` — the packed `[u8; 64]` form is parked on D-44
  and depends on that (D-6). Being a private field of a private submodule, this is now enforced.
- The vocabulary types (`Color`, `Piece`, `Square`, `File`, `Rank`) live here and are `Copy` where
  the representation allows, deriving the full obvious set (`Debug, Clone, Copy, PartialEq, Eq,
  Hash`) so no consumer is blocked by a missing impl. New shared types land in `board`.
- `Position`'s bitboards and mailbox stay private to `board::position`; `empty`, `put`, the setters
  and the legality checks (`check_piece_rules`, `check_castling_en_passant_and_king_rules`)
  stay `pub(crate)`. The public API is the read accessors — this is what D-5's
  single-crate layout buys, and re-exposing a mutator gives it back (D-5, D-6, D-10).
- `Bitboard`'s field is private — go through `bits()` / `from_bits()`. Every `u64` is a valid
  bitboard, so this is not an invariant; it is what makes INVARIANT 7's ban on bare direction shifts
  greppable, and CI greps for it (D-8).
- The undo record is a linear per-ply `Undo` token, not a `StateInfo` frame: `make_move` returns it,
  `unmake_move` consumes it, and it derives neither `Clone` nor `Copy`. Check and pin masks are
  **not** in it — they are recomputed per node into a node-local `CheckInfo` (D-9 amended, D-10).
- **make/unmake is not in this module.** `Move` is a `movegen` type, so for the same reason as
  `is_pseudo_legal` they are free functions `movegen::make_move(&mut Position, Move) -> Undo` and
  `movegen::unmake_move(&mut Position, Move, Undo)`, in `movegen/make.rs` (D-9 amended, D-5).
  What lives here is what they reach for: `put`/`remove`/`move_piece` and the state setters,
  which maintain the Zobrist keys and the material counts themselves, and
  `Position::assert_consistent`. Unmake puts the pieces back through their `_unhashed` variants
  and `Position::restore` sets the saved keys and state from `Undo`; the debug recompute is what
  checks the keys now (D-9's 2026-12-02 amendment).
- The en-passant square is cleared first and set last, around every board or side-to-move change.
  INVARIANT 9's hashing predicate reads the board *and* the side to move, so `set_en_passant` is
  order-sensitive and both `make_move` and `unmake_move` are written to that order (D-11).
- `Position::mirror()` (D-28) flips ranks, swaps colours, swaps castling rights between the sides
  and flips the en passant square, then sets the other side to move. It is built through the
  setters, so its keys are consistent, and is tested against an independent reference.
- `is_pseudo_legal` is **not** a `Position` method — under D-5's layering it is
  `movegen::is_pseudo_legal(&Position, Move)`, a free function, because `Move` is a `movegen` type.

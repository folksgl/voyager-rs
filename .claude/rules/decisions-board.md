---
paths:
  - "crates/voyager/src/board/**/*.rs"
---

# Board representation decisions

Settled in `docs/decisions/` — D-6 (bitboards + redundant mailbox, eight-board layout), D-8 (LERF
square mapping), D-9 (make/unmake with a `StateInfo` stack), D-10 (what is incremental), D-11 (three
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
  and `check_legality` stay `pub(crate)`. The public API is the read accessors — this is what D-5's
  single-crate layout buys, and re-exposing a mutator gives it back (D-5, D-6, D-10).
- Required primitives that do not exist yet: `Position::is_pseudo_legal(Move)` (D-19) and
  `Position::mirror()` (D-28, castling rights and en passant included).

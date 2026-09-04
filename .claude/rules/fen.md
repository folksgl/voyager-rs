---
paths:
  - "crates/fen/**/*.rs"
---

# voyager-fen

- Parsing and serialization only — no board representation of its own; work in terms of
  `voyager-core` vocabulary types and `voyager-bitboard` state.
- `docs/fen.md` is the specification. Consult it for field order, castling-rights spelling,
  the en passant target square convention (the square *behind* the pawn, set even when no
  capture is legal), and halfmove/fullmove clock semantics. Do not recall these.
- Round-trip tests are the expected form: `serialize(parse(s)) == s` for a table of records,
  including positions with no castling rights (`-`), an en passant target, and non-zero
  clocks. Add a rejection test for each `FenError` variant.
- Errors are `FenError` (`thiserror`), one variant per distinguishable malformation, with
  enough detail in the message to locate the bad field.
- `STARTING_POSITION` is the canonical constant; don't re-spell the start FEN inline.

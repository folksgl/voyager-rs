---
paths:
  - "crates/voyager/src/notation/**/*.rs"
---

# notation (src/notation/)

- Parsing and serialization only — no board representation of its own; work in terms of
  `crate::board`'s vocabulary types and `Position`. A leaf module: nothing above it may be
  imported here.
- `docs/fen.md` is the specification. Consult it for field order, castling-rights spelling,
  the en passant target square convention, and halfmove/fullmove clock semantics. Do not
  recall these.
- Two stages, in order. A-rules are syntax, S-rules are semantics, and **both always run**
  before a `Position` leaves this module: movegen, make/unmake and eval assume S1–S8.
  `parse_unchecked` runs Stage A alone and returns an `Unchecked`, which exposes no
  `&Position` and becomes one only through `validate()`. Don't add a way around that.
  Tests that need an illegal board use the `#[cfg(test)]` `assume_legal()`. §12 requires
  reporting the **first** failing rule. When §11's annotation and the ordering disagree,
  the ordering wins. The strict en passant check is part of S6, inside
  `Position::check_state_rules(strict)`, so it is reported before S7.
- S4 (side not to move in check) is a direct call into `movegen::is_attacked_by::<Gen>` from
  `check_side_not_to_move_in_check` in `parse.rs` (S1.5). Do not reintroduce a trait for it;
  that indirection only existed to cross a crate boundary that no longer exists.
- Errors are `FenError` (`thiserror`). Syntax failures get one variant per distinguishable
  malformation, each carrying the byte `offset` and a `Field` where one applies. Semantic
  failures are the single `Illegal { rule: LegalityRule }` variant — `LegalityRule` belongs
  to `board::position` so every caller shares one vocabulary. Don't add fen-local variants
  for the S-rules.
- Placement scanning is table-driven (`class.rs`, `dfa.rs`): the file cursor folds into the
  DFA state so §2.3 and §2.4 are unrepresentable rather than checked. A branchy scanner was
  benchmarked at ~1.9% faster and rejected for this. Keep parsing a single allocation-free
  forward pass; don't "simplify" the tables away.
- Round-trip tests are the primary form: anything the parser accepts must serialize back
  byte for byte. Table-driven cases over §11's records, plus the mutation/truncation corpus.
  Add a rejection test for each new `FenError` variant.
- `write_into` with a `[u8; MAX_FEN_LEN]` is the allocation-free write path; `serialize` is
  the allocating wrapper over it.
- `Options` defaults: `EpConvention::Classic`, leading zeros rejected. New leniency goes in
  `Options`, never into the default path.
- The halfmove clock is bounded at `MAX_HALFMOVE_CLOCK` (150, §6.4) in FEN and in EPD
  `hmvc`, with no opt-out. Above it is `HalfmoveTooLarge`, even when the value overflows
  `u16`. `ClockOverflow` is for the fullmove number only.
- EPD (`epd.rs`) is four FEN fields plus operations, with `hmvc`/`fmvn` supplying clocks that
  default to 0 and 1. Operands may be quoted and contain spaces, so operations don't split on
  whitespace. `parse` must reject an EPD record.
- `STARTING_POSITION` is the canonical constant; don't re-spell the start FEN inline.

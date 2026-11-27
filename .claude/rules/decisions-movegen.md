---
paths:
  - "crates/voyager/src/movegen/**/*.rs"
---

# Move generation decisions

Settled in `docs/decisions/` — D-7 (magics shipped, ray-walk kept as oracle), D-12 (pseudo-legal with
a lazy `is_legal`), D-13 (16-bit `Move`), D-14 (bulk first, staged picker later), D-15 (fixed per-ply
arrays), D-20 (dedicated evasion generator), D-40 (perft and its two differentials).

Binding here (full list in `docs/decisions/INVARIANTS.md`):

- `nodes` counts moves that passed `is_legal`, never pseudo-legal moves generated (D-12).
- The staged picker must yield exactly the filtered, sorted bulk sequence — so the ordering key must
  be a **total** order, and swapping the picker in must leave `bench` byte-identical (D-14).
- Evasions are verified by **set** equality against full generation, not count equality (D-20).
  The check runs in `evasions.rs`'s tests, on the corpus's in-check rows in
  `tests/position_corpus.rs`, and at every in-check node of `PerftMode::Checked`. It is
  verification only: at runtime, in-check nodes call `evasions` alone. Every perft mode
  generates the way the search does, so it uses evasions when in check.
- `PEXT` is never the default; it stays behind a compile-time feature and needs a magics comparison
  before shipping (D-2, D-7).
- No allocation anywhere in the search path (D-15).
- Perft comes before any search, and under D-12 it is self-consistent rather than independent — the
  legality differential against python-chess is what makes it an oracle again (D-40). It runs over
  D-43's position corpus in `tests/position_corpus.rs`: the committed sample per push, the full
  corpus nightly, side to move only. `legal_destinations` was dropped with `derived.db`
  (D-40, amended 2026-11-26).
- The generator is generic over D-7's attack backend (`RayWalk` / `Magic`, statically dispatched);
  `Gen = Magic` ships and the ray-walk backs D-40's authoritative perft run (D-7, D-40). Only the
  thin public wrappers name `Gen`; a `*_with::<S>` body calls `S::` only, or the ray-walk run
  silently touches a magic table.
- `CheckInfo` (checkers, pins, check mask) is computed **once per node** and passed to
  `is_legal(&Position, &CheckInfo, Move)`; it is never cached in `Position` or `Undo` (D-9, D-10).
  `generate`'s pseudo-legal contract (its module docs) is also `is_pseudo_legal`'s spec (S4.1).
- Perft counts are facts from outside the program: `STANDARD_SUITE` records their provenance
  (Stockfish 19, python-chess, the wiki's `Perft_Results`). Never add a count this engine produced.
- `movegen::is_pseudo_legal(&Position, Move)` (D-19, INVARIANT 15) lives in `legality.rs` beside
  `is_legal`, and accepts a move exactly when `generate` would produce it. Its test checks that
  over **all 65,536 `u16` encodings**, on both backends, so changing `generate`'s output means
  changing `is_pseudo_legal` in the same patch; the scan catches any drift. They share the
  castling table (`available_castlings`) and the pawn shifts rather than restating them.
- `see` (D-20's swap list) and `mvv_lva` live here for the picker and for quiescence. SEE
  **partitions** captures in ordering and **filters** only in quiescence (D-21). It ignores pins but
  keeps one legality rule: a king captures only onto a square no longer attacked. `see.rs`'s tests
  check it against a from-scratch recursive reference on the ray-walk backend; keep that
  differential when optimizing (a `see_ge` early exit must give the same verdicts).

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
- `PEXT` is never the default; it stays behind a compile-time feature and needs a magics comparison
  before shipping (D-2, D-7).
- No allocation anywhere in the search path (D-15).
- Perft comes before any search, and under D-12 it is self-consistent rather than independent — the
  `derived.db` legality differential is what makes it an oracle again (D-40).

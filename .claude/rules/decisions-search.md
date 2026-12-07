---
paths:
  - "crates/voyager/src/search/**/*.rs"
---

# Search decisions

Settled in `docs/decisions/` — D-16 (negamax alpha-beta), D-17 (PVS, fail-soft), D-18 (iterative
deepening, triangular PV), D-19 (transposition table), D-20 (quiescence), D-21 (move ordering), D-22
(selectivity, one SPRT at a time), D-23 (repetition), D-24 (state ownership for Lazy SMP), D-31
(time management), D-39 (`bench` and `info`), D-25 (the accumulator stack search owns), D-46
(strength limiting).

Binding here (full list in `docs/decisions/INVARIANTS.md`):

- The TT bound flag is derived at a **single store site** from the original window — this is what stops
  a pruned score being stored as a genuine bound (D-17, D-22). `TranspositionTable::store` takes
  `alpha` and `beta`, never a bound, and derives it itself: keep it that way.
- Every TT move is validated by `is_pseudo_legal` before it is played (D-19). `TtHit`'s move is
  private, and `TtHit::best_move(&Position)` is the only way to read it. `is_legal` still follows.
- Mate scores are ply-adjusted on store *and* probe; the tablebase band is exempt (D-19, D-26, D-33).
- The abort flag is checked **before a TT store**, not only at the return (D-31).
- Every draw return goes through `draw_score(ply)`, whose v1 value is exactly 0 (D-23, D-30).
- No global mutable state: the TT is the only shared search data, the stop flag and the helpers'
  published node counts the only shared control state, everything else is per-thread heap
  `ThreadData` — including the PV table, which never sits on the search stack (D-24, D-18).
- Lazy SMP (`search::smp`): only the main thread keeps time, reports and picks `bestmove`;
  helpers stop on the stop flag. `Threads=1` must stay the single-threaded `search` path, so
  `bench` (single-threaded by definition, D-39) is untouched by anything SMP does.
- D-33's KPK bitbase (`search::kpk`) cuts **draws only**: a drawn KPK node below the root returns
  `draw_score`, a won one is searched. A win in the tablebase band would outrank the net's eval
  after promotion and stop the pawn promoting. `kpk.bin` is `examples/kpk_gen.rs`'s output, never
  hand-edited; a test regenerates and compares.
- D-33's Syzygy tables (`search::syzygy`, `pyrrhic-rs`) arrive through `Shared::syzygy` and are
  shared **by reference only**: the crate allows one open set per process and refuses its root
  (DTZ) probe once its handle is cloned. WDL is probed in negamax below the root at halfmove 0,
  never in quiescence; a covered root plays its DTZ move without searching. `bench` passes `None`.
- The NNUE accumulator stack lives in `ThreadData`. Search advances it next to `make_move` and pops
  it next to `unmake_move`; `Undo` never carries it (D-9, D-25).
- Search arithmetic is `i32`, storage `i16` (D-26).
- Move lists are per ply in `ThreadData`, with a parallel array of packed `i64` keys
  (`key × 256 + (255 − index)`, so the maximum is unique and ties go to the earliest generated);
  nothing is zeroed per node (D-15). Outside check a node generates in D-14's stages: the table
  move first, then `ordering::stage_tacticals` (tacticals plus the quiet table move and killers),
  then `stage_quiets` only when the picker reaches the quiet band. The sequence must equal the
  bulk path's exactly (INVARIANT 11): `ordering`'s corpus differential checks it, and `bench`
  must not move.
- The table's buckets are `voyager_sys::CacheLines`, and `play` prefetches the child's bucket as
  the move is made (D-19, INVARIANT 1). No `unsafe` in this module: it goes in `voyager-sys`.
- The `stats` feature's counters (`search::stats`, D-39) are **write-only** (INVARIANT 40):
  nothing in the search may read them, so a `stats` build's `bench` equals the release build's,
  which CI checks. Without the feature `Stats` is zero-sized and every call compiles away. A
  search-block patch adds the counters it needs in its own commit.
- D-46's strength search (`search::strength`, switched on by `Limits::strength`) clears the table
  and `ThreadData` it is given, runs single-threaded without tablebases, scores each root move
  statically at depth 0, then gives every root move the full window, and discards an aborted
  iteration whole. Its move depends only on the last completed iteration's root scores, the seed
  and the root key (INVARIANT 41), which is what lets one logged search predict every smaller
  budget. Keep anything that would break that (state that survives the clear, a libm call in the
  draw, a partial iteration's scores) out of it. With `strength: None` nothing changes: `bench`
  is the check. The strength root is `score_root`, and `root()` holds no strength code; the
  root-score buffers sit behind a `Box` in `ThreadData`. Test 106 failed its nonreg with both
  inline and test 107 passed once they moved out. The cause wasn't confirmed, but keep them out.
  A rated level first asks `strength::book` (D-46's and D-32's 2026-12-06 amendments), in
  `answer_from_tables`: a book move is drawn by the same seed and key and searches nothing.
  `book.bin` is `tools/strength/book.py`'s output, never hand-edited; nothing at full strength
  reads it.
- A selectivity change is one patch and one SPRT (D-22). The `baseline-unpruned` tag is the
  pre-selectivity engine the stage-6 gains were measured from.

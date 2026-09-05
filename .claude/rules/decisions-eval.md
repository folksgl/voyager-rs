---
paths:
  - "crates/voyager/src/eval/**/*.rs"
---

# Evaluation decisions

Settled in `docs/decisions/` — D-25 (HCE as a concrete function; NNUE is phase two), D-26 (`Score`
units, sentinels, tapering), D-27 (pawn hash only), D-28 (symmetry), D-29 (tuning and its data), D-30
(draw scoring), D-43 (the corpus).

Binding here (full list in `docs/decisions/INVARIANTS.md`; the sentinel layout is in
`docs/decisions/CONSTANTS.md`):

- `evaluate` is a concrete function — no trait, no `dyn` at the call site (D-25).
- `eval(pos) == -eval(mirror(pos))` exactly, tested over the `derived.db` corpus (D-28).
- Contempt never enters the evaluation; it belongs at `draw_score(ply)` (D-28, D-30).
- Only pure functions of the pawn structure may be cached under the pawn key; the pawn hash is
  per-thread (D-27).
- Phase is derived from the incremental material counts, never stored (D-10, D-26).
- Tuned weights ship as generated `const` tables inside the `bench` signature — so a retuned weight is
  a functional change and needs an SPRT (D-29, D-41).

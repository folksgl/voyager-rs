---
paths:
  - "crates/voyager/src/eval/**/*.rs"
---

# Evaluation decisions

Settled in `docs/decisions/` — D-25 (NNUE in v1: the net and its inference crate come from a
separate project; Voyager owns the accumulator stack and a concrete `evaluate`), D-26 (one
centipawn value, sentinels, the clamp), D-27 (no eval cache), D-28 (symmetry), D-29 (SPSA only; no
eval tuning here), D-30 (draw scoring), D-43 (the corpus).

Binding here (full list in `docs/decisions/INVARIANTS.md`; the sentinel layout is in
`docs/decisions/CONSTANTS.md`):

- `evaluate` is a concrete function — no trait, no `dyn` at the call site (D-25).
- Never reimplement the net's arithmetic, feature indexing or output scale: call the inference
  crate. Voyager decides only *which* features change and *when* to refresh (D-25).
- The accumulator stack is per-thread in `ThreadData`; `Position` and `Undo` never carry eval state.
  Every incremental update is checked against a full refresh under `debug_assert!` (D-9, D-24, D-25).
- `evaluate`'s result is clamped strictly inside the normal-eval band (D-26).
- Updates are **eager**: `play` updates both perspectives beside `make_move`. Lazy updates measured
  11% more cycles, because the eager update hides the child's table prefetch (D-25). King-bucket
  refreshes go through `RefreshCache`, which is bit-identical to a full refresh (D-25). Kernel
  speed (the fixed-count update, SIMD) is the crate's: change it in `nnue/`, then move the `rev`.
- `eval(pos) == eval(mirror(pos))` exactly (side-to-move relative; `mirror()` swaps the side to move), tested over D-43's position corpus (D-28).
- Contempt never enters the evaluation; it belongs at `draw_score(ply)` (D-28, D-30).
- The net is embedded with `include_bytes!`, hash-checked, with provenance committed beside it. A new
  net or inference crate version is a functional change and needs an SPRT (D-4, D-39, D-41).

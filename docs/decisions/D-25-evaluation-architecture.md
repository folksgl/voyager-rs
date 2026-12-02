---
id: D-25
title: Evaluation architecture
group: E
group_name: Evaluation
hard_to_reverse: true
status: settled
decided: 2026-09-04
departs_from_recommendation: true
ratifies_existing_code: false
amends:
- D-1
- D-2
- D-4
- D-5
- D-9
- D-10
- D-24
- D-26
- D-27
- D-29
- D-36
- D-39
- D-42
- D-43
one_line: NNUE in v1, trained in a separate project and inferred by its crate; Voyager owns the per-thread accumulator stack and a concrete evaluate call
depends_on:
- D-1
- D-2
- D-4
- D-6
- D-9
- D-20
- D-24
constrains:
- D-29
- D-27
- D-24
- D-2
refs:
- Evaluation.md
- Evaluation_Function.md
- Evaluation_Philosophy.md
- NNUE.md
- Neural_Networks.md
- Automated_Tuning.md
---

## Decision

**NNUE is v1's evaluation.** The net is trained, quantized and optimized in a **separate project**,
which also publishes the **inference crate**. Voyager links that crate as an ordinary dependency and
consumes the finished net. There is no hand-crafted evaluation.

The work is split along one line: **the arithmetic belongs to the net, and the update policy
belongs to the engine.**

- **The inference crate owns:**
  - the net format and its version check;
  - quantization;
  - the SIMD kernels and every `unsafe` they need;
  - the feature-index function;
  - the scale from net output to centipawns.

  Its API takes plain types only (a network built from bytes, an accumulator, refresh/add/sub over
  feature indices, a forward pass returning an integer). It never sees a Voyager type, and it never
  depends on Voyager.
- **Voyager owns:**
  - the **accumulator stack**, one entry per ply, in D-24's per-thread `ThreadData`;
  - turning a move into feature changes: castling, en passant, promotion, and a full refresh when a
    king crosses a bucket boundary;
  - the refresh policy;
  - a `debug_assert!` that the incremental accumulator equals a full refresh;
  - the committed net file, embedded with `include_bytes!` and recorded under D-4's provenance rule.

`evaluate` stays a **concrete function**, with no trait, no `dyn` and no indirection at the call
site (see INVARIANTS). It reads the position and the current ply's accumulator and returns one
centipawn value (D-26).

## Amendment

**Amended 2026-10-02.** The original decision was a hand-crafted evaluation for v1, with NNUE as
phase two needing only a per-ply accumulator slot. It rejected "NNUE in v1" for a single reason:
training needs data that only a working engine produces. **That premise no longer holds.** Training
now happens outside this repository, in a project with its own data pipeline. This reason is a
premise change, not an SPRT (D-41) or a profile (D-44). It is recorded as the stated reason the
INDEX requires.

The amendment also fixes a contradiction this record shared with D-9. D-9 placed the accumulator
"as a field on `Undo`, with no change to either signature", while this record placed it in
`ThreadData`. `ThreadData` is correct. `Undo` lives in `movegen` and is pinned at 32 bytes or less,
while an accumulator is about a kilobyte per ply and its update needs the net's weights, which
`movegen` cannot reach without inverting the module layering.

Records amended to match: D-1, D-2, D-4, D-5, D-9, D-10, D-24, D-26, D-27, D-29, D-36, D-39, D-42,
D-43.

**Amended 2026-12-02: king buckets (arch 2) are allowed under the same split.**
- The net project is building arch 2, crate 0.2.0 (`nnue/docs/PLAN-nnue-strength.md` §7.4, N5a).
  Arch 1's 768 mirrored inputs gain 8 king buckets on the mirrored half-board. The accumulator
  stays 512 wide, and the net file grows from about 0.8 MB to 6.3 MB.
- The interface doesn't change. `feature_index` and `needs_refresh` already take the king square
  and the move; `needs_refresh` becomes true on bucket changes as well as mirror flips.
  `requirements-nnue.md` §10 records both architectures.
- **Voyager's side** is still the refresh policy:
  - it refreshes the perspective `needs_refresh` names, as it does now;
  - if refreshes cost more than about 3% of search cycles, it may add a per-thread refresh cache
    (a "Finny table") in `ThreadData`.
- **The reason** is the plan's case for king-relative inputs, and nothing has been measured yet.
  The record stands as written until an arch-2 net passes its SPRT (D-41). Moving Voyager's
  `voyager-nnue` rev to 0.2.0 and swapping in the arch-2 net is one functional change with one
  `bench` (D-39). Crate 0.2.0 loads arch-1 nets bit-identically, so the rev can move without the
  net changing.

**Measured 2026-12-02 (N5a.5, net `k1m-80`): the refresh cache is added.**
- **The profile.** On `bench`, refreshes took 6.8% of cycles with arch 2, against 1.0% for arch 1's
  `v2m-60`. That is over the 3% line, so the cache is added: `eval::RefreshCache`, one per thread
  in `ThreadData`, with 16 slots per perspective (8 buckets on each side of the mirror line).
- **How it works.** A refresh starts from its slot's last accumulator and applies the pieces that
  differ: 5.7 rows on average over `bench`'s 536,522 refreshes, against about 25 from scratch. The
  crate's i16 arithmetic wraps, so the result is bit-identical. `bench` doesn't move, and the
  existing `debug_assert!` against a full refresh checks every cached refresh.
- **What it saves, and what it doesn't.** It cuts refreshes to 4.3% of cycles (frame-pointer
  profile) and `bench`'s instructions by 2.9%. What remains is the fixed cost of each refresh,
  chiefly copying three 1 KB accumulators and loading rows of a bucket that isn't in cache.
  **Wall-clock time doesn't improve:** D-44's ABBA against the same net without the cache says
  "not faster" (0.992×, 7 pairs). The cache adds a second call site for the crate's
  `update_from`, and rustc stops inlining it into `play`, which costs about what the cache saves.
  A version with one call site for both cases measured worse (+0.9% instructions), so it wasn't
  kept. The cache stays because it passed with the net (tests 74 and 75) and cuts the memory
  traffic of each refresh. A later change that removes it, or makes it pay, is a speedup and
  needs its own ABBA.
- **The cost.** `bench` runs at 2.25M nodes/s with `k1m-80`, against 2.44M with `v2m-60`
  (−7.9%), and the binary grows by the net's 5.5 MB. The net gained +76.9 at STC and +59.0 at LTC
  anyway.
- **What's next.** The plan's next lever, if refreshes come to cost strength, is the `k4`
  layout, which has fewer rank-1 buckets.

**Measured 2026-12-02 (crate `78d1deb`, net `k1m-80`): a move's update runs a kernel compiled for
its row counts.** The crate's kernels take their rows as a slice or as an array, and `update_from`
passes arrays for the lists a move produces: one added row and one or two removed, or two of each
for castling. Each path then compiles an unrolled loop with every row's pointer in a register,
instead of a loop over a 32-slot batch; refreshes and longer lists keep the batched loop. The
output is unchanged on every path (the crate's tests compare the fixed counts with the scalar
kernel), so the crate stays 0.2.0 and `bench` doesn't move. In Voyager: 1.177× faster on D-44's
protocol (9 of 9 pairs), instructions −39.8%, cycles −15.8%. The speed track made the change in
the crate, by the user's decision of 2026-12-02.

**Measured 2026-12-02 (arch 1, net `v1a-30`): updates stay eager.** The speed track tried lazy updates: a
child's entry records only the move's feature changes, and is filled when its ply evaluates, from
the nearest filled entry above it (branch `speed/lazy-acc`). The kernels wrap in `i16`, so the result
is bit-identical, and `bench` didn't change. It ran 7.05% fewer instructions, since a node the
transposition table cuts never updates, but took 11% more cycles (pinned, five interleaved runs). The
eager update runs while the child's table bucket, prefetched as the move is made (D-19), is still
in flight. Done lazily, the child first waits for the probe and then updates. Prefetching from a
predicted key before the move is made cut the loss to 7%. Lazy updates pay only once something
else hides the probe.

## Departure

Keeping `evaluate` free of a trait boundary still departs from the recommendation. A `dyn` boundary
costs an indirect call at the leaf of every search path, the single hottest call in the engine, in a
build that has exactly one implementation to dispatch to. If two implementations ever have to coexist
in one binary, a monomorphized generic gives the same structure at no runtime cost, and that is the
change to make then.

## Why

- **The split puts each concern next to what it depends on.** The format and quantization are fixed
  at export time by the trainer, which needs a quantized forward pass anyway to check exported nets
  against the float model. Two implementations of one format in two repositories drift apart.
  Turning a move into feature changes needs `Position`, `Move` and the mailbox, and an external crate
  could only reach those by depending on Voyager, which would make a cycle.
- **`unsafe` stays out of the workspace.** AVX2 kernels need `unsafe`. Because they live in the
  inference crate, INVARIANT 1's workspace-wide `forbid` holds without an opt-out leaf crate. D-2's
  AVX2 baseline still matters: the inference crate is compiled for it.
- **The accumulator belongs to the search thread.** It changes on every move, it is per-thread state
  under D-24's Lazy SMP rules, and a per-ply stack makes unmake a pointer decrement rather than an
  inverse update.
- **One debugging seam.** An evaluation bug may come from either side. Voyager's "incremental equals
  refresh" check and the net project's "quantized equals float" check together say which side it is
  on.
- **Per D-4**, Stockfish-lineage nets and trainer outputs remain unusable. The shipped net is the
  net project's own, and its provenance is committed beside it.

## Rejected

- **A hand-crafted evaluation for v1** (the original decision): debuggable and tunable by Texel, and
  made unnecessary once the net arrives already trained.
- **All inference in Voyager**, with the net project exporting only a file format: it would
  duplicate the format and the quantized arithmetic, and it would bring `unsafe` SIMD into the
  workspace.
- **All inference in the net project, including accumulator storage and updates**: the crate would
  need a callback or trait interface rich enough to see moves without depending on Voyager, and it
  would own per-thread search state that D-24 assigns to `ThreadData`.
- **The accumulator on `Undo`** (D-9's earlier wording): too large for a 32-byte token, and it
  breaks layering.
- **The eval behind a `dyn` trait** (the recommendation): runtime switchability v1 has no use for,
  paid for at the hottest call site in the engine.

## Constrains

D-29 shrinks to SPSA only, D-27 drops the pawn hash, D-26 drops tapering, and `ThreadData` gains the
accumulator stack (D-24). Changing the net or the inference crate's version changes `bench`, so it
is a functional change that needs an SPRT (D-39, D-41).

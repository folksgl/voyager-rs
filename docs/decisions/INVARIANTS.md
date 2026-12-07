# Voyager invariants

Rules the code must obey, each owned by a settled decision. A rule appears here **once** — its
record states the decision and the reasoning, this file states the obligation. Breaking one is not a
style question: most of these exist because the failure they prevent is silent.

Read this with [CONSTANTS.md](CONSTANTS.md) (the fixed numbers) and [INDEX.md](INDEX.md) (what each
decision is). Changing a rule means amending its record, with a stated reason — an SPRT result
(D-41) or a profile (D-44).

## Workspace and build

1. `unsafe_code = "forbid"` is workspace-wide and covers the whole engine crate. The allowlist has
   one member, `crates/voyager-sys` (2026-12-02): the transposition table's cache prefetch and its
   huge-page memory, which safe Rust can't express. It opts out of `[lints] workspace = true`,
   declares its own table with `deny` locally and allows `unsafe` item by item. `forbid` outranks
   any inner `allow`, so the opt-out is the only route. It stays a leaf, with no engine dependency
   and no chess logic. Any other hot path that genuinely needs `unsafe` (unchecked magic-table
   indexing is the remaining candidate) goes into a leaf like it, with a profile as the reason,
   never into `crates/voyager`. Every `unsafe` block carries a `// SAFETY:` comment naming the
   invariant it relies on. (D-2, D-5, D-19)
2. `PEXT` is never the default sliding-attack path; it stays behind a compile-time feature, and any
   `PEXT` path needs a magic-bitboard comparison before it ships — the Zen 3 development machine
   would hide a Zen 1–2 regression. (D-2, D-7)
3. Layering stays one-way and acyclic, at both levels. Across packages: `crates/voyager` depends on
   no workspace package; tool packages depend on it and never on each other. Inside it: `board`
   depends on nothing above it, `movegen` on `board`, `eval` on both, `search` on all three,
   `control` (game state, options, the search lifecycle) on everything;
   `notation` and `uci` are codecs, and `uci::resolve` reads `movegen` as D-38 places it. The
   **binary target** is the only place that owns I/O —
   `std::io` appears in `crates/voyager/src/main.rs` and nowhere else under `src/`, which CI greps
   for. A new *package* is warranted only by dependencies the engine must not link. (D-5)
4. `lto = "thin"` with `codegen-units = 1` stays on in the release and bench profiles for build
   quality and for the tool packages. It is **not** what makes the engine's hot calls inline —
   under D-5 those are intra-crate and inline unconditionally. Nothing about correctness or the
   `bench` signature rests on this setting. (D-5) The same holds for profile-guided optimization,
   which OpenBench's and the release builds use (`tools/release/pgo.py`): `bench` is identical
   with and without it. (D-2)
5. Never copy source code, magic tables, tuned parameter sets, opening books, or neural nets from
   another engine; read and reimplement instead. The vendored Stockfish is a GPLv3 **test fixture** —
   never linked into Voyager, never bundled with a release. (D-4)
6. No GPL-3.0 dependency may enter a distributed binary. Attribution does not discharge copyleft.
   CI enforces it: `tools/release/notices.py --check` fails on any `Cargo.lock` package whose
   licence leaves its permissive allowlist. (D-33, D-45)

## Board and move generation

7. No raw `<<8` (or any bare direction shift) appears outside the single module of named shift
   helpers. `Bitboard`'s field is private — go through `bits()` / `from_bits()` — so a bare shift
   has to be written on a `u64` that was deliberately unwrapped. CI greps for it, in the style of
   INVARIANT 3. The grep covers the multi-square offsets (6, 7, 8, 9, 10, 15, 17) and **cannot**
   cover the ±1 east/west shifts without unacceptable false positives, so those stay
   review-enforced. (D-8)
8. Every incrementally maintained field carries a `debug_assert!` that recomputes it from scratch,
   enabled in perft and test builds. `Position`'s bitboards and mailbox stay private to
   `board::position`, and construction and mutation (`empty`, `put`, the setters,
   the legality checks) stay `pub(crate)` — the public surface is the read accessors, so nothing
   outside the crate can desynchronize the redundant representation. (D-6, D-10, D-5)
9. The en-passant file is hashed into the Zobrist key **only when a pseudo-legal en-passant capture
   actually exists**. Hashing it unconditionally silently loses every transposition between
   otherwise-identical positions. (D-11)
10. `nodes` counts positions actually searched — moves that passed `is_legal` — never pseudo-legal
    moves the picker iterated past. (D-12, D-39)
11. The staged move picker must yield **exactly** the sequence the bulk path yields (generate, score,
    sort fully, apply the same `is_legal` filter), so swapping it in leaves the `bench` node count
    byte-identical. Because incremental selection sort is not stable, the ordering key must be a
    **total** order — ties broken by the move's own value or its generated index. Both paths read
    butterfly history for the quiets at the same moment: when the search first reaches the band
    below the killers, not at node entry (amended 2026-11-27). Since 2026-12-02 the main search
    is staged outside check: the quiets are generated at that moment, and a differential test
    holds the sequence to the full list's. (D-14)
12. Evasion generation is verified by set equality, not count equality: for every in-check position,
    evasions filtered by `is_legal` must equal full generation filtered by `is_legal` as a **set**.
    (D-20, D-40)

## Search

13. The transposition-table bound flag is derived at a **single store site**, from comparing the
    returned score against the original window — never set independently at each return path. This is
    what makes it structurally impossible for a pruned score (null-move, futility, reverse futility)
    to be stored as a genuine bound. (D-17, D-22)
14. The triangular PV table lives in heap-allocated `ThreadData`, never on the search stack. (D-18,
    D-24)
15. Every transposition-table move is validated by `movegen::is_pseudo_legal(&Position, Move)` — a
    free function, because `Move` is a `movegen` type and a `board` method taking one would invert
    the layering in INVARIANT 3 — before it is played, followed by the normal `is_legal` test. Two positions sharing a 64-bit Zobrist key are
    indistinguishable to the table, and under D-12 there is no generated list to check membership
    against. (D-19)
16. Mate scores are adjusted by ply on **both** store and probe; the tablebase band is **exempt** from
    that adjustment, because a tablebase win is not a distance to mate. (D-19, D-26, D-33)
17. Late move pruning counts moves that **passed `is_legal`**, not moves the picker iterated past, or
    the tuned thresholds stop meaning what they were tuned to mean. (D-12, D-22)
18. Every draw return — fifty-move, repetition, stalemate, insufficient material — goes through the
    single `draw_score(ply)` function, never a hardcoded zero. Its v1 value is exactly 0, which
    `bench` reproducibility requires. (D-23, D-30, D-39)
19. **No global mutable state anywhere.** The transposition table, and the Syzygy tables when
    `SyzygyPath` opens any, are the only *search data* shared between threads; both are shared by
    reference, and the tablebase handle is never cloned. The only shared *control* state is D-37's
    `AtomicBool` stop flag and the helpers' published node and tablebase-hit counts, which each
    thread writes only for itself and only the main thread reads. Everything else lives in
    per-thread, heap-allocated `ThreadData`. The tablebase prober keeps process-wide state of its own
    behind its safe wrapper, which is why one set of tables is open at a time (D-33). (D-24, D-33)
20. No allocation anywhere in the search. Move lists are fixed-size arrays, one per ply, allocated
    with the thread in its heap `ThreadData` (D-15, amended 2026-12-02).
21. Spawned search threads set `stack_size` explicitly — Rust's 2 MiB default is not a budget to
    inherit silently. (D-15, D-24)
22. A single shared gravity-bounded `history_bonus(depth)` performs every history update, so one scale
    governs every table. Butterfly history is indexed `[side][from][to]`; continuation history, when
    it arrives, is `[piece][to]` indexed by the previous move's `[piece][to]`. Ordering reads the
    moving piece from the mailbox, because a 16-bit `Move` does not carry it. (D-13, D-21)

## Evaluation

23. `evaluate` is a concrete function — no trait, no `dyn`, no indirection at the eval call site.
    (D-25)
24. Search arithmetic is `i32`; scores are stored as `i16`. Intermediate expressions such as
    `alpha + margin` overflow 16 bits once SPSA tunes a margin upward. (D-26)
25. The NNUE accumulator stack is per-thread, in `ThreadData`, one entry per ply. `Undo` and
    `Position` never carry evaluation state. Every incremental accumulator update is checked against
    a full refresh under `debug_assert!`. (D-9, D-24, D-25)
26. `eval(pos) == eval(mirror(pos))` exactly (scores are side-to-move relative and `mirror()` swaps the side to move), enforced over D-43's position corpus. `Position::mirror()`
    must also swap castling rights between sides and flip the en passant square consistently with the
    side to move — a mirror that only moves pieces makes the test weaker than it looks. (D-28, D-43)
27. Contempt never enters the evaluation; it is applied only at `draw_score(ply)`. (D-28, D-30)
28. The shipped net is a committed file embedded with `include_bytes!`, checked against its
    recorded hash, and inside the `bench` signature, along with the exact-pinned inference crate
    version. There is no runtime net loading. Search parameters live in the runtime registry behind
    the `tune` feature. (D-25, D-29, D-36, D-39)

## Protocol, time, and process

29. The abort flag is checked **before a transposition-table store**, not only at the return. A score
    from a subtree abandoned mid-search is not a bound on anything, and storing it puts a fabricated
    bound into a table that survives the rest of the game. The partially completed iteration is
    discarded except for its root best move, and in a strength search, not even that. (D-31, D-46)
30. `ucinewgame` clears the transposition table and every history table. This is a correctness
    requirement: `bench` reproducibility (D-39) and SPRT independence (D-41) both rest on it. (D-34)
31. `tune` options must not appear in a release build's `uci` output — two builds advertising
    different option sets are two different engines to a harness. (D-36)
32. Exactly one `bestmove` follows every `go`, and `quit` cannot deadlock against a running search.
    **`go perft <depth>` is the one exception** — D-35's single sanctioned extension is not a search
    and returns no `bestmove`. (D-35, D-37, D-40)
33. Polling the stop flag every 1024 nodes may end a search *earlier*, but must never change *what is
    searched* at a fixed depth. (D-37, D-39)
34. Castling emits `e1g1` / `e1c1`, never `e1h1`; the FEN castling field is the standard `KQkq` form;
    SAN never appears on the protocol path. (D-3, D-38)
35. `bench` is the engine's functional signature: the committed `const` FEN list, at the fixed depth,
    single-threaded, with a cleared transposition table. Changing the set or the depth requires a
    version bump. (D-39, D-44)
36. **No functional patch merges without a passing SPRT.** The only exception is a bug fix proved
    correct by perft or the mirror test. A new net or inference crate version is functional. (D-41, D-25)
37. A speedup patch must leave the `bench` node count **byte-identical** and reduce median wall-clock
    time; if it changes the node count it is a functional change and needs an SPRT. (D-44, D-41)
38. No test-suite result may override an SPRT verdict. (D-42)
39. The position corpus is generated, never edited. Regenerate it with
    `../training/position_corpus/build.py`, and commit the sample whole when it changes; never patch
    a row by hand, because a hand-fixed row is a test that agrees with whatever the fixer believed.
    Only tests read it; the engine never does. (`derived.db` and `chess_analysis.db`, which this
    rule used to protect, no longer exist.) (D-43)
40. Search statistics are write-only. The `stats` feature's counters (`search::stats`) never feed
    back into the search, so a `stats` build searches exactly the release build's tree and its
    `bench` prints the same `Nodes searched`: CI builds both and compares. Without the feature
    they compile to nothing, a zero-sized `Stats`, and no release or OpenBench build enables
    it. (D-39)
41. A strength search (D-46) clears the transposition table and thread data it is given, runs
    single-threaded and without tablebases, gives every root move the full window, and plays a move
    that depends only on the root scores of its last completed iteration (depth 0, its static
    scores, always completes), the game's seed and the root's key. Its draw uses no platform `exp`
    or other libm function, so native and WebAssembly builds pick the same move. A level whose
    settings name a book rating plays from `strength::book` while the root is in it, drawn by the
    same seed and key, without searching; nothing else reads the book. With `Limits::strength` at
    `None` the search is unchanged and `bench` with it. (D-46, D-39, D-32)

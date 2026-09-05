# Voyager Chess Engine — Key Pre-Development Decisions

Forty-five decisions that should be settled _before_ the bulk of engine coding, because each
one is a genuine fork in the road: choosing it late means rewriting move generation, the
search, the evaluation, or the test harness rather than extending them.

**Status: 45 settled, 0 open.** Every decision in this document has been made. Sections A through
H each carry a condensed **Decision** — the choice, any departure it makes, and the cost it accepts
— plus a **Reference**; the full reasoning, the alternatives that were rejected, and what each one
constrains live in [`voyager-architecture-and-design.md`](voyager-architecture-and-design.md),
which is the document to read first.

**What this file is now.** It is the archive of the forty-five forks in the road: what was chosen,
what it departs from, and what it costs. It is no longer a work queue. Read an entry here for that
compressed statement, and read the matching architecture entry for *why the alternatives lost*.
Reopening a decision requires a stated reason — in practice an SPRT result or a profile, not an
argument — and means amending this **Decision:** line and the architecture entry in the same
change.

**Scope note, now historical.** The open entries were written greenfield — they did not assume or
defend anything already in `voyager-rs/`. Groups A and B were reconciled against the tree, and four
of their decisions (D-3's castling representation, D-5's crate layout, D-6's board representation,
D-8's square mapping) deliberately ratified what was already there. Groups C, D and E were
greenfield in the full sense. Group G ratifies again — D-35 the UCI-only command surface in
`crates/uci`, D-38 the FEN and EPD I/O in `crates/fen` — and Group F and Group H describe work that
does not exist yet.

**What is binding.** D-1 chose a competitive engine, which makes this document binding rather than
advisory: no functional patch merges without the SPRT it prescribes (D-41), and `bench` node count
is the engine's functional signature (D-39). The build order is at the end, under _Decision order_;
the things deliberately left undecided are under _Deliberately deferred_, and they should not be
argued about until the engine plays and can be measured.

Wiki links point into `chessprogramming-org-reference-data/markdown/`. That content is
CC BY-SA 3.0 — see [ATTRIBUTION.md](chessprogramming-org-reference-data/ATTRIBUTION.md).

---

## A. Project scope and ground rules — SETTLED

Decided 2026-09-04. Reasoning, rejected alternatives, and downstream consequences are in
[`voyager-architecture-and-design.md`](voyager-architecture-and-design.md).

### D-1. Target strength and purpose

**Decision:** Competitive, staged — v1 ≈ 2000 Elo single-threaded HCE, v2 NNUE + Lazy SMP.

**Reference:** [Getting Started](chessprogramming-org-reference-data/markdown/Getting_Started.md), [Playing Strength](chessprogramming-org-reference-data/markdown/Playing_Strength.md)

### D-2. Language, toolchain, and CPU baseline — _hard to reverse_

**Decision:** Rust (stable, edition 2024), baseline `x86-64-v3` (AVX2/BMI2 assumed; no `v2` build) with an optional `v4` build and no runtime dispatch in v1 — _a deliberate departure from the originally recommended `v2` baseline._ `PEXT` still stays a compile-time alternative to magics, since Zen 1–2 are v3 parts with slow `PEXT`. Unsafe stays workspace-`forbid`; only a named allowlist of crates opts out, each use carrying a `// SAFETY:` comment. _Amended 2026-09-04 by D-19:_ the policy is unchanged, but the expected membership narrows — D-19 implements the lockless transposition table in safe Rust, so the TT is **not** an allowlist site and the expected list is attack-table indexing (and only as a D-44 speedup, not by necessity) and D-25's SIMD inference.

**Reference:** [Rust](chessprogramming-org-reference-data/markdown/Rust.md), [SIMD and SWAR Techniques](chessprogramming-org-reference-data/markdown/SIMD_and_SWAR_Techniques.md), [Optimization](chessprogramming-org-reference-data/markdown/Optimization.md), [Avoiding Branches](chessprogramming-org-reference-data/markdown/Avoiding_Branches.md), [BitScan](chessprogramming-org-reference-data/markdown/BitScan.md)

### D-3. Rules scope and which draw rules live in the engine — _hard to reverse_

**Decision:** **Standard chess only** — _a deliberate departure from this document's original recommendation of a Chess960-capable representation._ Castling hardcoded to E1/G1/C1, the 4-bit `CastlingRights` encoding stands; this moves D-13 to king-to-G1, drops X-FEN parsing from D-38, `UCI_Chess960` from D-36, and Chess960 perft from D-40. Draw handling as recommended: fifty-move, twofold repetition in search, true threefold at the root, and insufficient material all adjudicated in-engine; stalemate is not a fourth rule to track — it falls out of move generation — but its return joins them at D-30's single `draw_score(ply)` site.

**Reference:** [Castling Rights](chessprogramming-org-reference-data/markdown/Castling_Rights.md), [Chess960 Perft Results](chessprogramming-org-reference-data/markdown/Chess960_Perft_Results.md), [Fifty-move Rule](chessprogramming-org-reference-data/markdown/Fifty-move_Rule.md), [Repetitions](chessprogramming-org-reference-data/markdown/Repetitions.md), [Draw](chessprogramming-org-reference-data/markdown/Draw.md)

### D-4. License and originality policy

**Decision:** MIT OR Apache-2.0 dual, with the read-and-reimplement rule and in-repo provenance for any net, book, or tuned parameter set. Vendored Stockfish is a GPLv3 test fixture only.

**Reference:** [Getting Started](chessprogramming-org-reference-data/markdown/Getting_Started.md)

### D-5. Module boundaries and crate layout

**Decision:** **Keep the existing five crates** (`core`, `bitboard`, `fen`, `uci`, `engine`) — _a deliberate departure from this document's original recommendation of a `voyager-core` + `voyager-uci` split._ The one-way acyclic graph and per-crate rules already exist and work; cross-crate inlining relies on the workspace `lto = "thin"`. `movegen`, `eval`, and `search` join the same graph as they land. Consolidation stays available if a boundary blocks an optimization.

**Reference:** [Hiding the Implementation](chessprogramming-org-reference-data/markdown/Hiding_the_Implementation.md), [Design Principles](chessprogramming-org-reference-data/markdown/Design_Principles.md)

---

## B. Board representation — SETTLED

Decided 2026-09-04, reconciled against the existing `voyager-rs/` tree. Reasoning,
rejected alternatives, and downstream consequences are in
[`voyager-architecture-and-design.md`](voyager-architecture-and-design.md).

### D-6. Core board representation — _hard to reverse_

**Decision:** Bitboards **plus** a redundant `[Option<Piece>; 64]` mailbox and per-color occupancy; the existing eight-board layout (two color boards, six colorless piece-kind boards) stands. The packed `[u8; 64]` mailbox is a known optimization parked on D-44, not rejected — it sits behind `piece_at`/`put` and does not move the `bench` signature, so a profile decides it.

**Reference:** [Board Representation](chessprogramming-org-reference-data/markdown/Board_Representation.md), [Bitboards](chessprogramming-org-reference-data/markdown/Bitboards.md), [Mailbox](chessprogramming-org-reference-data/markdown/Mailbox.md), [10x12 Board](chessprogramming-org-reference-data/markdown/10x12_Board.md), [0x88](chessprogramming-org-reference-data/markdown/0x88.md), [8x8 Board](chessprogramming-org-reference-data/markdown/8x8_Board.md), [Quad-Bitboards](chessprogramming-org-reference-data/markdown/Quad-Bitboards.md)

### D-7. Sliding-piece attack generation — _hard to reverse_

**Decision:** Classical ray-walk first, kept **permanently** as a perft oracle (D-40); **fancy magic bitboards** as the shipped path behind the same trait; `PEXT` behind a compile-time feature that is never the default, because Zen 1–2 are `x86-64-v3` parts with microcoded `PEXT` (per D-2). Magic constants are checked in as literals and verified by a test against the ray-walk; the ~840 KiB of attack tables are built from them by `const fn` at compile time. No magic search at startup, and no `build.rs`.

**Reference:** [Magic Bitboards](chessprogramming-org-reference-data/markdown/Magic_Bitboards.md), [Best Magics so far](chessprogramming-org-reference-data/markdown/Best_Magics_so_far.md), [Looking for Magics](chessprogramming-org-reference-data/markdown/Looking_for_Magics.md), [Kindergarten Bitboards](chessprogramming-org-reference-data/markdown/Kindergarten_Bitboards.md), [Hyperbola Quintessence](chessprogramming-org-reference-data/markdown/Hyperbola_Quintessence.md), [Classical Approach](chessprogramming-org-reference-data/markdown/Classical_Approach.md), [Kogge-Stone Algorithm](chessprogramming-org-reference-data/markdown/Kogge-Stone_Algorithm.md), [Space-Time Tradeoff](chessprogramming-org-reference-data/markdown/Space-Time_Tradeoff.md)

### D-8. Square mapping and bit ordering — _hard to reverse_

**Decision:** **LERF** — a1 = 0, h8 = 63, `sq = rank*8 + file`, north = `<<8` — behind the single `Square` newtype, with named direction-shift helpers so no raw `<<8` appears outside one module. Bitscans use `trailing_zeros`/`count_ones` on the D-2 baseline; De Bruijn stays a documented fallback rather than shipped code. Ratifies `crates/core/src/square.rs`.

**Reference:** [Square Mapping Considerations](chessprogramming-org-reference-data/markdown/Square_Mapping_Considerations.md), [BitScan](chessprogramming-org-reference-data/markdown/BitScan.md), [Little-endian](chessprogramming-org-reference-data/markdown/Little-endian.md), [De Bruijn Sequence](chessprogramming-org-reference-data/markdown/De_Bruijn_Sequence.md), [Bitboard Serialization](chessprogramming-org-reference-data/markdown/Bitboard_Serialization.md)

### D-9. Make/unmake vs. copy-make — _hard to reverse_

**Decision:** **Make/unmake** against one mutated `Position`, with an explicit `StateInfo` stack carrying the irreversible fields — castling rights, en-passant square, halfmove clock, the D-11 Zobrist keys, the captured piece, and the checkers/pin masks. Chosen for what copy-make costs once NNUE accumulators arrive (D-25), not for what it costs today.

**Reference:** [Make Move](chessprogramming-org-reference-data/markdown/Make_Move.md), [Unmake Move](chessprogramming-org-reference-data/markdown/Unmake_Move.md), [Copy-Make](chessprogramming-org-reference-data/markdown/Copy-Make.md), [Irreversible Moves](chessprogramming-org-reference-data/markdown/Irreversible_Moves.md), [Incremental Updates](chessprogramming-org-reference-data/markdown/Incremental_Updates.md)

### D-10. What is maintained incrementally

**Decision:** Incremental inside make/unmake: the main, pawn, and material Zobrist keys (D-11) and per-kind material counts. **Game phase is derived from those counts rather than stored**, and the **piece-square accumulator is deferred** to a profile (D-44) rather than shipped in v1 — _two deliberate departures from this document's original recommendation, which listed both among the incremental fields._ Check and pin masks stay per-node. Every incremental field carries a `debug_assert!` that recomputes it from scratch, enabled in perft and test builds.

**Reference:** [Incremental Updates](chessprogramming-org-reference-data/markdown/Incremental_Updates.md), [Zobrist Hashing](chessprogramming-org-reference-data/markdown/Zobrist_Hashing.md), [Material](chessprogramming-org-reference-data/markdown/Material.md), [Game Phases](chessprogramming-org-reference-data/markdown/Game_Phases.md)

### D-11. Zobrist key design — _hard to reverse_

**Decision:** Three 64-bit keys — **main, pawn, and material** — hashing piece-on-square, side to move, castling rights, and the en-passant **file only when a pseudo-legal en-passant capture actually exists**. The tables come from a fixed-seed `const fn` PRNG evaluated at compile time: no checked-in literals, no `build.rs`, and a `bench` signature that is reproducible across builds (D-39).

**Reference:** [Zobrist Hashing](chessprogramming-org-reference-data/markdown/Zobrist_Hashing.md), [Pseudorandom Number Generator](chessprogramming-org-reference-data/markdown/Pseudorandom_Number_Generator.md), [Pawn Hash Table](chessprogramming-org-reference-data/markdown/Pawn_Hash_Table.md), [Material Hash Table](chessprogramming-org-reference-data/markdown/Material_Hash_Table.md), [BCH Hashing](chessprogramming-org-reference-data/markdown/BCH_Hashing.md)

---

## C. Move generation and move representation — SETTLED

Decided 2026-09-04, greenfield — no `Move` type and no movegen crate exist yet, so nothing
here ratifies existing code. Reasoning, rejected alternatives, and downstream consequences are
in [`voyager-architecture-and-design.md`](voyager-architecture-and-design.md).

### D-12. Legal vs. pseudo-legal move generation — _hard to reverse_

**Decision:** **Pseudo-legal generation with a lazy `is_legal(m)` test**, applied as the move picker yields each move, so moves never reached after a beta cutoff are never verified — _a deliberate departure from this document's original recommendation of fully legal generation._ Checker and pin masks are still computed once per node (D-10), because the cheap legality test reads the same masks constrained generation would have read. En passant is special-cased: capturing it removes two pieces from one rank and can expose a horizontal discovered check that no pin mask predicts. The cost accepted is that perft applies the same filter the search does and therefore cannot catch a bug in it — which is why D-40's `derived.db` legal-move differential is required rather than optional.

**Reference:** [Legal Move](chessprogramming-org-reference-data/markdown/Legal_Move.md), [Pseudo-Legal Move](chessprogramming-org-reference-data/markdown/Pseudo-Legal_Move.md), [Move Generation](chessprogramming-org-reference-data/markdown/Move_Generation.md), [Checks and Pinned Pieces (Bitboards)](chessprogramming-org-reference-data/markdown/Checks_and_Pinned_Pieces_%28Bitboards%29.md), [Pin](chessprogramming-org-reference-data/markdown/Pin.md)

### D-13. Move encoding

**Decision:** Packed 16-bit `Move(u16)` — `from` (6 bits) | `to` (6 bits) | `flag` (4 bits) — with the standard flag layout: bit 3 marks a promotion, bit 2 marks a capture, and the low two bits carry the promotion piece, so `is_capture` and `is_promotion` are single-bit tests. Castling is encoded **king-to-G1/C1** (per D-3). `Move::NONE` is `Move(0)` — the a1→a1-quiet encoding, which movegen can never produce — rather than a `NonZeroU16` niche, so `Move::new` stays infallible and const-constructible. Ordering scores live in a parallel array, never in the move; the moving and captured pieces are one load from the D-6 mailbox.

**Reference:** [Encoding Moves](chessprogramming-org-reference-data/markdown/Encoding_Moves.md), [Moves](chessprogramming-org-reference-data/markdown/Moves.md), [Castling](chessprogramming-org-reference-data/markdown/Castling.md), [Promotions](chessprogramming-org-reference-data/markdown/Promotions.md)

### D-14. Bulk vs. staged move generation

**Decision:** A **bulk generator first** — D-40's perft needs one and comes before any search — then a **staged picker** with incremental selection sort, built on the same primitive generation functions, with the search loop written against the picker's iterator interface from the start. Two binding constraints: the picker yields **exactly** the sequence the bulk path yields — generate, score with D-21's scoring function, sort fully, apply the **same** `is_legal` filter — so swapping it in leaves the `bench` node count byte-identical and it lands as a D-44 speedup rather than a D-41 functional change, which requires the ordering key to be a **total** order since incremental selection sort is not stable; and a differential test asserts the picker's sequence equals that filtered, sorted bulk sequence. Under D-12 the picker owns the legality filter, which makes it correctness-critical rather than merely an optimization.

**Reference:** [Move Ordering](chessprogramming-org-reference-data/markdown/Move_Ordering.md), [Move List](chessprogramming-org-reference-data/markdown/Move_List.md), [MVV-LVA](chessprogramming-org-reference-data/markdown/MVV-LVA.md)

### D-15. Move-list storage

**Decision:** A fixed-size `[Move; 256]` plus a parallel `[i32; 256]` score array, one per ply, on the stack inside the picker; no allocation anywhere in the search. 256 is the bound for a **pseudo-legal** list, which is what D-12 makes this array hold — the frequently-quoted 218 is the maximum _legal_ move count and is not the relevant bound. Scores stay `i32` because the ordering key stacks a TT-move sentinel, SEE values, and gravity-bounded history. At 1536 bytes per ply, D-24's search threads must set `stack_size` explicitly rather than inherit Rust's 2 MiB default.

**Reference:** [Move List](chessprogramming-org-reference-data/markdown/Move_List.md), [Space-Time Tradeoff](chessprogramming-org-reference-data/markdown/Space-Time_Tradeoff.md)

---

## D. Search architecture — SETTLED

Decided 2026-09-04, greenfield — no search, no transposition table, and no move picker exist
yet, so nothing here ratifies existing code. Reasoning, rejected alternatives, and downstream
consequences are in
[`voyager-architecture-and-design.md`](voyager-architecture-and-design.md).

### D-16. Search paradigm — _hard to reverse_

**Decision:** **Depth-first negamax alpha-beta.** Every other decision in this document assumes it. This is not a live fork once Groups B and C are settled: a best-first tree expands by policy rather than by cutoff, so the machinery Groups C and D exist to exploit is dead weight to it — D-12's lazy legality filter buys nothing without beta cutoffs, and D-14's staged picker and D-21's ordering have nothing to order for — which strands D-12 through D-15 and D-21 as a block; and it would need a policy-and-value network, which D-1's target does not fund.

**Reference:** [Alpha-Beta](chessprogramming-org-reference-data/markdown/Alpha-Beta.md), [Negamax](chessprogramming-org-reference-data/markdown/Negamax.md), [Minimax](chessprogramming-org-reference-data/markdown/Minimax.md), [Monte-Carlo Tree Search](chessprogramming-org-reference-data/markdown/Monte-Carlo_Tree_Search.md), [Best-First](chessprogramming-org-reference-data/markdown/Best-First.md)

### D-17. Alpha-beta variant, bound convention, and root windows

**Decision:** **Principal variation search with fail-soft bounds** — full window on the first move, null-window scouts on the rest, re-search on fail-high — plus aspiration windows at the root (≈±25 cp, widening exponentially) once the search is otherwise stable. One constraint comes with fail-soft and is not optional: the TT bound flag is derived at a **single store site** from comparing the returned score against the original window, never set independently at each return path, so a pruned score from null-move or futility cannot mislabel itself as a genuine bound. Fail-soft means scores legitimately return from outside `[alpha, beta]`, which constrains D-26: `INFINITE` sits strictly above `MATE` with headroom and clamping happens only at the root.

**Reference:** [Principal Variation Search](chessprogramming-org-reference-data/markdown/Principal_Variation_Search.md), [MTD(f)](chessprogramming-org-reference-data/markdown/MTD%28f%29.md), [Fail-Soft](chessprogramming-org-reference-data/markdown/Fail-Soft.md), [Fail-Hard](chessprogramming-org-reference-data/markdown/Fail-Hard.md), [Aspiration Windows](chessprogramming-org-reference-data/markdown/Aspiration_Windows.md), [Bound](chessprogramming-org-reference-data/markdown/Bound.md)

### D-18. Iterative deepening and PV extraction

**Decision:** **Iterative deepening from depth 1, mandatory**, with the principal variation collected in a **triangular PV table** copied up at PV nodes — not recovered by walking the TT, whose bucket replacement and aging make the reported line routinely truncated or wrong. `MultiPV = 1` in v1, with the root move list kept first-class so MultiPV stays an additive change. The table is 256 × 256 × 2 = 128 KB at D-26's 256-ply maximum and lives in D-24's heap `ThreadData`, **not** on the search stack, where D-15 has already placed ~393 KB of per-ply move lists.

**Reference:** [Iterative Deepening](chessprogramming-org-reference-data/markdown/Iterative_Deepening.md), [Triangular PV-Table](chessprogramming-org-reference-data/markdown/Triangular_PV-Table.md), [Principal Variation](chessprogramming-org-reference-data/markdown/Principal_Variation.md), [PV-Move](chessprogramming-org-reference-data/markdown/PV-Move.md)

### D-19. Transposition table design — _hard to reverse_

**Decision:** 16-byte entries in 4-entry cache-line buckets. Each entry is `[AtomicU64; 2]`: one word is `data` — D-13's 16-bit packed move, 16-bit score, 16-bit static eval, 8-bit depth, packed generation-plus-bound byte, which is exactly 64 bits — and the other is `key ^ data`, carrying the **full** 64-bit key, which is the entry's verification word. There is no separate key-signature field: the payload already fills `data`, and a narrow signature would not catch a torn read anyway. Replacement within the bucket by `depth + 2 * (age match)`; mate scores ply-adjusted on **both** store and probe, with D-33's tablebase band exempt. The static eval is stored, not recomputed — D-22's heuristics read it at every node. **The lockless-XOR scheme is implemented in safe Rust**, with `Relaxed` access on both words, so a torn read fails verification instead of returning a corrupt move — _a deliberate departure from this document's original framing of the TT as an unsafe-allowlist site._ Relaxed 64-bit atomics lower to plain `mov` on x86-64, so the unsafe version buys no performance and costs an allowlist entry; the table is an `Arc<Vec<Bucket>>` over `#[repr(align(64))] struct Bucket([AtomicU64; 8])` — a bare `Vec<AtomicU64>` is 8-byte aligned and would let buckets straddle cache lines — and it is the only *search data* shared between threads, D-37's `AtomicBool` stop flag being the only other cross-thread state. This adds one required primitive that exists nowhere else: **`Position::is_pseudo_legal(Move)`**, applied to every TT move before it is played (then the normal `is_legal`), because two positions that genuinely share a 64-bit Zobrist key are indistinguishable to the table and under D-12 the search plays the TT move before generating anything.

**Reference:** [Transposition Table](chessprogramming-org-reference-data/markdown/Transposition_Table.md), [Shared Hash Table](chessprogramming-org-reference-data/markdown/Shared_Hash_Table.md), [Hash Table](chessprogramming-org-reference-data/markdown/Hash_Table.md), [Hash Move](chessprogramming-org-reference-data/markdown/Hash_Move.md), [Enhanced Transposition Cutoff](chessprogramming-org-reference-data/markdown/Enhanced_Transposition_Cutoff.md), [Exact Score](chessprogramming-org-reference-data/markdown/Exact_Score.md)

### D-20. Quiescence search scope

**Decision:** Stand-pat, then captures and queen promotions ordered by MVV-LVA and filtered by SEE ≥ 0, with delta pruning and an absolute depth cap; SEE is the swap-list algorithm, shared with D-21's ordering; **no checks in quiescence for v1**, added later only behind an SPRT. In-check nodes use a **dedicated evasion generator** — king moves, captures of the checker, interpositions along the check ray — _a deliberate departure from this document's original recommendation of reusing the full generator and filtering._ Once written it serves in-check nodes in the **main** search too, and D-14's picker gains an evasion stage set that replaces the normal stages when in check. The cost accepted is a third generation path in a design where D-12 already made perft self-consistent rather than independent; the required mitigation is a differential test asserting that filtered evasions are **set-equal** (not merely count-equal) to filtered full generation at every in-check position in `derived.db`, which D-40 names alongside D-12's legal-move differential.

**Reference:** [Quiescence Search](chessprogramming-org-reference-data/markdown/Quiescence_Search.md), [Delta Pruning](chessprogramming-org-reference-data/markdown/Delta_Pruning.md), [Static Exchange Evaluation](chessprogramming-org-reference-data/markdown/Static_Exchange_Evaluation.md), [SEE - The Swap Algorithm](chessprogramming-org-reference-data/markdown/SEE_-_The_Swap_Algorithm.md), [MVV-LVA](chessprogramming-org-reference-data/markdown/MVV-LVA.md), [Horizon Effect](chessprogramming-org-reference-data/markdown/Horizon_Effect.md)

### D-21. Move ordering scheme and history tables

**Decision:** v1 order: TT move → winning captures by MVV-LVA → two killers per ply → remaining quiets by butterfly history `[side][from][to]` → losing captures. SEE **partitions** the captures here and never filters them: a capture with SEE < 0 is a legal move and is still searched, last; SEE as a filter — dropping the move — belongs only to D-20's quiescence path. Countermove and one ply of continuation history are v2 additions, each behind its own SPRT. Three conventions are fixed now rather than when the tables are written, because D-22's LMR reduces _by_ history score and changing the scale later invalidates every tuned reduction at once: butterfly history is `[side][from][to]` while continuation history will be `[piece][to]` indexed by the previous move's `[piece][to]`; a single shared gravity-bounded `history_bonus(depth)` performs every update; and **ordering reads the moving piece from D-6's mailbox**, because D-13's `Move(u16)` does not carry it — a second job for the redundant mailbox alongside SEE, and what keeps continuation history a v2 addition rather than a v2 refactor. History tables are per-thread (D-24), roughly 32 KB each.

**Reference:** [Move Ordering](chessprogramming-org-reference-data/markdown/Move_Ordering.md), [Killer Heuristic](chessprogramming-org-reference-data/markdown/Killer_Heuristic.md), [History Heuristic](chessprogramming-org-reference-data/markdown/History_Heuristic.md), [Countermove Heuristic](chessprogramming-org-reference-data/markdown/Countermove_Heuristic.md), [Butterfly Boards](chessprogramming-org-reference-data/markdown/Butterfly_Boards.md), [Butterfly Heuristic](chessprogramming-org-reference-data/markdown/Butterfly_Heuristic.md)

### D-22. Selectivity: what prunes, reduces, and extends — and when it lands

**Decision:** A **process** decision. Build a correct, **unpruned** PVS + TT + quiescence + move-ordering baseline and SPRT-measure it **first** — it is the reference point every later measurement regresses against. Then add, one SPRT at a time and in this order: mate-distance pruning → null-move pruning → reverse futility → late move reductions → late move pruning → futility → internal iterative reductions → singular extensions. Every selectivity feature ships with a UCI-exposed parameter (D-36) so it is SPSA-tunable later, and none enters without a passing SPRT (D-41), which is why the harness precedes the first selectivity patch. Two interactions are already fixed: null-move's zugzwang guard reads D-10's incremental per-kind material counts directly, and a null-move fail-high under D-17's fail-soft convention must never be stored as a mate bound — which D-17's single-store-site rule structurally prevents. Late move pruning counts moves that **passed `is_legal`**, never moves the picker iterated past (D-12).

**Reference:** [Null Move Pruning](chessprogramming-org-reference-data/markdown/Null_Move_Pruning.md), [Depth Reduction R](chessprogramming-org-reference-data/markdown/Depth_Reduction_R.md), [Late Move Reductions](chessprogramming-org-reference-data/markdown/Late_Move_Reductions.md), [Futility Pruning](chessprogramming-org-reference-data/markdown/Futility_Pruning.md), [Internal Iterative Reductions](chessprogramming-org-reference-data/markdown/Internal_Iterative_Reductions.md), [Multi-Cut](chessprogramming-org-reference-data/markdown/Multi-Cut.md), [Mate Distance Pruning](chessprogramming-org-reference-data/markdown/Mate_Distance_Pruning.md), [Extensions](chessprogramming-org-reference-data/markdown/Extensions.md), [Check Extensions](chessprogramming-org-reference-data/markdown/Check_Extensions.md), [Improving](chessprogramming-org-reference-data/markdown/Improving.md)

### D-23. Repetition and graph-history interaction

**Decision:** A **single stack of D-11 main keys**, shared by the game history and the search path and living alongside D-9's `StateInfo` stack inside D-24's `ThreadData`, scanned backward by at most the halfmove clock — irreversible moves are an exact bound on how far a repetition can be. A position repeated **once** above the root — twofold, not threefold — returns a draw score: technically wrong, universally done, and the alternative burns tempo rediscovering a draw the engine could already predict. That return goes through D-30's single `draw_score(ply)` function rather than a hardcoded zero, which is what makes contempt a one-function change instead of an audit of the repetition, fifty-move, stalemate, and insufficient-material paths at once; the default stays exactly 0, as D-39's `bench` reproducibility requires.

**Reference:** [Repetitions](chessprogramming-org-reference-data/markdown/Repetitions.md), [Graph History Interaction](chessprogramming-org-reference-data/markdown/Graph_History_Interaction.md), [Halfmove Clock](chessprogramming-org-reference-data/markdown/Halfmove_Clock.md), [Irreversible Moves](chessprogramming-org-reference-data/markdown/Irreversible_Moves.md)

### D-24. Parallel search model — _hard to reverse_

**Decision:** **v1 is single-threaded**, with every shared-state decision made now as though Lazy SMP were already here: D-19's transposition table is the only *search data* shared between threads (an `Arc<Vec<Bucket>>`, safe by construction; D-37's `AtomicBool` stop flag is the only other cross-thread state); everything mutable lives in a per-thread heap `ThreadData` — the `Position` with its own `StateInfo` stack (D-9), D-23's repetition key stack, D-21's history tables and killers, D-18's 128 KB triangular PV table, and the node counter; and **no global mutable state exists anywhere**. Lazy SMP then becomes spawning threads and adding a `Threads` UCI option, rather than the retrofit this decision exists to prevent. Spawned search threads set `stack_size` explicitly at **8 MiB** — arithmetic plus deliberate margin: D-15's 1536 bytes per ply is ~393 KB at D-26's 256-ply maximum, plus a recursion frame per ply, which fits Rust's 2 MiB default only if nothing else grows. SMP results are nondeterministic, so D-39 defines the `bench` signature as single-threaded.

**Reference:** [Parallel Search](chessprogramming-org-reference-data/markdown/Parallel_Search.md), [Lazy SMP](chessprogramming-org-reference-data/markdown/Lazy_SMP.md), [Shared Hash Table](chessprogramming-org-reference-data/markdown/Shared_Hash_Table.md), [ABDADA](chessprogramming-org-reference-data/markdown/ABDADA.md), [Young Brothers Wait Concept](chessprogramming-org-reference-data/markdown/Young_Brothers_Wait_Concept.md), [Thread](chessprogramming-org-reference-data/markdown/Thread.md)

---

## E. Evaluation — SETTLED

Decided 2026-09-04, greenfield — no evaluation, no `Score` type, and no tuner exist yet, so
nothing here ratifies existing code. Reasoning, rejected alternatives, and downstream consequences
are in [`voyager-architecture-and-design.md`](voyager-architecture-and-design.md).

### D-25. Evaluation architecture — _hard to reverse_

**Decision:** A **hand-crafted evaluation for v1**, exposed as a **concrete `evaluate(&Position) -> Score` function — no trait, no `dyn`, no indirection at the call site** — _a deliberate departure from this document's original recommendation of putting the eval behind a trait,_ because a `dyn` boundary costs an indirect call at the leaf of every search path in a v1 with exactly one implementation to dispatch to, and D-44 would flag it with nothing to be done short of removing it. If two implementations ever coexist in one binary, a monomorphized generic gives the same structure at no runtime cost; that is the change to make then. NNUE is Voyager's second phase and imposes exactly one design constraint now — a **per-ply accumulator slot**, which D-24's heap `ThreadData` already provides, and into which D-10's deferred piece-square accumulator also lands if a profile ever wants one. Per D-4 no Stockfish-lineage net or trainer output may be used, so Voyager's net is trained end to end from its own pipeline (D-29); per D-2 AVX2 is in the baseline, so inference needs no second code path, and the inference crate is expected to be the **first** crate in the workspace that needs `unsafe` at all, since D-19 resolved the TT off D-2's allowlist.

**Reference:** [Evaluation](chessprogramming-org-reference-data/markdown/Evaluation.md), [Evaluation Function](chessprogramming-org-reference-data/markdown/Evaluation_Function.md), [Evaluation Philosophy](chessprogramming-org-reference-data/markdown/Evaluation_Philosophy.md), [NNUE](chessprogramming-org-reference-data/markdown/NNUE.md), [Neural Networks](chessprogramming-org-reference-data/markdown/Neural_Networks.md), [Automated Tuning](chessprogramming-org-reference-data/markdown/Automated_Tuning.md)

### D-26. Score units, tapering, and the game-phase model

**Decision:** Centipawns externally, as UCI requires; internally a plain **`struct Score { mg: i16, eg: i16 }`** with derived arithmetic — _a deliberate departure from this document's original recommendation of a packed `Score(i32)`,_ because packing needs a sign-correcting extraction (the low half borrows from the high half) whose failure mode is an eval off by one in the midgame half that is plausible everywhere and passes every test not written to catch it; two named fields cost one instruction the compiler will likely vectorize away. Tapering is **continuous** — never discrete buckets, which hand the search discontinuities to exploit — by a 0–24 phase **derived** on each call from D-10's material counts as `min(24, N + B + 2R + 4Q)` over both sides. The sentinel layout, fixed now because D-33, D-17, D-19 and D-10 together over-determine it: `INFINITE = 32001`; `MATE = 32000` with the mate band `[31744, 32000]`; `MATE_IN_MAX_PLY = 31744 = MATE - MAX_PLY`; `TB_WIN = 31743` with the tablebase band `[31487, 31743]`; `TB_WIN_IN_MAX_PLY = 31487`; `MAX_PLY = 256`; normal evaluations `|score| < 31487`. Everything fits `i16` with room (`i16::MAX` is 32767) so negation never overflows, and one comparison classifies a score — but **search arithmetic is `i32`**, because D-22's `alpha + margin` overflows 16 bits once SPSA tunes a margin upward.

**Reference:** [Tapered Eval](chessprogramming-org-reference-data/markdown/Tapered_Eval.md), [Game Phases](chessprogramming-org-reference-data/markdown/Game_Phases.md), [Piece-Square Tables](chessprogramming-org-reference-data/markdown/Piece-Square_Tables.md), [Centipawns](chessprogramming-org-reference-data/markdown/Centipawns.md), [Millipawns](chessprogramming-org-reference-data/markdown/Millipawns.md), [Evaluation Discontinuity](chessprogramming-org-reference-data/markdown/Evaluation_Discontinuity.md), [Point Value](chessprogramming-org-reference-data/markdown/Point_Value.md)

### D-27. Evaluation caching

**Decision:** A **pawn hash table from the start, per-thread in D-24's `ThreadData`** — per-thread rather than shared because D-19's transposition table stays the only *search data* shared between threads, which is what holds the concurrency audit surface to one table; a shared pawn hash would hit more often under Lazy SMP but would need the same lock-free verification for a table small enough to duplicate at single-digit megabytes. It caches **only terms that are a pure function of the pawn structure**: a passed-pawn term that accounts for a blockading knight is not one, and caching it produces wrong evaluations exactly where the key collides with a different piece placement. The material table is unblocked — D-11 already provides its key — but is not v1. **No full eval hash**, since D-19 already stores the static eval so D-22's heuristics never recompute it, and **no lazy eval**, which makes evaluation errors indistinguishable from bugs. Caching matters marginally more than it otherwise would because D-10 deferred the incremental piece-square accumulator, so eval recomputes that term until a profile (D-44) says otherwise.

**Reference:** [Pawn Hash Table](chessprogramming-org-reference-data/markdown/Pawn_Hash_Table.md), [Material Hash Table](chessprogramming-org-reference-data/markdown/Material_Hash_Table.md), [Evaluation Hash Table](chessprogramming-org-reference-data/markdown/Evaluation_Hash_Table.md), [Lazy Evaluation](chessprogramming-org-reference-data/markdown/Lazy_Evaluation.md), [Material Tables](chessprogramming-org-reference-data/markdown/Material_Tables.md)

### D-28. Evaluation perspective and symmetry

**Decision:** Scores are **side-to-move relative**, as negamax requires, and the evaluation is **strictly colour-symmetric**: `eval(pos) == -eval(mirror(pos))` exactly, enforced by a test over `derived.db`'s corpus (D-43). This is the single most useful eval regression test there is — one assertion over a corpus that already exists, catching the whole class of term-written-for-White-and-silently-wrong-for-Black that is otherwise found only by losing games nobody can attribute. It requires a primitive that exists nowhere yet: **`Position::mirror()`**, which must flip ranks, swap colours, **and** mirror the castling rights and en passant square with them — a `mirror()` that handles only piece placement passes casual inspection and makes the symmetry test weaker than it looks. Contempt stays out of the evaluation entirely and is applied only at D-30's draw-scoring points; asymmetric evaluation forfeits this test and pollutes a TT that is shared between colours.

**Reference:** [Asymmetric Evaluation](chessprogramming-org-reference-data/markdown/Asymmetric_Evaluation.md), [Color Flipping](chessprogramming-org-reference-data/markdown/Color_Flipping.md), [Flipping Mirroring and Rotating](chessprogramming-org-reference-data/markdown/Flipping_Mirroring_and_Rotating.md)

### D-29. Tuning method and the data pipeline behind it

**Decision:** **Texel-style supervised tuning for evaluation weights, SPSA for search parameters**, and NNUE gradient training only once v1 is SPRT-stable, with a trainer and data that are Voyager's own (D-4). The storage question this entry's own scope raised is answered as a **split**: Texel-tuned eval weights become **generated `const` tables**, emitted by the tuner as Rust source and committed, so they constant-fold, cost no indirection, and land inside the `bench` signature — which is correct, since changing a weight is a functional change needing an SPRT (D-41) — and the binary's evaluation is reproducible from the repository alone; **search parameters live in D-36's runtime registry** behind the `tune` feature, compiled out of release, because SPSA must vary them across live games in one binary. Two things are recorded so they are not re-argued. **Sequencing:** Texel needs quiescent positions, so it cannot start before D-20's qsearch exists — either every corpus position runs through qsearch and the leaf is tuned, or positions are filtered to those where qsearch score equals static eval; that places D-29 later than the decision order implies. **D-4:** tuning against `derived.db`'s `sf_cp`/`sf_mate` labels produces a parameter set _derived from_ Stockfish output, which is categorically not the copying of a "tuned parameter set" D-4 forbids — supervised learning from labels transcribes no parameter, table, or line of code. What it does cost is real and different: it imports that engine's biases and caps improvement at its level, which is why replacement by self-play labels is planned rather than optional. Both databases stay read-only, and the `meta` row ships alongside any tuned parameter set.

**Reference:** [Automated Tuning](chessprogramming-org-reference-data/markdown/Automated_Tuning.md), [Point Value by Regression Analysis](chessprogramming-org-reference-data/markdown/Point_Value_by_Regression_Analysis.md), [SPSA](chessprogramming-org-reference-data/markdown/SPSA.md), [CLOP](chessprogramming-org-reference-data/markdown/CLOP.md), [Supervised Learning](chessprogramming-org-reference-data/markdown/Supervised_Learning.md), [Temporal Difference Learning](chessprogramming-org-reference-data/markdown/Temporal_Difference_Learning.md), [Reinforcement Learning](chessprogramming-org-reference-data/markdown/Reinforcement_Learning.md)

### D-30. Draw scoring, contempt, and drawish-material recognition

**Decision:** A draw is worth **exactly 0** in v1, and every draw return goes through a single **`draw_score(ply)`** function — the fifty-move, repetition, stalemate, and insufficient-material returns D-3 settled as in-engine adjudications, including D-23's twofold-repetition return. The choke point is the whole decision: retrofitting one later means auditing four return paths at once in code that by then has pruning and extensions layered over it, and building it now costs a function call. The default stays exactly 0 because D-39's `bench` signature is only reproducible if the draw score is; contempt and the small odd-ply offset that discourages accepting draws are added there later, in one place. Drawish- and scaled-material recognition reads D-10's incremental per-kind counts directly — cheaper and collision-free — with D-11's material key held in reserve. Endgame **scale factors** (opposite-coloured bishops and the wrong rook-pawn first) arrive as SPRT-tested eval changes, multiplicative on an evaluation rather than absolute scores, because a rook ending a pawn up is not drawn but is worth less than the material says. Interior-node recognizers wait for D-33, since Syzygy subsumes most of them.

**Reference:** [Draw Evaluation](chessprogramming-org-reference-data/markdown/Draw_Evaluation.md), [Contempt Factor](chessprogramming-org-reference-data/markdown/Contempt_Factor.md), [Interior Node Recognizer](chessprogramming-org-reference-data/markdown/Interior_Node_Recognizer.md), [Bishops of Opposite Colors](chessprogramming-org-reference-data/markdown/Bishops_of_Opposite_Colors.md), [KPK](chessprogramming-org-reference-data/markdown/KPK.md)

---

## F. Time management and external knowledge — SETTLED

Decided 2026-09-04. Reasoning, rejected alternatives, and downstream consequences are in
[`voyager-architecture-and-design.md`](voyager-architecture-and-design.md).


### D-31. Time management model

**Decision:** The **simple cap** — `remaining / 20 + increment / 2` — in v1, but **structured as a soft limit and a hard limit from the first line**, with the stability multiplier stubbed at 1.0, so every later improvement is a parameter change rather than a restructuring. The soft limit is checked between iterations (never *start* one past it); the hard limit is checked inside the search and subtracts D-36's `Move Overhead`. `go` supports `wtime`/`btime`/`winc`/`binc`, `movetime`, `depth`, `nodes`, `infinite`, and `movestogo`. Aborting polls D-37's flag every 1024 nodes and unwinds through returns, never mid-update; the partial iteration is discarded **except for its root best move**, since a depth-N first-move fail-high knows something depth N−1 did not. One rule beyond the options: **the abort flag is checked before a TT store, not only at the return** — a score from an abandoned subtree is not a bound, and storing it puts a fabricated bound into D-19's table for the rest of the game. When the stability multiplier is unstubbed, its score-drop comparison must special-case D-26's mate and tablebase bands: `+300` to *mate in 4* is not a 31,000-centipawn drop.

**Reference:** [Time Management](chessprogramming-org-reference-data/markdown/Time_Management.md), [Getting Started](chessprogramming-org-reference-data/markdown/Getting_Started.md), [Sequential Probability Ratio Test](chessprogramming-org-reference-data/markdown/Sequential_Probability_Ratio_Test.md)

### D-32. Opening book

**Decision:** **No internal book**, in any format. Testing frameworks supply opening suites, rating lists usually disable books, and during development a book hides the evaluation weaknesses it steers around. This is the most reversible decision in the document, which is the reason to spend no more time on it. If one is ever added, a Polyglot book carries its own Zobrist definition entirely independent of D-11's. Worth separating from D-41 because they look alike and are not: the **engine** ships no book, and the **SPRT harness** supplies an 8-move balanced opening suite so self-play games are not all identical — a property of the test setup, not a capability of the engine.

**Reference:** [Opening Book](chessprogramming-org-reference-data/markdown/Opening_Book.md), [Book Learning](chessprogramming-org-reference-data/markdown/Book_Learning.md), [CTG](chessprogramming-org-reference-data/markdown/CTG.md)

### D-33. Endgame tablebases and bitbases

**Decision:** A **self-generated KPK bitbase in v1** — generator committed alongside its output with a regenerate-and-compare test, the same pattern D-7 chose for magics — because it is small, needs no external files, and removes a class of endgame blunder no search depth reliably fixes. It changes `bench`, so it enters through D-41's SPRT, not D-44's timing. **Syzygy comes later**, as a self-contained module behind a `SyzygyPath` option, using **`pyrrhic-rs` (MIT, pure Rust)**: WDL in search, DTZ at the root, no FFI and therefore no second unsafe-allowlist crate beside D-25's. Its upstream provenance chain is verified at adoption rather than assumed. **The popular crate is excluded on licensing grounds, and the reasoning is recorded so it is not re-proposed:** `shakmaty-syzygy` is `GPL-3.0-or-later`, Rust static linking is unambiguously linking, and D-45 guarantees Voyager is distributed — so depending on it would force released binaries to GPL-3.0 and undo D-4. **Attribution does not discharge that**: MIT/BSD/Apache are permissive and their price *is* attribution, while GPL's price is that the combined work carries the same license, so an accurate NOTICE file still leaves the release non-compliant. Two structures would preserve permissive releases and are recorded as considered rather than unknown — a **separate process** (aggregation, not derivation, but it puts IPC on every probe inside the search) and an **optional non-default Cargo feature** (official builds contain no GPL code, and a user who enables it builds for themselves, which is not distribution). Voyager's own *source* could stay MIT/Apache either way; what cannot happen is a *distributed binary* combining it with GPL code under anything else. D-26 already reserved the score band — `TB_WIN = 31743`, band `[31487, 31743]`, **exempt from D-19's ply adjustment** — and probe gating reads D-10's counts.

**Reference:** [Endgame Tablebases](chessprogramming-org-reference-data/markdown/Endgame_Tablebases.md), [Syzygy Bases](chessprogramming-org-reference-data/markdown/Syzygy_Bases.md), [Endgame Bitbases](chessprogramming-org-reference-data/markdown/Endgame_Bitbases.md), [KPK](chessprogramming-org-reference-data/markdown/KPK.md), [KRK](chessprogramming-org-reference-data/markdown/KRK.md), [KBNK Endgame](chessprogramming-org-reference-data/markdown/KBNK_Endgame.md)

### D-34. Persistent learning between games

**Decision:** **Nothing survives a game or a session.** `ucinewgame` clears the transposition table and every history table. Persistence makes results non-reproducible, breaks the independence assumption SPRT rests on, and is disallowed or silently ignored by most testing setups — so it would cost the measurement discipline the whole project depends on for a speculative gain. The consequence worth naming: this makes **correct `ucinewgame` handling a correctness requirement, not a nicety**. D-39's `bench` reproducibility and D-41's SPRT independence both rest on it, so a `ucinewgame` that forgets a history table is not a minor bug — it silently correlates games the statistics assume are independent.

**Reference:** [Persistent Hash Table](chessprogramming-org-reference-data/markdown/Persistent_Hash_Table.md), [Book Learning](chessprogramming-org-reference-data/markdown/Book_Learning.md)

---

## G. Interface, I/O, and observability — SETTLED

Decided 2026-09-04. Reasoning, rejected alternatives, and downstream consequences are in
[`voyager-architecture-and-design.md`](voyager-architecture-and-design.md).

D-35 and D-38 **ratify existing code** — `crates/uci`'s UCI-only command enum and
`crates/fen`'s FEN/EPD parse-write — the first entries since Group B to do so.


### D-35. Protocol

**Decision:** **UCI only**, ratifying what `crates/uci` already is — every GUI and every SPRT harness (cutechess-cli, fast-chess, OpenBench) speaks it and none require anything else. The minimum surface comes first, because D-41 cannot measure anything it cannot run: `uci`, `isready`, `ucinewgame`, `position startpos [moves …]`, `position fen <fen> [moves …]`, `go wtime … btime … winc … binc …`, `quit` — then `stop`, `ponderhit`, and `setoption` immediately after. No CECP/XBoard and no dual-protocol auto-detection: extra surface, two state machines, no harness that needs the second.

**Reference:** [UCI](chessprogramming-org-reference-data/markdown/UCI.md), [Chess Engine Communication Protocol](chessprogramming-org-reference-data/markdown/Chess_Engine_Communication_Protocol.md), [Protocols](chessprogramming-org-reference-data/markdown/Protocols.md), [Sequential Probability Ratio Test](chessprogramming-org-reference-data/markdown/Sequential_Probability_Ratio_Test.md)

### D-36. UCI option surface

**Decision:** v1 exposes `Hash` (default 16 MiB, range 1 – 65536), `Threads` (default 1, capped at 1 until D-24's Lazy SMP ships, so the option surface does not change when it arrives — only the cap does), `Move Overhead` (default 10 ms), and `Ponder`; `MultiPV` and `SyzygyPath` appear when those features land; `UCI_Chess960` never does (D-3). A small parameter registry — name, default, min, max, live value — declares the tunable options and is compiled out of release builds behind a `tune` feature, so new pruning margins are automatically tunable instead of hardcoded and dug out by hand after being tuned once, badly. Per D-29 it holds **search parameters only**: eval weights are generated `const` tables, outside the feature, outside SPSA, and inside the `bench` signature. Per D-22 every selectivity feature ships with a registered parameter. One constraint beyond the options: **`tune` options must not appear in a release build's `uci` output** — two builds advertising different option sets are two different engines to a harness, and `bench` comparability depends on one release surface.

**Reference:** [UCI](chessprogramming-org-reference-data/markdown/UCI.md), [SPSA](chessprogramming-org-reference-data/markdown/SPSA.md)

### D-37. I/O and threading model for the protocol

**Decision:** A dedicated **stdin reader thread**, an `AtomicBool` stop flag **polled every 1024 nodes**, and the invariant that **exactly one `bestmove` follows every `go`**. `go ponder` converts to a normal search on `ponderhit` with the clock started, without restarting, and `quit` cannot deadlock against a running search. Polling stdin from the search thread is awkward to do portably and gives poor `stop` latency — which is what decides whether the engine hangs a tournament — and the reader thread is already the shape D-24 assumes, with the stop flag the only *control* state shared with the search (D-19's table being the only shared search data) and everything else in the per-thread `ThreadData`. The poll interval carries a constraint that is easy to miss: polling may end a search **earlier**, but must never change **what is searched** at a fixed depth, or D-39's `bench` signature stops being reproducible. Design this before the search loop — adding an abort path to a deeply recursive search afterwards means touching every return in it.

**Reference:** [UCI](chessprogramming-org-reference-data/markdown/UCI.md), [Thread](chessprogramming-org-reference-data/markdown/Thread.md), [Process](chessprogramming-org-reference-data/markdown/Process.md)

### D-38. Notation and position I/O surface

**Decision:** Read and write **FEN**; read **EPD** with operations for D-42's suite runner; emit **UCI long algebraic coordinate moves** only. This ratifies `crates/fen`, which already does FEN and EPD through a hand-written DFA. Per D-3 the castling field is the standard `KQkq` form — no X-FEN, no Shredder-FEN — and castling moves emit `e1g1`/`e1c1`, never the `e1h1` king-takes-rook form; both appear in the wild and GUIs disagree, so the wire format is fixed here to match the representation D-3 fixed internally. SAN is a debug convenience and never touches the protocol path: it is far more readable in a log and also ambiguous to generate without full move-generation context, which makes it a bug source in exactly the code that reports what the engine did. No PGN reading — the engine never consumes games.

**Reference:** [Forsyth-Edwards Notation](chessprogramming-org-reference-data/markdown/Forsyth-Edwards_Notation.md), [Extended Position Description](chessprogramming-org-reference-data/markdown/Extended_Position_Description.md), [Algebraic Chess Notation](chessprogramming-org-reference-data/markdown/Algebraic_Chess_Notation.md), [Portable Game Notation](chessprogramming-org-reference-data/markdown/Portable_Game_Notation.md)

### D-39. Observability and reproducibility

**Decision:** Emit the full `info` set from v1 — `depth`, `seldepth`, `score`, `nodes`, `nps`, `time`, `hashfull`, `tbhits`, `pv`, `currmove` — because it is the primary debugging instrument, and an incomplete one gets supplemented by `println!`, which then ships. Score reporting reads D-26's bands directly: at or above `MATE_IN_MAX_PLY` (31744) is `score mate N` in **moves**; the tablebase band `[31487, 31743]` is reported as `score cp` at a large fixed magnitude with `tbhits` telling the real story, **never** as a mate, which would claim a forced mate the engine has not found; everything else is `score cp` from D-26's `Score` **tapered to one centipawn value**, not either of its mg/eg halves. `nodes` counts positions actually searched — moves that passed D-12's `is_legal` — and never pseudo-legal moves the picker iterated past; under pseudo-legal generation those are two different numbers and both look plausible. **`bench` is the engine's functional signature**: a fixed position set at a fixed depth, single-threaded, cleared TT, printing total nodes. The set is chosen **once** by a recorded deterministic rule over `derived.db` — a fixed count at a fixed stride — and **the selected FENs are then committed as a `const` list** with the rule recorded beside them. That last step is the point: D-43 makes rebuilding `derived.db` a real event, so a bench set defined as a live query could silently change which positions are searched, moving the engine's functional signature without a line of engine code changing. Reproducibility also rests on D-11's fixed-seed `const fn` Zobrist tables, D-24's single-threaded v1, and a draw score of exactly 0 (D-23, D-30). One consequence looks like an exception and is not: aspiration windows (D-17) change which nodes are visited, so they alter `bench` and need an SPRT. Changing the set or the depth requires a version bump.

**Reference:** [Search Statistics](chessprogramming-org-reference-data/markdown/Search_Statistics.md), [Logging](chessprogramming-org-reference-data/markdown/Logging.md), [Debugging](chessprogramming-org-reference-data/markdown/Debugging.md), [Branching Factor](chessprogramming-org-reference-data/markdown/Branching_Factor.md), [Nodes per Second](chessprogramming-org-reference-data/markdown/Nodes_per_Second.md)

---

## H. Testing and development process — SETTLED

Decided 2026-09-04. Reasoning, rejected alternatives, and downstream consequences are in
[`voyager-architecture-and-design.md`](voyager-architecture-and-design.md).


### D-40. Correctness harness: perft

**Decision:** **Perft is the first thing written after the board, before any search** — a search built on a buggy generator produces SPRT results that are noise. Ship a `perft` binary with divide (which localizes a mismatch in minutes), keep a **slow non-bulk unhashed mode** as the authoritative correctness run — bulk counting at depth 1 stops exercising make/unmake at the leaves, which is where the inverse bugs live — and enable D-10's `debug_assert!` recomputes of every incremental field in these builds. A differential fuzzer compares random legal playouts against D-7's permanently-kept classical ray-walk generator, with python-chess as a second opinion. **Two differentials are required rather than suggested, and both gate the search, not just perft.** D-12 chose pseudo-legal generation with a lazy filter, so perft applies the *same* filter the search applies and a bug in it agrees with itself: `derived.db`'s `movegen` blob — 64 precomputed **legal**-move bitboards per position for **both** colours over 200,000 FENs, produced by Stockfish and never exposed to Voyager's filter — is the independent legality check, and it catches side-to-move bugs a same-colour comparison would miss. D-7's ray-walk oracle does not substitute: it validates attack generation, not legality. D-20's dedicated evasion generator needs the same treatment — for every in-check position, evasions filtered by `is_legal` must be **set-equal**, not count-equal, to full generation filtered by `is_legal`. **The gating is tiered**, because a gate too slow to run is a gate that gets bypassed and a bypassed gate is worse than an honest two-tier one: per push, the standard suite to depth 5 plus both differentials over a fixed sample; nightly or on demand, depth 6 and beyond, the full 200,000-position differentials, and the slow authoritative run.

**Reference:** [Perft](chessprogramming-org-reference-data/markdown/Perft.md), [Engine Testing](chessprogramming-org-reference-data/markdown/Engine_Testing.md), [Debugging](chessprogramming-org-reference-data/markdown/Debugging.md)

### D-41. Strength regression method — _the most consequential process decision_

**Decision:** **SPRT self-play** — it guarantees statistical significance without a pre-chosen sample size, which is why virtually every competitive engine uses it, and the wiki is explicit that many new engines stall at the bottom of rating lists precisely because of absent or improper testing. Run `fast-chess` locally from the day the engine plays legal moves under time control, moving to a self-hosted OpenBench once more than one machine is available: OpenBench's real value is distributing tests and enforcing the `bench`-signature workflow, and on a single machine with no patch history that is infrastructure standing between the project and its first measurement. Bounds `[0, 10]` for gainers and `[-10, 0]` for non-regressions, STC ~8s+0.08s, an 8-move balanced opening book **supplied by the harness** (D-32 ships none in the engine), adjudication on; tighten to `[0, 5]`/`[-5, 0]` inside the top 200 and `[0, 3]`/`[-3, 1]` inside the top 30. **No functional patch merges without a passing SPRT**, the only exception being a bug fix proved correct by perft or a mirror test. Evaluation weight changes carry no exemption: D-29 makes them generated `const` tables, so a retuned weight compiles into the binary and moves `bench` like any other functional change. D-22 fixes the first reference point from this side — the harness must exist before the first selectivity patch, because the **unpruned** PVS + TT + quiescence + ordering baseline is what every later pruning test regresses against and cannot be reconstructed once selectivity is in.

**Reference:** [Sequential Probability Ratio Test](chessprogramming-org-reference-data/markdown/Sequential_Probability_Ratio_Test.md), [OpenBench](chessprogramming-org-reference-data/markdown/OpenBench.md), [Cutechess-cli](chessprogramming-org-reference-data/markdown/Cutechess-cli.md), [Match Statistics](chessprogramming-org-reference-data/markdown/Match_Statistics.md), [LOS Table](chessprogramming-org-reference-data/markdown/LOS_Table.md), [Engine Testing](chessprogramming-org-reference-data/markdown/Engine_Testing.md)

### D-42. Test suites as secondary signals

**Decision:** **Win at Chess** and the **null-move test positions** run as fast smoke tests in CI — the latter specifically as the zugzwang check on D-22's null-move guard, a class of bug that costs games and that no general suite isolates. **Silent but Deadly** supplies quiet positions for D-29's Texel tuning, noting that D-29 cannot run its first pass until D-20's quiescence search exists, since the alternative to a pre-quiet suite is running each position through qsearch and tuning the leaf. **No suite result may override an SPRT verdict.** Suites detect regressions fast and cheaply — a WAC pass rate falling off a cliff finds a broken search in seconds where an SPRT takes hours — but they do not measure playing strength, and the failure mode is well documented: suite-chasing quietly replaces real testing, because the feedback is immediate and the number moves. Writing the subordination rule down is the whole decision; without it the suites are a liability rather than a signal. STS, Bratko-Kopec, ERET and Nolot stay available on demand without being gates.

**Reference:** [Test-Positions](chessprogramming-org-reference-data/markdown/Test-Positions.md), [Win at Chess](chessprogramming-org-reference-data/markdown/Win_at_Chess.md), [Strategic Test Suite](chessprogramming-org-reference-data/markdown/Strategic_Test_Suite.md), [Silent but Deadly](chessprogramming-org-reference-data/markdown/Silent_but_Deadly.md), [Bratko-Kopec Test](chessprogramming-org-reference-data/markdown/Bratko-Kopec_Test.md), [Eigenmann Rapid Engine Test](chessprogramming-org-reference-data/markdown/Eigenmann_Rapid_Engine_Test.md), [Null Move Test-Positions](chessprogramming-org-reference-data/markdown/Null_Move_Test-Positions.md), [Lasker-Reichhelm Position](chessprogramming-org-reference-data/markdown/Lasker-Reichhelm_Position.md)

### D-43. Role of the local position corpus

**Decision:** **`derived.db` is the oracle for anything numeric** — Texel labels (D-29), the mirror-symmetry corpus (D-28, whose `Position::mirror()` is exercised over the whole corpus), the legal-move oracle behind the first of D-40's two differentials and the position corpus for the second, and now D-39's bench position selection. It is built locally by `build_derived.py` with recorded provenance: Stockfish 16.1, fixed depth 14, `Threads=1`, `ucinewgame` before every position, engine/depth/source-hash/build-date in a `meta` table, verified reproducible 400/400 across independent runs. `chess_analysis.db` is used **only** as the FEN source and for its derived features: its `evaluation` column is of undocumented engine and depth, White-relative, with 1,100 rows holding a *TEXT* mate score in an INTEGER column and a tail that overstates Stockfish by a median 11.0× above 2000 cp, so fitting on it would encode its errors as Voyager's evaluation; branch on `typeof(evaluation)='integer'` if it is read at all. **One D-4 point is settled rather than left to be re-argued:** using `sf_cp`/`sf_mate` as **labels** for supervised tuning is categorically not the copying of a "tuned parameter set" D-4 forbids — no parameter, table, or line of code is transcribed. The cost it does carry is different and real, namely that it imports Stockfish's biases and caps improvement at its level, which is why D-29 plans replacement by self-play labels rather than treating it as optional. **The corpus is now load-bearing for the functional signature**, not only for tuning and testing, which is exactly why D-39 commits the selected FENs instead of a query. Two traps to encode in the harness: SQLite returns bitboards as *signed* 64-bit, so round-trip anything with h8 set; and `result` is non-null only for the 47 terminal positions, where a mate score of 0 carries no sign. Both DBs stay read-only, and the vendored Stockfish 16.1 is a GPLv3 **test fixture** never linked into or distributed with Voyager (D-4). Retuning after an engine or depth change means rerunning `build_derived.py` (resumable, ~55 min on 10 workers) and re-checking with `verify_derived.py`.

**Reference:** [Automated Tuning](chessprogramming-org-reference-data/markdown/Automated_Tuning.md), [Test-Positions](chessprogramming-org-reference-data/markdown/Test-Positions.md)

### D-44. Speed measurement and profiling discipline

**Decision:** `bench` at fixed depth (D-39) is the **functional signature**; the **median wall-clock time** of N runs of that same bench, on an otherwise idle machine with a pinned CPU governor, is the **speed metric**. A speedup patch must leave the node count **byte-identical** and reduce median time; if it changes the node count it is functional and needs an SPRT (D-41). Splitting the two measurements is what makes "faster" and "stronger" separately falsifiable — NPS alone is confounded, since a change that searches more nodes per second while searching *worse* nodes looks like an improvement — and the byte-identical rule enforces the split mechanically rather than by judgment. A single timing run rather than a median is dominated by scheduler noise at the effect sizes that matter. The position set and depth never change without a version bump, since every historical comparison hangs off them. Four questions are parked here rather than left open, and are the first work this discipline exists for: D-6's packed `[u8; 64]` mailbox, D-10's incremental piece-square accumulator, D-14's staged move picker, and D-27's pawn hash. Each leaves `bench` untouched — the picker by explicit construction, the pawn hash because it is a pure cache — so timing alone decides them and no argument can. For the pawn hash that invariant does double duty: a pure cache that changes the node count is a *wrong* cache, so `bench` equality is simultaneously its sharpest correctness test.

**Reference:** [Optimization](chessprogramming-org-reference-data/markdown/Optimization.md), [Search Statistics](chessprogramming-org-reference-data/markdown/Search_Statistics.md), [Nodes per Second](chessprogramming-org-reference-data/markdown/Nodes_per_Second.md)

### D-45. Versioning, releases, and rating lists

**Decision:** Semantic-ish versioning with a release cut whenever accumulated SPRT gain over the last release exceeds roughly **30 Elo** — a gap a human opponent would notice and a rating list can resolve, where a version per merged patch produces noise meaningless outside the project. Ship **per-architecture binaries** (the `v3` baseline and an optional `v4`, per D-2) plus source. Submit to **CCRL/CEGT** once past a first stable release: self-play Elo systematically overstates gains against other opponents, so an external list is the only measurement in the project not biased by Voyager playing itself. Rating lists require stable, reproducible, book-free binaries — which D-32, D-34 and D-39 already guarantee for their own reasons. **This entry is what makes Voyager a distributed work**, which is what gives D-4's license its teeth and what made D-33's tablebase choice a real constraint rather than a preference: a GPL-3.0 dependency would force these binaries to GPL-3.0 and undo D-4's permissive licensing, and since rating-list submission requires distributable binaries there is no configuration in which Voyager avoids the question by not shipping.

**Reference:** [Playing Strength](chessprogramming-org-reference-data/markdown/Playing_Strength.md), [Engine Testing](chessprogramming-org-reference-data/markdown/Engine_Testing.md), [Match Statistics](chessprogramming-org-reference-data/markdown/Match_Statistics.md)

## Decision order — now the build order

Every stage below is decided. What remains is dependencies between the *work*, not preferences:
each stage depends on the ones above it.

1. ~~**Frame the project** — D-1, D-4, D-2, D-5.~~ **Done** (2026-09-04). Nothing could be evaluated as "better" until the target was written down; it now is, in [`voyager-architecture-and-design.md`](voyager-architecture-and-design.md). D-3 (rules scope) was settled alongside them.
2. ~~**Fix the invariants that everything else assumes** — D-8 (square mapping), D-26 (score units and sentinels).~~ **Done** (2026-09-04). These were pure conventions; getting them wrong is silently expensive. D-26's layout reserves D-33's tablebase band, derives phase from D-10's material counts, and leaves D-17's fail-soft headroom.
3. ~~**Board and movegen** — D-6, D-7, D-9, D-10, D-11, D-12, D-13, D-15, D-40.~~ **Decided** (2026-09-04). **Building D-40's perft is the next work in the project** — before a single line of search, and including both required differentials: D-12's `derived.db` legality check and D-20's evasion set-equality check.
4. ~~**Protocol and clock, minimum viable** — D-35, D-37, D-31, D-38, and D-36's v1 option surface (`Hash`, `Threads`, `Move Overhead`, `Ponder`), which D-31 reads for `Move Overhead`.~~ **Decided** (2026-09-04). The engine must be _playable_ before it is strong, because D-41 needs it to be; `position`, `go`, `setoption`, `bestmove`, `info` and `option` are the surface still to write.
5. ~~**Testing infrastructure** — D-41, D-39 (`bench`), D-44, D-42, D-43.~~ **Decided** (2026-09-04). Stand it up before the search gets interesting; it is what makes every later change measurable rather than argued. D-39's one-time bench selection from `derived.db`, and committing the resulting FENs, happens here; the `bench` *command* is a search at fixed depth and necessarily lands with the search in stage 6.
6. ~~**Search core** — D-16, D-17, D-18, D-19, D-23, D-20, D-21.~~ **Decided** (2026-09-04), along with ~~D-14~~. The decisions are settled; writing the search is not. Two obligations land here before the first node is searched: `Position::is_pseudo_legal(Move)` (D-19) and the evasion generator plus its D-40 differential (D-20).
7. ~~**Evaluation core** — D-25 (v1 = HCE), D-27, D-28, D-30, D-29.~~ **Decided** (2026-09-04). The decisions are settled; writing the evaluation is not. The first Texel pass (D-29, labelled from D-43) additionally depends on D-20's quiescence search existing, which places it later than this stage suggests.
8. **Selectivity, one SPRT at a time** — ~~D-22~~ **decided** (2026-09-04): the landing order and the one-SPRT-per-feature rule are settled, the eight SPRTs themselves are the work. D-36's `tune` registry lands with the first of them, since every selectivity feature ships a registered parameter. The unpruned baseline from stage 6 is the reference point and cannot be reconstructed later.
9. **Scale out** — ~~D-24~~ (Lazy SMP) **decided** (2026-09-04) and now an implementation task rather than a question, since v1 already owns no global mutable state; then SPSA tuning over D-36's registry (search parameters only, per D-29 — the v1 option surface landed in stage 4 and the registry with stage 8), D-33 (tablebases), and D-25's **NNUE phase**, which is now an implementation phase rather than an open question: the architecture is decided, only the network details (deferred, below) are not. Then D-45.
10. ~~**Not now** — D-32 (book), D-34 (persistence), D-45 (releases).~~ **Decided** (2026-09-04): no book and no persistence, both settled as permanent rules rather than postponed questions. D-45's release process begins once there is something to release.

## Deliberately deferred

These look like pre-development decisions and are not. Do not spend time on them before the engine plays and can be measured.

- The specific list of evaluation terms and their initial weights (D-29's tuner decides, emitting them as committed `const` Rust source). The material imbalance table (D-27) is likewise unblocked but not v1 — D-11 already provides its key, and there are no imbalance terms yet for it to hold.
- Reduction and margin constants for LMR, futility, and null move (SPSA, after D-36).
- Contempt value, `MultiPV`, `UCI_ShowWDL`, and other cosmetic protocol surface. (`UCI_Chess960` is not deferred but excluded — D-3.) D-18 keeps the root move list first-class specifically so `MultiPV` stays an additive change, and D-23/D-30 route every draw through one function so contempt is a one-line change; neither is worth arguing about before then.
- NNUE architecture details — feature set, bucket count, layer sizes, quantization scheme. These matter enormously, but only once D-25's second phase begins; the only thing that must be decided now is that make/unmake can carry a per-ply accumulator.
- The packed `[u8; 64]` mailbox (D-6), the incremental piece-square accumulator (D-10), the staged move picker (D-14), and the pawn hash (D-27). These four are deferred rather than open: every one is a speedup that leaves the `bench` node count byte-identical — the picker by explicit construction, the pawn hash because a pure cache that changes the node count is a wrong cache — so D-44's timing discipline decides them and no argument can.
- Countermove and continuation history (D-21). These are v2 SPRT items, not open questions: the indexing convention, the shared `history_bonus(depth)` scale, and the mailbox lookup for the moving piece are all fixed now, which is what keeps them additions rather than a refactor.
- Which GUI to use for manual play.
- Opening book format (D-32 settled that none ships; the format question only arises if that is ever revisited).
- Syzygy adoption details beyond the licensing constraint D-33 fixed — when it lands, and verifying `pyrrhic-rs`'s upstream provenance at that point.

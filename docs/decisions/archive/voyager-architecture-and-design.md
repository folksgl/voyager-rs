# Voyager — Architecture and Design

The settled record of Voyager's design decisions. Its counterpart,
[`voyager-engine-key-decisions.md`](voyager-engine-key-decisions.md), archives the 45 questions —
what the real candidates were and what each one would have cost; this file holds the answers, the
reasoning that produced them, and what each one constrains.

**How to use this.** Read this file first — it is meant to bring a session up to speed without the
decisions document open alongside it. A decision recorded here is **settled**: revisit it only with
a stated reason, which in practice means an SPRT result or a profile, not an argument. Reopening one
means amending the entry here _and_ the corresponding `**Decision:**` line in the decisions document
in the same change, so the two never drift.

Decision ids (`D-1` … `D-45`) are shared between the two files.

**Status:** Group A (project frame, D-1 – D-5), Group B (board representation, D-6 – D-11),
Group C (move generation and representation, D-12 – D-15), Group D (search architecture,
D-16 – D-24), Group E (evaluation, D-25 – D-30), Group F (time management and external knowledge,
D-31 – D-34), Group G (interface, I/O and observability, D-35 – D-39), and Group H (testing and
development process, D-40 – D-45) are decided. **All 45 decisions are settled.**

---

## Project frame (D-1 – D-5)

### D-1. Purpose and target strength

**Decision.** Voyager is a **competitive engine** with a staged target: **v1 ≈ 2000 Elo,
single-threaded, hand-crafted evaluation**; **v2 adds NNUE and Lazy SMP**.

**Why.** It is the only choice that makes the rest of the decisions document binding rather
than advisory. A learning vehicle can decline NNUE, SMP, and a testing budget and still be a
success; a competitive engine cannot, and "clean" is allowed to lose to "fast" when an SPRT
says so.

**Alternatives rejected.** _Learning vehicle_ — correctness and clarity dominate, with no
obligation to adopt NNUE, SMP, or tablebases; rejected because it makes every decision below
advisory. _Research platform_ — optimizes for swappable components and instrumentation, at a
measurable cost in NPS. _Competitive with no stated ceiling_ — same obligations, but nothing to
measure the roadmap against.

**What it constrains.** SPRT self-play becomes mandatory for every functional patch (D-41), and
the CPU-hours to run it are a real project cost. NNUE is on the roadmap (D-25), which is why the
board must be able to carry a per-ply accumulator even in v1. Multithreading is on the roadmap
(D-24), which is why no global mutable search state may ever exist.

### D-2. Language, toolchain, unsafe policy, and CPU baseline — _hard to reverse_

**Decision.**

- **Rust**, `stable` toolchain, edition 2024, `rust-version = "1.85"`.
- **Confined unsafe.** The workspace lint stays `unsafe_code = "forbid"`. A named allowlist of
  crates — expected to be transposition-table access, attack-table indexing, and SIMD inference,
  and nothing else — opts out of the workspace lint and sets `deny` locally. Every `unsafe` block
  carries a `// SAFETY:` comment stating the invariant it relies on.

  > **Amended 2026-09-04 by D-19.** The *policy* above is unchanged. What narrows is the
  > parenthetical expectation of who ends up on the list: D-19 implements the lockless-XOR
  > transposition table in safe Rust with `[AtomicU64; 2]` and `Relaxed` access, so the TT is
  > **not** an allowlist site. The expected membership is now attack-table indexing (and only as
  > a D-44 speedup, not by necessity) and SIMD inference. The first crate that actually needs
  > `unsafe` is therefore expected to be D-25's NNUE inference crate, in Voyager's second phase —
  > which means the workspace may well reach a playing engine with zero `unsafe` in it.
- **CPU baseline `x86-64-v3`** — AVX2, BMI1/BMI2, FMA, MOVBE assumed present, on top of v2's
  `popcnt` (`lzcnt` and `tzcnt` come with BMI1, in v3 itself). An optional `v4` (AVX-512) release
  build on top; **no runtime dispatch in v1**, and **no `v2` build** — pre-Haswell Intel and
  pre-Excavator AMD are not supported.

**Why.** Rust gives memory safety by default on everything that is not a hot path, and the hot
paths are few and identifiable in advance. Forbidding unsafe everywhere would foreclose SIMD NNUE
inference (D-25), which is load-bearing for the D-1 target — the lock-free transposition table was
the other expected case until D-19 found a safe formulation for it — while a blanket allowance gives
up the property that makes Rust worth choosing. An allowlist keeps the audit surface small and
namable.

`x86-64-v3` is a 2013-and-later Intel / 2015-and-later AMD requirement, which is a safe floor
for any machine that would run a competitive engine, and it puts AVX2 in the baseline — the
width NNUE accumulator updates and layer inference (D-25) actually want, without a second code
path. Per-arch builds avoid the indirect-call cost and complexity of runtime dispatch.

**A v3 baseline does not make `PEXT` the default.** `PEXT` is fast on Intel and on Zen 3 and
later, but was microcoded and slow on AMD Zen 1–2 — which are v3 parts. Baselining v3 makes
`_pext_u64` always *available* and therefore tempting; it is still only a **compile-time
alternative** to magic bitboards, never a replacement (bears on D-7). The development machine
here is a Zen 3 (Ryzen 5 5600X), where `PEXT` is fast — which is exactly the configuration that
would hide a Zen 1–2 regression, so any `PEXT` path needs a magics comparison before it ships.

**Alternatives rejected.** _C/C++_ — the community default, with the most reference code and
tooling, and the most copy-paste risk against D-4. _Unsafe forbidden everywhere_ — 100% safe Rust,
rejected because it forecloses SIMD NNUE inference; per D-19 it would not have foreclosed the
lock-free TT. _Deferring the unsafe question to the first profile_ — risks re-auditing hot code
after it is written. _Baseline `v1` or `v2`_ — more portable, but no AVX2 in the baseline. _Runtime
dispatch from one binary_ — avoids shipping several artifacts, at the cost of indirect calls in hot
paths.

**What it constrains.** Everything; reversal is a rewrite.

**Follow-ups in `voyager-rs/`:**

- The workspace `forbid` cannot be relaxed by an inner attribute — `forbid` outranks any local
  `allow`/`deny`. The first crate that needs unsafe must therefore opt out of
  `[lints] workspace = true` and declare its own lint table. Do this when that crate is created,
  not before.
- Document the `v3`/`v4` `RUSTFLAGS` (or release profiles) when the first release is cut
  (D-45).

### D-3. Rules scope and draw adjudication — _hard to reverse_

**Decision.** **Standard chess only.** Castling may be hardcoded to the E1/G1/C1 squares with
fixed rook files, and the existing 4-bit `CastlingRights` encoding stands.

Draw handling is an independent axis, and all three draw types are adjudicated **in-engine**:

- **Fifty-move rule** — halfmove clock tracked in the position's irreversible state.
- **Repetition** — **twofold** inside the search (any repetition above the root scores as a
  draw), **true threefold** at the root.
- **Insufficient material.**

Stalemate is not a fourth rule to track — it falls out of move generation — but its return joins
these three at D-30's single `draw_score(ply)` site.

**Why (scope).** This departs from the decisions document, which recommends designing
Chess960-capable from day one. The trade accepted here is a simpler generator, a simpler move
encoding, and a simpler FEN surface now, against a costly retrofit if Chess960 is ever wanted —
that retrofit touches move generation, make/unmake, Zobrist, and perft simultaneously. Recorded
deliberately so it is not silently re-litigated.

**Why (draws).** Twofold-in-search is standard: waiting for a true threefold inside the tree
loses tempo and mis-scores forced repetitions, while the root needs real threefold to match the
rules of the game being played.

**Alternatives rejected.** _Chess960-capable representation from the start_ (the document's
recommendation) — castling expressed as king-takes-own-rook with arbitrary start files, FEN
accepting X-FEN/Shredder castling fields, `UCI_Chess960` shipping later; rejected for the
simpler generator, move encoding, and FEN surface. _Full Chess960 in v1_ — same, plus the
Chess960 perft suite and protocol option up front. On draws, the rejected alternative is
deferring any of the three to the GUI or waiting for true threefold inside the search.

**Consequences for open decisions.** Standard-only moves several downstream defaults away from
what the decisions document recommends:

| Open decision | Document's recommendation (assumes Chess960) | What D-3 makes it instead |
| --- | --- | --- |
| D-13 move encoding | Castling as king-takes-own-rook | King-to-G1/C1 |
| D-36 UCI options | Expose `UCI_Chess960` | Not applicable |
| D-38 notation | Accept X-FEN / Shredder-FEN castling fields; `e1h1` when Chess960 is on | Standard FEN castling field; always `e1g1` |
| D-40 perft | Standard suite **plus** Chess960 positions | Standard suite only |

D-23 (repetition detection) and D-30 (draw scoring) inherit the draw semantics above.

### D-4. License and originality policy

**Decision.** **MIT OR Apache-2.0** (dual, already declared in `voyager-rs/Cargo.toml`), plus a
written originality rule:

- Algorithms and ideas may be read from any engine and **reimplemented** from the wiki
  description or from first principles.
- **Never copied:** source code, magic tables, tuned parameter sets, opening books, and neural
  nets.
- The provenance of any net, book, or tuned parameter set that ships is recorded in-repo.
- The vendored Stockfish binary under `test-chess-positions/stockfish/` is **GPLv3** and is a
  **test fixture only** — never linked into Voyager, never bundled with a release.

**Why.** Permissive licensing keeps the engine usable by anyone, but it is only honest if no
GPL-derived artifact ever enters the tree. The community treats clones as a serious offense, and
"read and reimplement" is the line that keeps the distinction clear and checkable.

**Alternatives rejected.** _GPLv3_ — Stockfish-compatible, and the only license under which a
Stockfish-derived NNUE trainer output could be used; rejected because permissive licensing keeps
the engine usable by anyone. On originality, the rejected poles are _never-read_ (needlessly
strict — the wiki exists to be read) and _free copying_ (produces a clone, which the community
treats as a serious offense).

**What it constrains.** Stockfish-lineage NNUE nets and trainer outputs are **not** usable
(bears on D-25, D-29) — Voyager's net, when it exists, is trained from Voyager's own data
pipeline. Determines what may be distributed at all (D-45).

### D-5. Module boundaries and crate layout

**Decision.** **Keep the existing five-crate workspace.** New crates (`movegen`, `eval`,
`search`) join the same one-way graph as they land.

```
core <- bitboard <- fen
  ^
  \--- uci
engine -> { core, bitboard, fen, uci }
```

Invariants: `voyager-core` has **no dependencies**; nothing depends on `crates/engine`;
`crates/engine` is the only crate that owns I/O. Cross-crate inlining relies on the workspace's
`lto = "thin"` with `codegen-units = 1` in the release and bench profiles.

**Why.** This departs from the decisions document, which recommends consolidating to
`voyager-core` (board, movegen, eval, search) plus `voyager-uci`. The split already exists,
already works, and already carries per-crate rules in `voyager-rs/.claude/rules/`; the document's
argument against fine-grained crates — that the boundaries will be wrong before the first
rewrite — is a real risk, but a cheaper one to correct later than the split is to rebuild. The
consolidation option stays available if a boundary ever blocks an optimization; that would be
the stated reason required to reopen this.

**Alternatives rejected.** _`voyager-core` + `voyager-uci` only_ (the document's
recommendation) — board, movegen, eval, and search in one crate, protocol in the other; fewer
boundaries to get wrong, but it discards a working split and its per-crate rules. _A single
crate_ — least ceremony, hardest to test movegen and eval in isolation and to link from a tuner
or perft harness.

**What it constrains.** How testable movegen and eval are in isolation, and whether the tuner
(D-29) and the perft driver (D-40) can link the core directly — all of which the current layout
supports. Requires LTO to stay on in release builds, or hot cross-crate calls stop inlining.

---

## Board representation (D-6 – D-11)

Decided 2026-09-04, reviewed against the existing `voyager-rs/` tree. The decisions document
calls this "the least reversible group." Two of the six ratify code that already exists — D-6's
board layout and D-8's square mapping; one, D-10, departs from that document's recommendation and
says so, in two places.

### D-6. Core board representation — _hard to reverse_

**Decision.** Piece-centric **bitboards plus a redundant `[Option<Piece>; 64]` mailbox** and
per-color occupancy. The existing eight-board layout stands: two color boards at `0..2`, six
colorless piece-kind boards at `2..8`, with `pieces(color, kind)` the intersection of the two.

**Why.** The redundancy is standard practice, not a compromise: bitboards answer "where are the
rooks" set-wise, the mailbox answers "what is on e4" in one load, and each is a poor substitute
for the other. The mailbox pays for itself in make/unmake (D-9) and SEE (D-21); the bitboards are
what make evaluation and NNUE input generation tractable at all (D-25). The eight-board layout
costs one extra AND per query against twelve separate color×kind boards, and buys the colorless
queries — "every rook" for pin detection, "every pawn" for the pawn key — for free.

The mailbox element type stays `Option<Piece>` — 2 bytes via a niche in `PieceKind`, so 128 B and
two cache lines — rather than packing to `[u8; 64]`. Under make/unmake the mailbox is not copied
per node, so the saving is one cache line of residency pressure, not one per node; and the field is
private behind `piece_at` and `put` in `crates/bitboard/src/position.rs`, so the packed form stays a
ten-line change behind an unchanged `piece_at` signature. It is a speedup that does not move the
`bench` signature, which makes it D-44's call rather than this one's.

**Alternatives rejected.** _10x12 mailbox_ — the simplest correct generator, hopeless at the
set-wise eval queries an HCE and NNUE both need. _0x88_ — free square-relation lookups from a
coordinate difference, but dated on 64-bit hardware and no help to eval. _Bitboards with no
mailbox_ — forces a six-board scan to answer "what is on this square", the hottest lookup in the
engine. _Packed `[u8; 64]` mailbox_ — 64 B and one cache line; deferred to D-44, not rejected.
_Colorless `[Option<PieceKind>; 64]`_ — also 64 B with no encoding, but puts a bitboard
load-and-test inside `piece_at`, and NNUE feature indices need `(color, kind, square)` anyway.

**What it constrains.** Every remaining decision in this group, the attack generator (D-7),
evaluation structure (D-25, D-26), and NNUE feasibility. The most expensive decision in the
document to reverse.

### D-7. Sliding-piece attack generation — _hard to reverse_

**Decision.** A **classical ray-walk** first, kept permanently as a perft oracle; **fancy magic
bitboards** as the shipped path behind the same trait; `PEXT` behind a compile-time feature that
is never the default. Magic constants are **checked in as literals**, and the ~840 KiB of attack
tables are built from them by `const fn` at compile time. An offline developer binary searches
for magics; a test re-verifies every checked-in constant against the ray-walk.

**Why.** Magics are one multiply, one shift, and one load — the fastest common choice — and the
ray-walk is trivially correct, so keeping both hands D-40 a differential oracle for free rather
than as extra work. `PEXT` cannot be the default even though D-2's `x86-64-v3` baseline makes
`_pext_u64` unconditionally available: it is microcoded and slow on AMD Zen 1–2, which are
themselves v3 parts. The development machine here is a Zen 3, where `PEXT` is fast — exactly the
configuration that would hide that regression.

Searching for magics is too slow for const evaluation and must never happen at startup, so the
constants are literals. Deriving the tables from them is cheap, deterministic const work, which
keeps ~840 KiB of derived data out of both the repository and a build script.

**Alternatives rejected.** _`PEXT` as the shipped path_ — Zen 1–2, above. _Black-magic
fixed-shift variants_ — ≈692 KiB against ≈840 KiB; a memory optimization to measure later, not a
starting point. _Kindergarten / hyperbola quintessence_ — far smaller tables and better cache
behavior for a few more operations per query; the right answer if the attack tables turn out to
be the cache problem, which is a D-44 question. _Kogge-Stone fills_ — branchless and computes
many sliders at once, but suited to whole-board eval patterns rather than per-piece movegen.
_Ray-walk as the shipped generator_ — far too slow; retained as the oracle instead. _`build.rs`
generation_ — a build-time step in every dependent crate and slower cold builds, for no
reproducibility gain over const evaluation. _Startup magic search_ — non-deterministic startup
cost and a moving `bench` baseline.

**What it constrains.** Movegen inner loops, attack-table memory footprint and cache profile,
whether the optional `v4` build can differ from the v3 baseline, and D-40's differential perft.

### D-8. Square mapping and bit ordering — _hard to reverse_

**Decision.** **Little-Endian Rank-File** — a1 = 0, h8 = 63, `sq = rank*8 + file`, north = `<<8` —
through the single `Square` newtype that `crates/core/src/square.rs` already implements.
Direction shifts get named helpers, so no raw `<<8` appears outside one module. Bitscans use
`trailing_zeros` and `count_ones` directly, relying on the D-2 baseline for `tzcnt` and `popcnt`.

**Why.** LERF is what essentially every published bitboard snippet and every Chess Programming
Wiki page assumes, so it is the mapping under which borrowed logic can be cross-checked rather
than mentally transposed. A late flip is the worst class of bug in this document: the engine
still runs, it just plays badly. Naming the shifts is what stops the mapping leaking — a raw
`<<8` is unreviewable, `north(bb)` is not. This ratifies the existing code.

**Alternatives rejected.** _Big-endian rank mapping_ (a8 = 0) — makes FEN parsing marginally
simpler and every cross-check against the wiki harder. _De Bruijn multiplication_ and _table
lookup_ bitscans — only relevant if the CPU baseline excluded `tzcnt`, and D-2's does not; kept
as a documented fallback, not shipped.

**What it constrains.** Every table, every shift, and every piece of copied-in-spirit wiki logic
in the engine.

### D-9. Make/unmake vs. copy-make — _hard to reverse_

**Decision.** **Make/unmake** against a single mutated `Position`, with an explicit `StateInfo`
stack holding the irreversible fields: castling rights, en-passant square, halfmove clock, the
Zobrist keys (D-11), the captured piece, and the checkers and pin masks.

**Why.** Copy-make is trivially correct and genuinely competitive while a position is ~200 bytes,
but the comparison inverts the moment NNUE accumulators arrive (D-25) — and D-1 puts them on the
roadmap. Choosing copy-make now means paying to convert later, at exactly the point in the
project where the search is hardest to keep stable. The inverse bugs make/unmake invites are
silent, but they are precisely what perft (D-40) catches, and D-10 puts a `debug_assert!`
recompute on every incremental field.

**Alternatives rejected.** _Copy-make_ — no unmake code at all, but the copy cost grows with the
accumulator. _Hybrid_ (copy the small irreversible state, mutate the boards, restore by unmake) —
this is what `StateInfo` already is; the distinction is naming, not design.

**What it constrains.** The search recursion signature; the threading model (D-24 — each thread
needs its own `Position` **and** its own `StateInfo` stack, since neither can be shared); the
NNUE accumulator strategy; and move-list storage (D-15), which becomes per-ply on a stack.

### D-10. What is maintained incrementally

**Decision.** Incremental inside make/unmake: the **main, pawn, and material Zobrist keys**
(D-11) and **per-kind material counts**. **Game phase is derived from those counts, not stored.**
Check and pin masks are recomputed per node. The **piece-square-table accumulator is deferred**
to a profile (D-44) rather than shipped in v1. Every incremental field carries a `debug_assert!`
that recomputes it from scratch, enabled in perft and test builds.

_Two departures from the decisions document's recommendation_, which listed a stored phase value
and a packed mg/eg PST score among the incremental fields. Neither ships.

**Why.** The five candidates are not five decisions of equal weight. Zobrist keys are not a
choice at all — recomputing a key is 32-plus XORs per node, and incrementality is the entire
point of the scheme. Material counts change only on captures and promotions, which are exactly
the irreversible events `StateInfo` already snapshots, so the inverse is one increment.

Phase is a pure function of those counts — four multiply-adds over N/B/R/Q. Storing it separately
buys nothing and adds an inverse to get wrong.

The PST accumulator is the real judgment call, and the one field that changes on **every** move
rather than only on irreversible ones, so it carries by far the largest inverse surface. It buys
v1 a single lookup in place of a 32-square loop at a point where eval runs at nearly every
quiescence leaf, which is a genuine win — but it becomes dead code when NNUE lands (D-25), and
D-25 forces a per-ply accumulator slot into make/unmake regardless. PST can land in that slot
later at the same cost as building it now, so a profile decides rather than an argument.

**Alternatives rejected.** _Zobrist keys only_ — the smallest correctness surface, but it pushes
material and phase recomputation into eval, which runs at nearly every node. _A stored phase
field_ — see above. _The PST accumulator in v1_ — deferred to D-44, not rejected outright.
_Incremental check and pin masks_ — "incremental" is a misnomer there: pins change on any slider
move and on any move of a blocking piece, so the inverse degenerates into recomputation, and
D-12 may require them at every node anyway.

**What it constrains.** The cost of make/unmake; whether eval can be made lazy (D-27); and the
shape of D-26's game-phase model, which must be a pure function of the material counts.

### D-11. Zobrist key design — _hard to reverse_

**Decision.** Three **64-bit** keys — **main, pawn, and material** — hashing piece-on-square, side
to move, castling rights, and the en-passant **file only when a pseudo-legal en-passant capture
actually exists**. The tables are generated by a **fixed-seed `const fn` PRNG at compile time**:
no checked-in literals, no build script.

**Why.** The pawn key pays for itself in v1 — pawn-structure terms are the most expensive part of
an HCE and the most cacheable, with pawn-hash hit rates above 90% (D-27), and the cost is one XOR
pair on pawn moves only. The material key is the weaker case today, since D-10's incremental
counts can answer D-30's drawish-material recognition and D-33's probe gating directly and
collision-free; it is taken anyway so that a material hash table later needs no make/unmake
change, and so make/unmake is not reopened twice.

Hashing the en-passant file unconditionally is a bug rather than a nicety: it gives
otherwise-identical positions different keys and silently loses every transposition between them.

Compile-time generation from a fixed seed gives exact reproducibility — which D-39 needs, since
`bench` node counts are comparable across builds only if the keys are — without either ~800 opaque
literals under review or a build script in the dependency chain.

**Alternatives rejected.** _Main key only_ — blocks D-27's pawn cache until a key is retrofitted.
_Main + pawn_ — defers the material key until something reads one; rejected in favor of not
touching make/unmake twice. _A runtime PRNG_ — destroys `bench` reproducibility. _Checked-in
literal tables_ — equally reproducible, at the cost of ~800 opaque numbers under review. _Keys
wider than 64-bit_ — a wider key would cut the genuine-collision rate over a large TT, but D-19
already folds the whole 64-bit key into every entry, which catches index aliasing and torn reads,
and validates every TT move with `is_pseudo_legal` besides — both cheaper than doubling every key.

**What it constrains.** TT correctness (D-19), repetition detection (D-23), the pawn and material
caches (D-27), tablebase probe gating (D-33), and the reproducibility of `bench` (D-39).

---

## Move generation and move representation (D-12 – D-15)

Decided 2026-09-04. Unlike the two groups above, this one is genuinely greenfield — there is no
`Move` type and no movegen crate in `voyager-rs/`, so nothing here ratifies existing code. One of
the four departs from the decisions document's recommendation.

### D-12. Legal vs. pseudo-legal move generation — _hard to reverse_

**Decision.** **Pseudo-legal generation with a lazy `is_legal(m)` test**, applied as the move
picker yields each move, so moves never reached after a beta cutoff are never verified. Checker
and pin masks are still computed once per node (D-10). En passant is special-cased.

_A deliberate departure from the decisions document's recommendation of fully legal generation._

**Why.** Both options need the same absolute-pin bitboard: the cheap legality test — "is this
piece pinned, and is it moving off its pin ray" — reads exactly the masks constrained generation
would have read. So the fork is not "compute pins or not"; it is whether generation is narrowed by
them or moves are verified on the way out. Verifying lazily wins because it compounds with D-14's
staged picker: with reasonable ordering roughly 90% of cut-nodes cut on the first move, so one or
two moves get tested instead of thirty-five. It is also the path Stockfish takes.

En passant is the one case no pin mask predicts, under either option: capturing en passant removes
**two** pieces from a single rank, so it can expose a horizontal discovered check on the king. It
is the classic perft bug and needs its own test rather than falling out of the mask logic.

**The cost this accepts.** Perft stops being an independent oracle. Under fully legal generation
perft counts the generator directly; under pseudo-legal, perft must apply the same `is_legal`
filter the search applies, so a filter bug agrees with itself and perft still passes. The
mitigation is not optional: `derived.db` holds 64 precomputed **legal**-move bitboards per position
for _both_ colours over 200,000 real FENs (D-43), produced by Stockfish and never exposed to
Voyager's filter. That differential is the independent legality check this decision gives up, and
D-40 now requires it rather than suggesting it. D-7's ray-walk oracle does not substitute — it
validates attack generation, not legality.

**Alternatives rejected.** _Fully legal generation_ — nothing illegal is ever produced, node counts
are exact without filtering, evasion generation falls out for D-20, and perft stays an independent
oracle; rejected for the per-node cost it pays at every node whether or not the moves are ever
tried. _Pseudo-legal with an eager check after make_ — the simplest generator, but it pays a
make/unmake for every generated move including the ones a cutoff never reaches. _Staged legality as
a separate mechanism_ — this is what the chosen option already is, once D-14's picker exists.

**What it constrains.** Node-count semantics (D-39: `nodes` counts legal moves searched, never
pseudo-legal moves generated), the shape of the generator, quiescence check-evasion handling
(D-20), how much work D-14's staging can skip, and what perft can and cannot prove (D-40).

### D-13. Move encoding

**Decision.** Packed 16-bit `Move(u16)` — `from` (6 bits), `to` (6 bits), `flag` (4 bits) — with
the standard flag layout: bit 3 marks a promotion, bit 2 marks a capture, and the low two bits
carry the promotion piece. Castling is encoded **king-to-G1/C1** (per D-3). `Move::NONE` is
`Move(0)`, the a1→a1-quiet encoding, which movegen can never produce. Ordering scores live in a
parallel array, never inside the move.

**Why.** Sixteen bits is what the consumers want: D-19's TT entry budgets 16 bits for the best
move, and D-21's killer, countermove, and continuation tables are large enough that doubling the
element size is real memory. The moving and captured pieces are one array load from the D-6
mailbox, which is a large part of what that mailbox is for. The standard flag layout makes
`is_capture` and `is_promotion` single-bit tests and the promotion piece a two-bit field, which
matters because D-21 evaluates them on every move it scores.

A sentinel rather than a type niche keeps `Move::new` infallible and const-constructible. The
`NonZeroU16` alternative would make `Option<Move>` two bytes and stop `NONE` being read as a real
move, but it forces a fallible constructor for the single unreachable a1→a1-quiet encoding, and
the workspace bans `unwrap` outside `#[cfg(test)]`.

**Alternatives rejected.** _32-bit or struct `Move`_ carrying moving piece, captured piece, and an
ordering score — fewer mailbox loads, at double the size in every move list and TT entry.
_`Move(NonZeroU16)`_ — a niche-optimized `Option<Move>` and a stronger type, at the cost of a
fallible constructor for an encoding that cannot occur. _King-takes-rook castling_ — not required
once D-3 excluded Chess960.

**What it constrains.** TT entry layout (D-19), killer and countermove tables (D-21), and the
`bench` signature indirectly, since move ordering reads the flag bits. D-3 already accepted that
adding Chess960 later would mean re-encoding castling and re-auditing movegen, make/unmake,
Zobrist, and perft together.

### D-14. Bulk vs. staged move generation

**Decision.** A **bulk generator first**, then a **staged picker** with incremental selection sort
— pick the highest-scored remaining move on each call, never fully sort — built on the same
primitive generation functions. The search loop is written against the picker's iterator interface
from the start, so the swap is local.

Two constraints beyond what the decisions document asked for. The picker must yield **exactly** the
sequence the bulk path yields — generate, score with D-21's scoring function, sort fully, apply the
**same** `is_legal` filter — so swapping it in leaves the `bench` node count byte-identical; and a
differential test asserts the picker's sequence equals that filtered, sorted bulk sequence. Note
what the first constraint requires: incremental selection sort is not stable, so the ordering key
must be a **total** order — ties broken by the move's own value or its generated index — or picker
and sorted bulk list can legally disagree on equal-scored moves and move `bench`.

**Why.** The bulk generator is not optional — D-40's perft needs one, and perft comes before any
search — so the only question is what the search uses, and the answer can be deferred without cost.
The byte-identical constraint is what makes the deferral safe: it turns the picker from a
functional change needing an SPRT (D-41) into a pure speedup measured by timing (D-44). Without
that constraint the picker would silently change the search tree and every measurement across the
swap would be incomparable.

The differential test matters more under D-12 than it would otherwise. The legality filter now
lives in the pick loop rather than in the generator, so the picker is correctness-critical code,
not merely an optimization.

**Alternatives rejected.** _Bulk generate then sort, permanently_ — simplest, but wastes quiet-move
generation at cut-nodes, which is most of them. _Full sort per node_ — wasted work when only the
first two moves are usually tried. _Staged from the start_ — builds the stateful stage machine
before perft can validate anything it produces.

**What it constrains.** The search inner-loop shape, where ordering scores are computed, how much
D-21 costs, and — because of D-12 — where legality is enforced.

### D-15. Move-list storage

**Decision.** A fixed-size `[Move; 256]` with a parallel `[i32; 256]` score array, one per ply, on
the stack inside the move picker. No allocation anywhere in the search.

**Why.** 256 is the accepted bound for a **pseudo-legal** move list, which is what D-12 makes this
array hold — the often-quoted 218 is the maximum *legal* move count and is not the relevant bound
here. `i32` scores stay `i32` because the ordering key stacks a TT-move sentinel, SEE values, and
gravity-bounded history together, which overflows `i16`.

At 1536 bytes per ply this has a consequence for D-24: Rust spawns threads with a 2 MiB stack by
default, which is not a budget to inherit silently, so Lazy SMP threads must set `stack_size`
explicitly.

**Alternatives rejected.** _Per-thread arena with a ply stack pointer_ — one allocation at thread
start, contiguous, and it keeps stack frames small; a reasonable second choice if the staged picker
turns out to want to hold state across plies. _Heap `Vec` per node_ — allocation in the hottest
loop in the engine.

**What it constrains.** The stack-depth budget per search thread (D-24), and the picker's internal
interface (D-14).

---

## Search architecture (D-16 – D-24)

Decided 2026-09-04. Nine decisions, and the group every later section reads from. Two depart from
the recommendation in
[`voyager-engine-key-decisions.md`](voyager-engine-key-decisions.md): D-19 implements the
lockless transposition table in safe Rust rather than as an unsafe-allowlist site, and D-20 writes
a dedicated evasion generator rather than reusing the full generator. Both departures are recorded
with the cost they accept.

Like Group C, Group D ratifies no existing code: there is no search, no transposition table, and
no move picker in `voyager-rs/`.

### D-16. Search paradigm — *hard to reverse*

**Decision.** Depth-first negamax alpha-beta. Every other decision in this document assumes it.

**Why.** This is not a live fork once Groups B and C are settled, and the reason is sharper than
"everyone does it." A best-first tree expands by policy rather than by cutoff, so the machinery
Groups C and D exist to exploit is dead weight to it: D-12's lazy legality filter buys nothing
without beta cutoffs, and D-14's staged picker and all of D-21's ordering have nothing to order for.
Choosing MCTS would strand D-12 through D-15 and D-21 as a block. It would also invalidate D-25's
hand-crafted evaluation, because MCTS without a policy-and-value network is not competitive, and a
network implies GPU inference and a training pipeline that D-1's target does not fund. The entire
body of technique this document then spends six sections on — transposition tables, null move,
late move reductions, quiescence — exists only inside alpha-beta.

**Alternatives rejected.** *MCTS / best-first* — the AlphaZero and Leela lineage; viable only with
a policy+value net, and it strands Groups C and D as noted. *Hybrids (MCαβ, B\*, conspiracy
numbers)* — research interest rather than competitive practice, and no reference material to build
against.

**What it constrains.** Literally the rest of the engine.

### D-17. Alpha-beta variant, bound convention, and root windows

**Decision.** Principal variation search — a full window on the first move, null-window scouts on
the rest, re-search on fail-high — with **fail-soft** bounds. Aspiration windows at the root
(roughly ±25 cp initially, widening exponentially on failure) once the search is otherwise stable.

One constraint comes with fail-soft and is not optional: **the TT bound flag is derived at a
single store site** from comparing the returned score against the original window, never set
independently at each return path.

**Why.** PVS is near-free given the move ordering D-21 provides, and it is the variant every
pruning and reduction technique in D-22 is written against. Fail-soft's payoff is concrete rather
than aesthetic: a fail-low node returns the best score it actually found instead of just `alpha`,
which gives D-19's table a tighter upper bound and gives an aspiration re-search a real value to
re-center on instead of only the knowledge that it failed.

Fail-soft's cost is equally concrete, which is why the single-store-site rule is part of the
decision. The classic bug is returning a *pruned* score — from null-move, futility, or reverse
futility — as though it were a genuine bound on the subtree. That does not crash, does not fail
perft, and does not show up anywhere except as strength the engine never had. Deriving the flag
once, from the window, makes it structurally impossible for a pruning return to mislabel itself.

Fail-soft also constrains D-26, the next decision in the order: scores now legitimately return
from outside `[alpha, beta]`, so the sentinel layout needs `INFINITE` strictly greater than `MATE`
with headroom, and clamping happens only at the root.

**Alternatives rejected.** *Plain alpha-beta* — the baseline; strictly fewer cutoffs than PVS for
no simplicity gain once ordering exists. *MTD(f)* — repeated null-window probes; heavy pressure on
D-19's replacement policy, awkward with an unstable evaluation and with D-31's time management,
and its re-search pattern makes D-39's `bench` node count hard to reason about. *Fail-hard* —
clamping every return into the window is substantially harder to get wrong and makes a mislabeled
pruning return impossible, but it discards information at every TT store and leaves aspiration
re-searches blind; converting to fail-soft afterwards means re-auditing every return path and
every store, which makes fail-hard effectively permanent.

**What it constrains.** D-19's bound semantics, all of D-22's pruning margins, aspiration and
re-search logic, and D-26's sentinel headroom.

### D-18. Iterative deepening and PV extraction

**Decision.** Iterative deepening from depth 1, mandatory — it is what feeds D-21's ordering and
what makes D-31's time management possible. The principal variation is collected in a **triangular
PV table**, copied up at PV nodes. `MultiPV = 1` in v1, with the root move list kept as a
first-class structure so MultiPV is an additive change rather than a search rewrite.

The table is 256 × 256 × 2 = **128 KB** at D-26's 256-ply maximum, and it lives in D-24's
heap-allocated `ThreadData` — **not** on the search stack.

**Why.** Walking D-19's table from the root to recover the PV needs no bookkeeping at all, which
is its entire appeal, and it is wrong often enough to be a debugging liability: bucket replacement
plus aging overwrites interior entries, so the reported line is routinely truncated and sometimes
belongs to a different position. D-39 makes `info` output the primary debugging instrument, and an
instrument that lies occasionally is worse than one that costs a copy at PV nodes only — which is
a vanishing fraction of nodes.

The placement rule matters because of arithmetic already fixed elsewhere. D-15 puts 1536 bytes of
move and score arrays on the stack **per ply**, which is roughly 393 KB at full depth; adding
128 KB of PV table to the same stack is how a search thread discovers Rust's 2 MiB default the
hard way. On the heap, in `ThreadData`, it costs nothing and is per-thread by construction.

**Alternatives rejected.** *Walking the TT from the root* — no bookkeeping, unreliable output.
*MultiPV in v1* — real value for analysis, but it changes root search structure and D-39's `info`
contract while adding nothing to playing strength; keeping the root move list first-class buys the
option without paying for it now.

**What it constrains.** D-39's `info` correctness, D-37's ponder-move extraction, and the
`ThreadData` layout in D-24.

### D-19. Transposition table design — *hard to reverse*

**Decision.** 16-byte entries in 4-entry buckets aligned to a 64-byte cache line. Each entry is
`[AtomicU64; 2]`. One word is `data` — D-13's 16-bit packed move, a 16-bit score, a 16-bit static
evaluation, an 8-bit depth, and a packed generation-plus-bound byte, which is exactly 64 bits. The
other is `key ^ data`, carrying the **full** 64-bit key; it is the entry's verification word, and
there is no separate key-signature field, because there is no room for one and no need. Replacement
within a bucket scores by `depth + 2 * (age match)`. Mate scores are adjusted by ply on **both**
store and probe. The static eval is stored, not recomputed.

**The lockless-XOR scheme is implemented in safe Rust**, with `Relaxed` load and store on both
words: a torn read fails verification instead of returning a corrupt move. The bucket carries its
own alignment — `#[repr(align(64))] struct Bucket([AtomicU64; 8])`, four entries to a cache line,
which a bare `Vec<AtomicU64>` cannot guarantee — and the table is an `Arc<Vec<Bucket>>`. It is the
only *search data* shared between threads (D-24); the one other piece of cross-thread state is
D-37's `AtomicBool` stop flag, which is control rather than data.

A probe therefore requires a validator that does not yet exist: **`Position::is_pseudo_legal(Move)`**,
applied to every TT move before it is played, followed by the normal `is_legal` test.

**Why.** Verification is not optional. D-11 fixes the key at 64 bits and the table is indexed by the
low bits of it, so unrelated positions land in the same bucket constantly; folding the whole key
into the entry catches that aliasing and a torn read at once, in one word and one comparison — a
narrower signature would catch the aliasing and not the tearing, and would not fit besides. Storing
the static eval is likewise forced rather than chosen: D-22's reverse futility and several other
heuristics read it at every node, and recomputing an evaluation to make a pruning decision defeats
the pruning. Aging is what keeps a depth-preferred table from ossifying over a long game, and
`depth + 2 * (age match)` is the standard compromise that prefers deep entries without letting
stale ones become permanent.

**Safe Rust is a departure from the recommendation, and the recommendation was inherited
framing.** The decisions document listed lockless XOR as one of D-2's named unsafe-allowlist
sites, which is correct for the C++ engines the technique comes from — C++ has no cheap way to
express "racy read, verified afterwards" without undefined behaviour. Rust does. Two `AtomicU64`
with `Relaxed` ordering give exactly the same guarantee with *defined* semantics rather than a
data race, and on x86-64 a relaxed 64-bit atomic load or store lowers to a plain `mov` — the same
instruction stream the unsafe version would emit. The unsafe version buys no performance and costs
an allowlist entry plus a permanent audit surface. Its accepted cost is small and worth naming:
`AtomicU64` is not `Copy`, so the table cannot be a `[Entry; N]` and clearing on `ucinewgame` is a
loop of relaxed stores rather than a `memset` — and a large `Hash` allocation zero-writes its pages
on the way in, which is wanted anyway.

**The `is_pseudo_legal` obligation is D-12's bill arriving.** Full-key verification makes a wrong
hit rare rather than impossible: two positions that genuinely share a 64-bit Zobrist key are
indistinguishable to the table, and across the billions of probes a long game accumulates that stops
being hypothetical. Under fully legal generation the search would catch it for free by checking
membership in the generated list. Under D-12 the search plays the TT move *before* generating
anything — that is the entire point of the TT move — so it needs an explicit validator. This sits on
the critical path of the very first search node and is named in no other entry.

**Alternatives rejected.** *A 16-bit key signature instead of the XOR word* — Stockfish's shape, and
it cannot coexist with the XOR scheme here: the listed payload already fills `data` exactly, and a
signature narrow enough to fit would not catch a torn read. *Unsafe lockless XOR via `UnsafeCell`
and raw pointers* — what the document assumed and what C++ engines do; identical machine code, one
more allowlist crate.
*A plain non-atomic array for a single-threaded v1* — the simplest possible v1, rejected because
it makes Lazy SMP a change to the TT's type and every call site rather than a change to how
threads are spawned, which is exactly the retrofit D-24 exists to prevent. *Always-replace* —
trivial, but discards depth that many threads paid for under D-24. *Two-tier (one depth-preferred
plus one always-replace)* — a reasonable scheme, but a 4-entry bucket with an age-and-depth score
subsumes it with one policy instead of two. *10-byte packed entries (Stockfish's shape)* — more
entries per megabyte, at the cost of unaligned access and packing games that fight the atomic
representation this decision depends on.

**What it constrains.** D-24's threading model, every D-22 heuristic that reads `staticEval`,
`hashfull` reporting, D-26's mate-score arithmetic and its exclusion of D-33's tablebase band from
ply adjustment, D-2's expected unsafe allowlist (amended above), and D-14's picker, whose first
stage is the TT move gated by `is_pseudo_legal`.

### D-20. Quiescence search scope

**Decision.** Stand-pat first, then captures and queen promotions, ordered by MVV-LVA and filtered
by SEE ≥ 0, with delta pruning and an absolute depth cap. SEE is the swap-list algorithm, shared
with D-21's ordering. **No checks in quiescence for v1** — adding them is a later SPRT experiment.

In-check nodes use a **dedicated evasion generator** — king moves, captures of the checking piece,
and interpositions along the check ray — not the capture-only path and not the full generator.
Once written it serves in-check nodes in the **main** search too, and D-14's picker gains an
evasion stage set that replaces the normal stages when the side to move is in check.

**Why.** A capture-only horizon search is the minimum that fixes the horizon effect for material,
and queen promotions cost nothing to include and change tactical outcomes. SEE ≥ 0 filtering and
delta pruning are what keep the qsearch tree from dominating the node count; checks in qsearch
without both of them reliably explode it, which is why they wait for an SPRT rather than ship
unmeasured.

The evasion generator is a departure from the recommendation, chosen deliberately. It produces far
fewer moves per in-check node than generating everything and filtering, and because in-check nodes
occur throughout the main search and not only in quiescence, the generator is not qsearch-only
machinery — most of its cost is repaid outside the decision that motivated it.

**The cost is a third generation path, and D-12 already made that class of bug hard to catch.**
Under pseudo-legal generation with a lazy filter, perft is self-consistent rather than independent
(D-40): a wrong evasion generator and the filter that follows it can agree with each other while
both being wrong.

**The mitigation is exact, cheap, and required rather than suggested.** A differential test
asserts that for every in-check position, the evasion generator's output filtered by `is_legal` is
**set-equal** — not merely count-equal — to the full generator's output filtered by `is_legal`.
That is a total check against a generator that already exists, it needs no external oracle, and it
runs over `derived.db`'s in-check positions (D-43) alongside the legal-move differential D-12 made
mandatory. D-40 names both.

**Alternatives rejected.** *Reusing the full pseudo-legal generator and filtering at in-check
nodes* — no new generation path, one less thing for D-40 to prove, and one less picker stage set;
rejected for the node cost at every in-check node in the whole search, not just in quiescence.
*Captures only, no promotions* — marginally simpler, mis-scores promotion tactics. *Checks at the
first one or two qsearch plies in v1* — catches real tactics, but unmeasurable before D-41 exists
and prone to node explosion.

**What it constrains.** Node counts and therefore D-39's `bench` signature, tactical strength,
D-25's assumption that the evaluation only ever sees quiet positions, D-14's picker stage sets,
and a second required differential in D-40.

### D-21. Move ordering scheme and history tables

**Decision.** v1 orders: TT move → winning captures by MVV-LVA → two killer moves per ply →
remaining quiets by butterfly history indexed `[side][from][to]` → losing captures. SEE
**partitions** the captures here, it never filters them: a capture with SEE < 0 is a legal move and
is still searched, last. SEE as a filter — dropping the move outright — belongs only to D-20's
quiescence path, where the horizon is the point. Countermove and one ply of continuation history
are v2 additions, each behind its own SPRT.

Three conventions are fixed **now**, not when the tables are written:

- Butterfly history is `[side][from][to]`; continuation history, when it arrives, is `[piece][to]`
  indexed by the previous move's `[piece][to]`.
- A single shared gravity-bounded `history_bonus(depth)` performs every update, so one scale
  governs every table.
- **Ordering reads the moving piece from D-6's mailbox**, because D-13's `Move(u16)` does not
  carry it.

**Why.** The v1 set is the smallest ordering that makes PVS worth having; without a TT move and
MVV-LVA captures, PVS's null-window scouts fail high constantly and cost more than they save.
SEE walks D-6's mailbox square by square, which together with make/unmake (D-9) is a large part of
what the redundant mailbox is there for.

The conventions are fixed early for one reason: D-22's late move reductions reduce *by* history
score, so changing the scale later invalidates every tuned reduction at once. A single
`history_bonus` is what makes the scale one number instead of several.

The mailbox lookup is a consequence worth stating plainly, because it is easy to discover late.
Butterfly indexing needs only `from` and `to`, which the move supplies. Continuation history needs
the *piece* that made the previous move, and there is no piece in a 16-bit move (D-13) — so the
ordering code reads it from the mailbox. That is a second job for the redundant array alongside
SEE, and settling it now is what keeps continuation history a v2 addition rather than a v2
refactor.

**Alternatives rejected.** *Countermove and continuation history in v1* — threading the
continuation-history stack through the search from the start avoids a later invasive retrofit, the
same shape of problem as D-25's accumulator slot; rejected because it adds a large untuned surface
before D-41's harness exists to say whether any of it helps, and makes the first working search
harder to debug. *Shared history tables under SMP* — cheaper memory, rejected outright by D-24's
no-global-mutable-state rule. *`[piece][to]` butterfly history* — a legitimate alternative
indexing, rejected to keep butterfly and continuation history on visibly different axes.

**What it constrains.** D-22's LMR reduction formula, D-14's picker stage order, and the
`ThreadData` contents in D-24 — roughly 32 KB of butterfly history per thread.

### D-22. Selectivity: what prunes, reduces, and extends — and when it lands

**Decision.** A *process* decision, not a technical one. Build a correct, **unpruned** PVS + TT +
quiescence + move-ordering baseline and SPRT-measure it **first**. Then add, one SPRT test at a
time and in this order: mate-distance pruning → null-move pruning → reverse futility → late move
reductions → late move pruning → futility → internal iterative reductions → singular extensions.

Every selectivity feature ships with a UCI-exposed parameter (D-36) so it is SPSA-tunable later,
and no selectivity feature enters without a passing SPRT (D-41).

**Why.** Selectivity is where engines gain most of their strength and where they lose it silently.
Every technique here trades correctness for depth; none of them can be evaluated by reading the
code, and several of them look like improvements while costing Elo. The ordering is by
strength-per-risk: mate-distance pruning is provably safe, null move is the largest single gain,
and singular extensions are last because they are the hardest to get right and depend on
everything above them being stable.

Two interactions are worth recording before the code exists. Null-move pruning needs a "side has
non-pawn material" query for its zugzwang guard, which D-10's incremental per-kind material counts
already answer directly. And under D-17's fail-soft convention, a null-move fail-high returns a
score from a search of a position that cannot legally arise — it must never be stored as a mate
bound, which is exactly what D-17's single-store-site rule prevents.

Late move pruning carries a D-12 consequence already propagated into the entry: it must count
moves that **passed `is_legal`**, not moves the picker iterated past, or the tuned thresholds stop
meaning what they were tuned to mean.

**Alternatives rejected.** *Building selectivity alongside the baseline search* — faster to a
strong-looking engine, and it makes every subsequent measurement meaningless, because there is no
unpruned reference point to regress against. *Adding several techniques per SPRT* — cheaper in
machine time, and it makes an Elo loss unattributable.

**What it constrains.** How much of the engine's strength is verifiable at all. D-41's harness
must exist before the first selectivity patch, which is why it sits earlier in the decision order.

### D-23. Repetition and graph-history interaction

**Decision.** A single stack of D-11 main keys, shared by the game history and the search path,
living alongside D-9's `StateInfo` stack in D-24's `ThreadData`. It is scanned backward by at most
the halfmove clock. A position repeated **once** above the root — twofold, not threefold — returns
a draw score, and that return goes through D-30's single `draw_score(ply)` function rather than a
hardcoded zero.

**Why.** Irreversible moves bound the scan, which is what makes the naive backward walk cheap
enough to do at every node: the halfmove clock is an exact upper bound on how far back a repetition
can possibly be. One stack rather than two removes the class of bug where the game history and the
search path disagree about what has been seen.

Twofold is the standard choice and is technically wrong — a position seen once above the root is
not yet drawn — but the alternative costs real strength. Waiting for the third occurrence makes the
engine repeat a position it could have avoided, burning tempo to discover a draw it already had the
information to predict. Graph-history interaction means D-19's entries can be wrong about draws
regardless; nearly every engine accepts this, and the cost of not accepting it is a much more
complicated table.

Routing through `draw_score(ply)` costs nothing now and is what makes D-30's contempt a
one-function change instead of an audit of the repetition, fifty-move, stalemate, and
insufficient-material paths at once. The default stays exactly 0, which D-39's `bench`
reproducibility requires.

**Alternatives rejected.** *A hash-indexed repetition table* — constant time instead of a bounded
scan, at the cost of extra state to keep synchronized through make/unmake and across D-24's
threads; the bounded scan is already cheap. *Threefold semantics inside the search* — rule-correct,
loses tempo. *Separate game-history and search-path structures* — clearer ownership, one more
invariant to violate.

**What it constrains.** The search signature (it needs the ply and the game-history offset),
D-38's `position … moves` handling, and D-30's draw-scoring choke point.

### D-24. Parallel search model — *hard to reverse*

**Decision.** **v1 is single-threaded**, but every shared-state decision is made now as though
Lazy SMP were already here:

- D-19's transposition table is the only *search data* shared between threads — an
  `Arc<Vec<Bucket>>` of `AtomicU64` words, safe by construction. The one other piece of cross-thread
  state is D-37's `AtomicBool` stop flag, which is control rather than data.
- Everything mutable lives in a per-thread, heap-allocated `ThreadData`: the `Position` with its
  own `StateInfo` stack (D-9), D-23's repetition key stack, D-21's history tables and killers,
  D-18's 128 KB triangular PV table, and the node counter.
- **No global mutable state anywhere.**
- Spawned search threads set `stack_size` explicitly at **8 MiB**.

When Lazy SMP arrives it is spawning threads and adding a `Threads` UCI option. The scheme itself
is Lazy SMP: threads search the same root at varied depths and orderings, communicating only
through the shared table.

**Why.** Single-threaded v1 is not conservatism, it is measurement. SPRT results (D-41) come
faster per core from a deterministic engine, and a nondeterministic search is materially harder to
debug during the exact period when the search is most likely to be wrong. What is *not* deferrable
is state ownership: retrofitting per-thread state into an engine built on globals means touching
every search function, and it is the single most common reason engines stay single-threaded longer
than their authors intended.

Lazy SMP rather than YBWC is the right target to build toward. Its time-to-depth scaling is worse,
but its *strength* scaling past eight cores is competitive and it requires no split points, no work
stealing, and no thread synchronization beyond the table — Stockfish moved to it in 2016 for
exactly this reason.

The 8 MiB stack figure starts from arithmetic and then adds margin deliberately: D-15 places 1536
bytes of move and score arrays on the stack per ply, roughly 393 KB at D-26's 256-ply maximum, and a
recursion frame per ply sits on top of that. It fits inside Rust's 2 MiB default only if nothing
else grows, which is not a budget to inherit silently — and D-18's PV table stays off the stack
precisely so this number does not have to grow further.

Determinism has one more consequence, recorded in D-39: SMP search results are nondeterministic, so
the `bench` signature is defined as single-threaded.

**Alternatives rejected.** *Lazy SMP from day one* — no retrofit at all, at the cost of
nondeterministic results during the period when correctness is least established. *YBWC / ABDADA /
DTS* — better speedup in principle, far more machinery, and D-1's target does not need it.
*Globals now, per-thread state later* — simpler v1 code, and the retrofit this decision exists to
prevent.

**What it constrains.** Everything about state ownership; D-39's `bench` determinism; D-37's
threading model, whose stdin reader and `AtomicBool` stop flag are already the shape this assumes.

---

## Evaluation (D-25 – D-30)

Decided 2026-09-04. Two entries depart from the recommendation in
[`voyager-engine-key-decisions.md`](voyager-engine-key-decisions.md): D-25 drops the trait
boundary the document put in front of the evaluation, and D-26 drops the packed score word.
Both departures trade a micro-optimization or a piece of structure for something the workspace's
own rules make more valuable — a call site with no indirection, and a representation with no
sign-correction bug in it.

Like Groups C and D, Group E ratifies no existing code: there is no evaluation, no `Score` type,
and no tuner in `voyager-rs/`.

### D-25. Evaluation architecture — *hard to reverse*

**Decision.** A hand-crafted evaluation for v1 — material, piece-square tables, pawn structure,
mobility, king safety — exposed as a **concrete function**, `evaluate(&Position) -> Score`. No
trait, no `dyn`, no indirection at the call site. NNUE is Voyager's second phase, and the only
thing it requires of the design now is a **per-ply accumulator slot**, which D-24's `ThreadData`
already provides as heap-allocated per-ply state.

**Why.** HCE first is the standard path for a reason that survives contact with D-1's target: it
is debuggable, explainable, tunable with a few hundred parameters by D-29's offline tuner, and it
remains useful after NNUE arrives as a labeller and a sanity check. NNUE is what closed the gap to
AlphaZero-class play for CPU engines, and it is also a training pipeline, a data pipeline, and a
quantized SIMD inference path — none of which can be built before there is an engine strong enough
to generate the data.

**Dropping the trait is a departure, and the reason is the call site.** A `dyn` boundary costs an
indirect call at the leaf of every search path — the single hottest call in the engine — in a v1
that has exactly one implementation to dispatch to. D-44's timing discipline would flag that
immediately, and there would be nothing to do about it short of removing the trait. NNUE does not
need a `dyn` boundary to land: what it needs is the accumulator slot, which is a different
mechanism entirely and one that already exists. If two implementations ever have to coexist in one
binary, a monomorphized generic gives the same structure at no runtime cost, and that is the change
to make then rather than the cost to pay now.

Two constraints from Group A are already binding and are restated here because they shape the
second phase: per D-4, Stockfish-lineage nets and trainer outputs may never be used, so Voyager's
net is trained end to end from its own pipeline (D-29); and per D-2, AVX2 is in the baseline, so
inference needs no second code path. The inference crate is expected to be the **first** crate in
the workspace that needs `unsafe` at all, since D-19 resolved the transposition table off D-2's
allowlist — which means Voyager can plausibly reach a playing engine with zero `unsafe` in it.

The accumulator slot is load-bearing twice over: D-10 deferred the HCE piece-square accumulator
into it, so if a profile (D-44) says v1 wants one, it lands in the same slot rather than in a
second mechanism.

**Alternatives rejected.** *NNUE in v1* — a much stronger evaluation and an impossible one to
build first, since it needs data that only a working engine produces. *The eval behind a `dyn`
trait* — the document's recommendation; runtime switchability v1 has no use for, paid for at the
hottest call site in the engine. *A monomorphized generic now* — no runtime cost, but it forces the
eval type into every search signature before a second implementation exists to justify it.

**What it constrains.** D-29's tuning method, D-27's caching (largely irrelevant once NNUE lands),
D-4's position on nets, and the per-ply state layout in D-24.

### D-26. Score units, tapering, and the game-phase model

**Decision.** Centipawns externally, as UCI requires. Internally a plain
**`struct Score { mg: i16, eg: i16 }`** with derived arithmetic — not a packed word. Tapering is
continuous, by a 0–24 phase value **derived** on each call from D-10's incremental material counts
as `min(24, N + B + 2R + 4Q)` over both sides.

The sentinel layout, fixed now because four settled decisions constrain it:

```
INFINITE          = 32001
MATE              = 32000     mate band:   [31744, 32000]
MATE_IN_MAX_PLY   = 31744     = MATE - MAX_PLY
TB_WIN            = 31743     TB band:     [31487, 31743]
TB_WIN_IN_MAX_PLY = 31487     = TB_WIN - MAX_PLY
MAX_PLY           = 256       normal eval: |score| < 31487
```

**Search arithmetic is `i32`** even though every value above fits in an `i16`.

**Why.** This entry is mostly arithmetic rather than preference, because the constraints on it
were all settled earlier. D-33 needs a tablebase win/loss band distinct from both mate scores and
normal scores. D-17 chose fail-soft, so scores legitimately return from outside `[alpha, beta]` —
`INFINITE` must sit strictly above `MATE` with headroom and clamping happens only at the root.
D-19 adjusts mate scores by ply on store and probe, and the TB band must be exempt from that,
because a tablebase win is not a distance to mate. D-10 makes phase a pure function of the
material counts. The layout above is what satisfies all four at once: everything fits in `i16`
with room to spare (`i16::MAX` is 32767) so negation never overflows, and the bands are ordered so
a single comparison classifies a score.

The `i32` rule for search arithmetic is the part that is easy to get wrong later rather than now.
Scores fit in 16 bits; *intermediate expressions* do not, because D-22's futility and reverse
futility compute `alpha + margin`, and a margin tuned upward by SPSA will eventually push that past
`i16::MAX`. Storing 16-bit and computing 32-bit costs nothing and removes the failure mode.

**Dropping the packed score is a departure, and the reason is a specific bug.** Packing eg into
the high half of an `i32` and mg into the low half lets both accumulate in one add, which is why
the trick exists. Extraction then needs a sign correction, because the low half borrows from the
high half — and getting that subtly wrong produces an evaluation that is off by one in the midgame
half, is completely plausible in every position, and passes every test not specifically written to
catch it. Two named `i16` fields with derived arithmetic cost one extra instruction that the
compiler will very likely vectorize away, and they match a workspace running `clippy::pedantic`
with `unsafe_code = "forbid"`.

Continuous interpolation rather than discrete phase buckets is not a close call: buckets create
evaluation discontinuities, and the search's entire job is finding and exploiting discontinuities.

**Alternatives rejected.** *Packed `Score(i32)`* — the document's recommendation and the standard
C++ idiom; one instruction cheaper, one sign-correction bug class more expensive. *Millipawns or
arbitrary internal units scaled at output* — more resolution for the tuner, at the cost of a
conversion on every UCI report and a constant translation burden when reading any external
reference. *Discrete phase buckets* — cheaper than interpolation, and it hands the search
discontinuities to exploit. *A single untapered term set* — simpler, and it cannot express that a
king belongs in a corner in the opening and in the centre in the endgame.

**What it constrains.** Every evaluation term, the PST layout, D-29's parameter vector, D-19's and
D-22's mate arithmetic, D-33's reserved band, and D-39's `score cp` / `score mate` reporting.

### D-27. Evaluation caching

**Decision.** A pawn hash table from the start, **per-thread, in D-24's `ThreadData`**. It caches
only terms that are a pure function of the pawn structure. The material table is unblocked — D-11
already provides its key — but is not v1. **No full evaluation hash and no lazy evaluation.**

**Why.** Pawn structure depends only on pawns, so the pawn hash hits very often and is the
highest-value cache in the engine; D-11 already settled the separate pawn key, so it exists
already. Caching matters marginally more here than it otherwise would, because D-10 deferred the
incremental piece-square accumulator and the evaluation recomputes that term until a profile
(D-44) says otherwise.

Per-thread rather than shared is what keeps D-24's invariant intact: D-19's transposition table is
the only *search data* shared between threads, which is what holds the concurrency audit surface
to one table. A shared pawn hash would genuinely hit more often — Lazy SMP threads search heavily
overlapping trees — but it would need the same lock-free verification treatment as the TT for a
table that is small enough to duplicate per thread at single-digit megabytes.

The purity rule is not a stylistic preference; it is the bug this cache is famous for. Anything
cached under a pawn key must depend on pawns and nothing else — a passed-pawn term that accounts
for a blockading knight is *not* a function of the pawn structure, and caching it produces wrong
evaluations only in positions where the key collides with a different piece placement.

No full eval hash: D-19 already stores the static evaluation in the TT entry precisely so D-22's
pruning heuristics never recompute it, and a second table would duplicate that store for no gain.
No lazy evaluation: it introduces evaluation errors that are indistinguishable from bugs, and it
interacts badly with exactly those heuristics that read `staticEval`.

**Alternatives rejected.** *A shared pawn hash* — better hit rate under SMP, at the cost of a
second lock-free structure and D-24's single-shared-table invariant. *A full evaluation hash* —
subsumed by D-19's stored static eval. *Lazy evaluation* — a real speedup in engines that can
afford the risk; here it makes evaluation errors and bugs indistinguishable. *A material
imbalance table in v1* — unblocked but premature, since there are no imbalance terms yet.

**What it constrains.** The contract that evaluation is a pure function of the position, and one
more `ThreadData` field. Nothing here reopens the board: D-11 already provided both keys.

### D-28. Evaluation perspective and symmetry

**Decision.** Scores are **side-to-move relative**, as negamax requires, and the evaluation is
**strictly colour-symmetric**: `eval(pos) == -eval(mirror(pos))` exactly, enforced by a test over
`derived.db`'s position corpus (D-43). Contempt is kept out of the evaluation entirely and applied
only at D-30's draw-scoring points.

This requires a primitive that does not exist: **`Position::mirror()`** — flip the ranks, swap the
colours, and mirror the castling rights and the en passant square with them.

**Why.** The mirror test is the single most useful evaluation regression test there is. It is one
assertion, it runs over a corpus that already exists, and it catches an entire class of bug —
a term that is written for White and silently wrong for Black — which is otherwise found only by
losing games in ways nobody can attribute. Asymmetric evaluation has real history behind it
(deliberate king-safety pessimism, contempt folded into the score), but it forfeits this test and
it interacts unpredictably with D-19's table, which is shared between colours and stores scores
that both sides read.

`mirror()` is called out explicitly because the two fields that get it wrong are the two that are
not a plain rank flip: castling rights must swap sides as well as move, and the en passant square
must flip rank while remaining consistent with the side to move. A `mirror()` that handles only
the piece placement passes casual inspection and makes the symmetry test weaker than it looks.

**Alternatives rejected.** *Asymmetric evaluation* — historically used, breaks the mirror test,
and pollutes a colour-shared TT. *Contempt inside the evaluation* — the natural place to put it and
the wrong one; it makes every score asymmetric to buy something D-30's `draw_score(ply)` provides
at one site. *Testing symmetry on a handful of hand-picked positions* — cheaper than a corpus run
and misses exactly the irregular positions where a colour bug lives.

**What it constrains.** The validity of every score in D-19's table, and the evaluation's most
valuable regression test.

### D-29. Tuning method and the data pipeline behind it

**Decision.** Texel-style supervised tuning for evaluation weights; SPSA for search parameters;
NNUE gradient training only after v1 is SPRT-stable, with a trainer and data that are Voyager's
own (D-4).

The storage question this entry's own scope raised is answered as a **split**: Texel-tuned
**evaluation weights become generated `const` tables**, emitted by the tuner as Rust source and
committed to the repository. **Search parameters live in D-36's runtime registry**, behind the
`tune` feature and compiled out of release builds.

The first Texel pass labels against `derived.db`'s `sf_cp` / `sf_mate` — not the upstream
`evaluation` column — and is then replaced by self-play data Voyager labels itself.

**Why.** The two methods exist for different problems: evaluation weights have an offline
objective (squared error against game results over a labelled corpus) and can be tuned hundreds at
a time in minutes; search parameters have no offline objective at all and must be measured over
games, which is what SPSA is for and why it is expensive. The storage split follows the same line.
Evaluation weights change rarely, in batches, offline — so `const` tables cost nothing at runtime,
constant-fold into the evaluation, and land inside the `bench` signature, which is *correct*:
changing a weight is a functional change and needs an SPRT (D-41). Search parameters must vary
across live games within a single binary, which is precisely what a runtime registry is for.

Generated-and-committed Rust source has a property a data file does not: the binary's evaluation
is reproducible from the repository alone, with nothing external to lose or version-skew.

**Two things are recorded here so they are not re-argued later.** First, a **sequencing
constraint**: Texel tuning needs quiescent positions, so it cannot start before D-20's quiescence
search exists — either every corpus position is run through qsearch and the resulting leaf is
tuned, or positions are filtered to those where the qsearch score equals the static evaluation.
That places D-29 after the search's horizon layer, later than its position in the decision order
suggests. Second, a **D-4 question**: tuning against another engine's evaluations produces a
parameter set *derived from* that engine's output, and D-4 forbids copying "tuned parameter sets."
These are categorically different. Supervised learning from labels is not transcription of values —
no Stockfish parameter, table, or line of code enters Voyager — and the plan already replaces those
labels with self-play. What tuning against another engine *does* cost is real but different: it
imports that engine's biases and caps improvement at its level, which is why the replacement is
planned rather than optional.

Both databases stay read-only, and the `meta` row (engine, depth, source hash, build date) is
recorded alongside any tuned parameter set that ships.

**Alternatives rejected.** *All parameters as compile-time constants* — simplest story about what a
binary contains, and it makes SPSA impractical without a rebuild per configuration. *All parameters
runtime-loadable* — tunable without rebuilding, at the cost of an indirection on every evaluation
term and a `bench` signature that depends on an external file rather than on the binary. *CLOP* —
suited to a handful of parameters, superseded by SPSA here. *Labelling the first pass with the
upstream `evaluation` column* — available, but of unknown provenance and depth next to
`derived.db`'s recorded Stockfish 16.1 / depth 14 / `Threads=1`.

**What it constrains.** How evaluation weights ship, what D-36's registry contains, and when the
first tuning pass can run.

### D-30. Draw scoring, contempt, and drawish-material recognition

**Decision.** A draw is worth exactly **0** in v1, and every draw return goes through a single
`draw_score(ply)` function — the fifty-move, repetition, stalemate, and insufficient-material
returns D-3 settled as in-engine adjudications, including D-23's twofold-repetition return.
Contempt and the small odd-ply offset that discourages accepting draws are added there, later, in
one place. Drawish- and scaled-material recognition reads D-10's incremental per-kind material
counts directly. Endgame scale factors — opposite-coloured bishops and the wrong rook-pawn first —
arrive as SPRT-tested evaluation changes. Interior-node recognizers wait for D-33.

**Why.** The choke point is the whole decision. Retrofitting one later means auditing four
different return paths at once, in code that by then has pruning and extensions layered over it,
and the cost of building it now is a function call. The default must stay exactly 0 for a concrete
reason beyond taste: D-39 makes the `bench` node count the engine's functional signature, and that
signature is only reproducible if the draw score is.

Reading D-10's material counts rather than hashing a material key is both cheaper and
collision-free; D-11's material key stays in reserve for a material hash table if one is ever
built. Scale factors are the right shape for drawishness because they are multiplicative on an
evaluation rather than an absolute score — a rook ending a pawn up is not *drawn*, it is worth
less than the material says. Interior-node recognizers for KPK, KRK and KBNK are mostly subsumed
by Syzygy, so deciding them before D-33 would be deciding them twice.

**Alternatives rejected.** *A nonzero v1 contempt* — a real technique against weaker opposition,
and it breaks `bench` reproducibility before there is anything to measure. *A randomized small
draw value* — avoids repetition blindness, and makes every result irreproducible. *Absolute scores
for drawish endings instead of scale factors* — simpler, and wrong in exactly the positions where
the extra material still matters. *Interior-node recognizers in v1* — a genuine strength gain in
endgames, largely duplicated work once D-33 lands.

**What it constrains.** Where draws are scored, which is a single site by construction; D-39's
`bench` reproducibility; and D-28's rule that contempt never touches the evaluation.

---

## Time management and external knowledge (D-31 – D-34)

Decided 2026-09-04. Greenfield — no time manager, no bitbase, and no probing module exist.

### D-31. Time management model

**Decision.** The simple cap — `remaining / 20 + increment / 2` — in v1, but **structured as a
soft limit and a hard limit from the first line**, with the stability multiplier stubbed at 1.0.
The soft limit is checked between iterations (do not *start* a new iteration past it); the hard
limit is checked inside the search, subtracting D-36's `Move Overhead`. `go` supports
`wtime`/`btime`/`winc`/`binc`, `movetime`, `depth`, `nodes`, `infinite`, and `movestogo`.

Aborting: the flag (D-37) is polled every 1024 nodes and unwinds through returns, never mid-update.
The partially-completed iteration is discarded **except for its root best move**. And one rule the
options never stated: **the abort flag is checked before a transposition-table store**, not only
at the return.

**Why.** The simple cap is enough to compete and enough to run SPRT, which is all v1 needs from
it; the soft/hard structure costs nothing to write now and is what turns every later improvement —
best-move stability, score-drop scaling, node-fraction scaling — into a parameter change instead
of a restructuring. Stubbing the multiplier at 1.0 makes that literal.

Keeping the aborted iteration's root best move is not a detail: a depth-*N* search that completed
its first root move and failed high knows something depth *N-1* did not, and throwing it away
loses real information at exactly the moment the clock is tightest.

**The TT rule is the one that bites silently.** A score returned from a subtree that was abandoned
mid-search is not a bound on anything — it is whatever the search had accumulated when the flag
flipped. Storing it puts a fabricated bound into a table that survives for the rest of the game
and is consulted by every later search of that position. Checking the flag at the return but not
before the store is the natural way to write this and the wrong one.

The score-drop comparison, when it is eventually unstubbed, reads D-26's `Score` and must
special-case the mate and tablebase bands: a swing from `+300` to *mate in 4* is not a
31,000-centipawn drop, and treating it as one makes the multiplier behave randomly at the moments
it matters most.

**Alternatives rejected.** *The simple cap with no internal structure* — fewer lines now, and it
means rewriting time management rather than tuning it. *Full stability and node-fraction scaling
in v1* — real strength, unmeasurable before D-41 exists and untunable before D-36 does. *Aborting
by unwinding a panic or a separate mechanism* — a flag polled at a fixed node interval is what
D-37 and D-39's reproducibility both already assume.

**What it constrains.** Whether D-41's harness can run the engine at all, and how abort interacts
with the PV and the table.

### D-32. Opening book

**Decision.** **No internal book**, in any format. If one is ever added, a Polyglot book carries
its own Zobrist key definition entirely independent of D-11's.

**Why.** Testing frameworks supply opening suites, rating lists usually disable books, and during
development a book actively hides evaluation weaknesses by steering the engine away from the
positions that would expose them. This is the most reversible decision in the entire document,
which is the reason to spend no more time on it.

**Worth separating from D-41, because they look like the same thing and are not:** the *engine*
ships no book, and the *SPRT harness* supplies an 8-move balanced opening suite. The harness
needs varied starting positions so self-play games are not all identical; that is a property of
the test setup, not a capability of the engine.

**Alternatives rejected.** *An internal Polyglot book* — a standard format with books freely
available, and D-4 forbids shipping someone else's book anyway. *A custom Zobrist-keyed binary
book* — trivially easy given D-11, and it solves a problem Voyager does not have. *A learning
book* — records results across games, which D-34 rules out on reproducibility grounds.

**What it constrains.** Very little, deliberately.

### D-33. Endgame tablebases and bitbases

**Decision.** A **self-generated KPK bitbase in v1**: the generator is committed alongside its
output, with a test that regenerates and compares — the same pattern D-7 chose for magic tables.
**Syzygy comes later**, as a self-contained probing module behind a `SyzygyPath` UCI option, using
**`pyrrhic-rs`** (MIT, pure Rust). WDL probing inside the search, DTZ at the root.

D-26 has already reserved the score band: `TB_WIN = 31743`, running `[31487, 31743]`, immediately
below `MATE_IN_MAX_PLY` and above every reachable evaluation — **exempt from D-19's mate-score ply
adjustment**. Probe gating reads D-10's incremental material counts, so it costs nothing per node.
The KPK table changes `bench`, so it enters through D-41's SPRT, not D-44's timing.

**Why.** KPK is small, self-contained, needs no external files, and removes an entire class of
endgame blunder that no amount of search depth reliably fixes. Generating it rather than
transcribing one is what D-4 requires, and committing the generator beside its output means the
table is auditable rather than a magic blob.

**The licensing analysis is part of this decision, because it nearly went the other way.**
`shakmaty-syzygy` is the mature, popular, pure-Rust prober and is `GPL-3.0-or-later`. Rust
statically links, which is unambiguously linking, so distributing a binary that depends on it
would require that binary to be GPL-3.0 — undoing D-4's MIT OR Apache-2.0 deliberately. The
obligation attaches to **distribution**, which D-45 guarantees Voyager performs.

**Attribution does not discharge it**, and that is the question anyone will ask next. MIT, BSD and
Apache-2.0 are permissive: their price *is* attribution, so acknowledge-and-go is the entire deal.
GPL-3.0 is copyleft: its price is that the combined work carries the same license. An accurate
NOTICE file leaves the release out of compliance, because attribution was never the obligation.

Two structures would preserve permissive releases and are recorded as considered rather than
unknown. A **separate process** — copyleft reaches a combined work, so a GPL prober in its own
binary talking over a pipe is aggregation, not derivation; legally sound and useless here, because
it puts IPC on every probe inside the search. An **optional non-default Cargo feature** — official
builds never enable it, so released binaries contain no GPL code, and a user who enables it builds
for themselves, which is not distribution; a legitimate structure, unnecessary once a permissive
alternative exists. Separately, and worth stating plainly: Voyager's own *source* can stay
MIT/Apache regardless, since that is its author's copyright to license — what cannot happen is a
*distributed binary* combining it with GPL code under anything but GPL-3.0.

`pyrrhic-rs` is MIT and pure Rust, so it clears D-4 and needs no FFI — which also means no second
unsafe-allowlist crate beside D-25's inference. It is a young, small crate porting the Pyrrhic C
library, so **its upstream provenance chain is verified at adoption rather than assumed.**

**Alternatives rejected.** *No tablebase knowledge at all* — nothing to audit and nothing to
install, at the cost of the largest endgame gain available. *`shakmaty-syzygy`* — mature and
popular, and `GPL-3.0-or-later`, which is disqualifying for a distributed permissive binary. *A C
prober through FFI (Fathom)* — proven code, at the cost of a build dependency, `unsafe`, and a
second allowlist crate. *Writing Voyager's own prober from the format documentation* — permissive
by construction and squarely inside D-4's read-and-reimplement line, rejected as a multi-week
project competing with search and evaluation work to reimplement what an MIT crate already
provides. *Custom KRK/KBNK recognizers* — largely subsumed once Syzygy lands.

**What it constrains.** D-26's constant layout (already reserved), root move filtering, and
`tbhits` reporting.

### D-34. Persistent learning between games

**Decision.** **Nothing survives a game or a session.** `ucinewgame` clears the transposition
table and every history table.

**Why.** Persistence makes results non-reproducible, breaks the independence assumption SPRT
depends on, and is disallowed or silently ignored by most testing setups — so it would cost the
measurement discipline the whole project rests on in exchange for a speculative gain.

The consequence worth naming: this makes **correct `ucinewgame` handling a correctness
requirement, not a nicety.** D-39's `bench` reproducibility and D-41's SPRT independence both rest
on it, so a `ucinewgame` that forgets to clear a history table is not a minor bug — it silently
correlates games that the statistics assume are independent.

**Alternatives rejected.** *A persistent hash table* — real gains in repeated positions and
analysis, and irreproducible results. *Book learning from results* — needs D-32's book, which does
not exist.

**What it constrains.** The reproducibility guarantee behind D-39 and D-44.

---

## Interface, I/O, and observability (D-35 – D-39)

Decided 2026-09-04. **This section is not greenfield** — the first since Group B that is not.
`crates/uci` and `crates/fen` exist, and D-35 and D-38 ratify them.

### D-35. Protocol

**Decision.** **UCI only**, ratifying what `crates/uci` already is. The minimum surface comes
first — `uci`, `isready`, `ucinewgame`, `position startpos [moves …]`, `position fen <fen>
[moves …]`, `go wtime … btime … winc … binc …`, `quit` — then `stop`, `ponderhit`, and
`setoption` immediately after.

**Why.** UCI is what every GUI and every SPRT harness speaks — cutechess-cli, fast-chess, and
OpenBench all require it and none require anything else. The minimum set is small enough that a
testable engine is reachable early, which matters because D-41's harness cannot run against
anything less and every later decision is measured through it.

**Alternatives rejected.** *CECP / XBoard* — still used by some GUIs and for variant play, and it
puts more game state in the engine for no testing benefit. *Both, auto-detected from the first
input line* — extra surface area, two state machines, and no harness that needs the second one.

**What it constrains.** How soon the engine can be tested at all, and everything else in this
section.

### D-36. UCI option surface

**Decision.** v1 exposes `Hash` (default 16 MiB, range 1 – 65536), `Threads` (default 1, capped at
1 until D-24's Lazy SMP ships), `Move Overhead` (default 10 ms), and `Ponder`. `MultiPV` and
`SyzygyPath` appear when those features land. `UCI_Chess960` never appears, per D-3.

A small parameter registry — name, default, min, max, live value — declares the tunable options
and is compiled out of release builds behind a `tune` feature. Per D-29 it holds **search
parameters only**: evaluation weights are generated `const` tables and are outside the feature,
outside SPSA, and inside the `bench` signature. Per D-22, every selectivity feature ships with a
registered parameter, so each margin is SPSA-ready the day it passes its SPRT.

**One constraint the options never stated: `tune` options must not appear in a release build's
`uci` output.** Two builds that advertise different option sets are two different engines to a
harness, and `bench` comparability depends on there being one release surface.

**Why.** Deciding the registry now means new pruning margins are automatically tunable rather than
hardcoded and dug out by hand later — and "later" means after they have been tuned by hand once,
badly. `Threads` is declared but capped at 1 so the option surface does not change when SMP
arrives; only the cap does.

**Alternatives rejected.** *Hardcoded parameters, exposed when SPSA needs them* — less machinery
now, and it guarantees a mechanical pass over every margin later. *Exposing eval weights too* —
symmetric and wrong, since D-29 tunes them offline against an objective SPSA does not have. *The
registry compiled into release builds* — one binary instead of two, at the cost of an
option surface that varies with a feature flag.

**What it constrains.** How painful SPSA tuning is, and whether the harness can vary parameters
per test.

### D-37. I/O and threading model for the protocol

**Decision.** A dedicated stdin reader thread, an `AtomicBool` stop flag polled every 1024 nodes,
and the invariant that **exactly one `bestmove` follows every `go`**. `go ponder` converts to a
normal search on `ponderhit` with the clock started, without restarting. `quit` cannot deadlock
against a running search.

**Why.** Polling stdin from the search thread is awkward to do portably and gives poor `stop`
latency — and `stop` latency is what decides whether the engine hangs a tournament. The reader
thread is also the shape D-24 already assumes: the stop flag is the only *control* state shared
with the search — D-19's table is the only shared search data — and everything else lives in the
per-thread `ThreadData`.

The poll interval has a constraint that is easy to miss: polling every 1024 nodes may end a search
*earlier*, but it must never change *what is searched* at a fixed depth, or D-39's `bench`
signature stops being reproducible.

Designing this before the search loop exists is the point. Adding an abort path to a deeply
recursive search afterwards means touching every return in it.

**Alternatives rejected.** *Search on the main thread, polling stdin periodically* — no threads at
all, at the cost of portability and `stop` latency. *A blocking read with no abort flag* — simplest
of all, and the engine never answers `stop`.

**What it constrains.** D-31's abort semantics, D-24's SMP structure, and whether the engine hangs
a tournament.

### D-38. Notation and position I/O surface

**Decision.** Read and write **FEN**; read **EPD** with operations for D-42's suite runner; emit
**UCI long algebraic coordinate moves** only. This ratifies `crates/fen`, which already does FEN
and EPD through a hand-written DFA. Per D-3 the castling field is the standard `KQkq` form — no
X-FEN, no Shredder-FEN — and castling moves emit `e1g1` / `e1c1`, never the `e1h1` king-takes-rook
form. SAN is a debug convenience and never appears on the protocol path.

**Why.** FEN is mandatory, EPD is what test suites are distributed in, and coordinate notation is
what UCI requires. SAN is the only one with a real pull toward the protocol path — it is far more
readable in a log — and it is also ambiguous to generate without full move-generation context,
which makes it a source of bugs in exactly the code that reports what the engine did.

The castling emission rule is worth stating explicitly because both forms appear in the wild and
GUIs disagree about which they accept; D-3 already fixed the internal representation, and this
fixes the wire format to match.

**Alternatives rejected.** *PGN reading* — needed only if the engine ever consumes games, which it
does not. *SAN on the protocol path* — readable, ambiguous, and not what UCI asks for. *X-FEN or
Shredder-FEN castling* — required for Chess960, which D-3 excluded.

**What it constrains.** D-42's tooling and GUI compatibility.

### D-39. Observability and reproducibility

**Decision.** Emit the full `info` set from v1 — `depth`, `seldepth`, `score`, `nodes`, `nps`,
`time`, `hashfull`, `tbhits`, `pv`, `currmove`. Score reporting reads D-26's bands directly: at or
above `MATE_IN_MAX_PLY` (31744) is `score mate N` in *moves*; the tablebase band `[31487, 31743]`
is reported as `score cp` at a large fixed magnitude with `tbhits` telling the real story, never as
a mate; everything else is `score cp` from D-26's `Score` **tapered to one centipawn value**, not
its mg/eg halves. `nodes` counts positions actually searched — moves that passed D-12's `is_legal`
— and never pseudo-legal moves the picker iterated past.

**`bench` is the engine's functional signature**: a fixed position set searched to a fixed depth,
single-threaded, with a cleared TT, printing total nodes. The set is chosen once by a recorded
deterministic rule over `derived.db` — a fixed count at a fixed stride — and **the selected FENs
are then committed as a `const` list**, with the rule recorded beside them. Changing the set or
the depth requires a version bump.

**Why.** The `info` set is the primary debugging instrument, and an instrument that is incomplete
gets supplemented by `println!`, which then ships.

The two score rules exist because both have a wrong answer that looks right. A tablebase win
reported as a mate tells the GUI the engine has found a forced mate it has not found. And a
`Score` has two halves, exactly one of which is the answer to "what is this position worth" — the
tapered value — so reporting either half alone is plausible and wrong.

**Committing the FENs rather than the query is the part that matters.** D-43 makes rebuilding
`derived.db` a real event — a new engine or depth means rerunning `build_derived.py`. If the bench
set were defined as a query against that database, a rebuild could silently change which positions
are searched, which changes the node count, which means the engine's functional signature moved
without a single line of engine code changing. Selecting once and committing the result pins the
signature to the repository. The rule is recorded so the selection is reproducible and auditable,
not so it is re-run.

Reproducibility rests on three things settled elsewhere: D-11's Zobrist tables from a fixed-seed
`const fn`, identical in every build; a deterministic single-threaded mode, which D-24 guarantees
by making v1 single-threaded; and a draw score of exactly 0 (D-23, D-30). One consequence looks
like an exception and is not — aspiration windows (D-17) change which nodes are visited, so they
alter `bench` and need an SPRT.

**Alternatives rejected.** *A minimal `info` set* — less code, and it removes the instrument.
*Defining the bench set as a live query over `derived.db`* — self-updating, and it lets a database
rebuild move the engine's functional signature. *Adopting a public bench list* — loosely
comparable node counts against other engines, which is largely illusory anyway, in exchange for
adopting another project's curated selection. *A hand-picked set* — better guaranteed phase
coverage, at the cost of curation time and embedded judgment about what is representative.

**What it constrains.** The whole development workflow — OpenBench and most patch-review practice
depend on a stable `bench`.

---

## Testing and development process (D-40 – D-45)

Decided 2026-09-04. This section is deliberately first in the build order, not last.

### D-40. Correctness harness: perft

**Decision.** Perft is the first thing written after the board, **before any search**. Ship a
`perft` binary with divide, keep a slow non-bulk unhashed mode as the authoritative correctness
run, and enable D-10's `debug_assert!` recomputes of every incremental field in these builds. A
differential fuzzer compares random legal playouts against D-7's permanently-kept classical
ray-walk generator; python-chess through the corpus tooling is the second opinion.

**Two differentials are required, not suggested**, and both gate the search rather than only
perft. D-12 chose pseudo-legal generation with a lazy filter, so perft applies the *same* filter
the search applies — a bug in that filter agrees with itself and perft passes. `derived.db`'s
`movegen` blob holds 64 precomputed **legal**-move bitboards per position for **both** colours over
200,000 FENs, produced by Stockfish and never exposed to Voyager's filter; a depth-1 differential
against it is the independent legality check. D-20's dedicated evasion generator needs the same
treatment: for every in-check position, evasions filtered by `is_legal` must be **set-equal** — not
count-equal — to full generation filtered by `is_legal`.

**The gating is tiered.** Per push: the standard suite to depth 5, plus both differentials over a
fixed sample. Nightly or on demand: depth 6 and beyond, the full 200,000-position differentials,
and the slow non-bulk unhashed run.

**Why.** Perft is the only practical way to prove a generator correct, and divide localizes a
mismatch in minutes rather than days. It comes before the search because a search built on a buggy
generator produces SPRT results that are noise — the measurement discipline the whole project rests
on is worthless until this passes.

D-7's ray-walk oracle does not substitute for the legality differential: it validates attack
generation, not legality. That distinction is the entire reason `derived.db`'s blob is
load-bearing.

**The tiering is a decision about whether the gate actually runs.** The standard suite at depth 5
is a few hundred million nodes; depth 6 is billions, and the full differentials cover 200,000
positions twice. A per-push gate measured in tens of minutes gets bypassed under deadline, and a
bypassed gate is worse than an honest two-tier one, because it produces the belief that something
was checked.

**Alternatives rejected.** *Everything on every push* — the strongest guarantee on paper, and slow
enough that it gets circumvented. *Bulk counting at depth 1 as the authoritative mode* — much
faster, and it stops exercising make/unmake at the leaves, which is where the inverse bugs live.
*Hashed perft as the authoritative mode* — same objection. *Treating the `derived.db` differential
as a cheap first check* — its original framing, upgraded to required once D-12 removed perft's
independence.

**What it constrains.** Whether anything downstream can be trusted.

### D-41. Strength regression method

**Decision.** **SPRT self-play**, with `fast-chess` locally from the day the engine plays legal
moves under time control, moving to a self-hosted OpenBench once more than one machine is
available. Bounds `[0, 10]` for gainers and `[-10, 0]` for non-regressions, STC around 8s+0.08s,
an 8-move balanced opening book supplied by the harness, adjudication on. Tighten the bounds as
Voyager's rating rises — `[0, 5]` / `[-5, 0]` inside the top 200, `[0, 3]` / `[-3, 1]` inside the
top 30.

**No functional patch merges without a passing SPRT.** The only exception is a bug fix proved
correct by perft or a mirror test. Evaluation weight changes carry no exemption: D-29 makes them
generated `const` tables, so a retuned weight compiles into the binary and moves `bench` like any
other functional change.

**Why.** SPRT guarantees statistical significance without a pre-chosen sample size, which is why
virtually every competitive engine uses it. The wiki is explicit that many new engines stall at the
bottom of rating lists precisely because of absent or improper testing — that is the failure mode
this decision exists to prevent, and it has to be made before the search exists, because it defines
what "done" means for every change after it.

`fast-chess` first is a sequencing judgment, not a preference between tools: OpenBench's real value
is distributing tests across machines and enforcing the `bench`-signature workflow, and on a single
machine with no patch history yet, that is infrastructure work standing between the project and its
first measurement.

D-22 fixes the first reference point from this side: the harness must exist before the first
selectivity patch, because the **unpruned** PVS + TT + quiescence + ordering baseline is what every
later pruning test regresses against, and it cannot be reconstructed once selectivity is in.

**Alternatives rejected.** *Fixed-game matches* — a sample size chosen in advance, and games wasted
proving what SPRT would have stopped early. *Test positions only* — no statistical claim about
playing strength and no time-management coverage; D-42 keeps them as a secondary signal for exactly
this reason. *Standing up OpenBench first* — enforces the workflow from day one, at the cost of
front-loading server and worker setup before there is an engine to test.

**What it constrains.** The engine's entire improvement rate.

### D-42. Test suites as secondary signals

**Decision.** Win at Chess and the null-move test positions run as fast smoke tests in CI; Silent
but Deadly supplies quiet positions for D-29's Texel tuning. **No suite result may override an
SPRT verdict.**

**Why.** Suites detect regressions fast and cheaply — a WAC pass rate that falls off a cliff finds
a broken search in seconds, where an SPRT would take hours. What they do not do is measure playing
strength, and the failure mode is well-documented: suite-chasing quietly replaces real testing,
because the feedback is immediate and the number moves. Writing the subordination rule down is the
whole decision; without it, the suites are a liability rather than a signal.

The null-move positions earn their place specifically as the zugzwang check on D-22's null-move
guard — a class of bug that costs games and that no general suite isolates.

Silent but Deadly is the quiet-position source for Texel, and D-29 cannot run its first pass until
D-20's quiescence search exists — the alternative to a pre-quiet suite is running each position
through qsearch and tuning the leaf.

**Alternatives rejected.** *Suites as a primary strength metric* — immediate feedback, no
statistical validity. *A larger CI suite set (STS, Bratko-Kopec, ERET, Nolot)* — broader coverage
at the cost of CI time, and they are available on demand without being gates.

**What it constrains.** Little, provided the subordination rule is written down — which is why it
is.

### D-43. Role of the local position corpus

**Decision.** **`derived.db` is the oracle for anything numeric.** Built locally by
`build_derived.py` with recorded provenance — Stockfish 16.1, fixed depth 14, `Threads=1`,
`ucinewgame` before every position, engine/depth/source-hash/build-date in a `meta` table, verified
reproducible 400/400 across independent runs. It supplies D-29's Texel labels, D-28's
mirror-symmetry corpus, the legal-move oracle behind the first of D-40's two differentials and the
position corpus for the second, and now D-39's bench position selection.

`chess_analysis.db` is used **only** as the FEN source and for its derived features. Never fit on
its raw `evaluation` column, and branch on `typeof(evaluation)='integer'` if it is read at all.
Both databases stay read-only. The vendored Stockfish 16.1 is a GPLv3 **test fixture** that is
never linked into or distributed with Voyager (D-4).

**Why.** The upstream corpus has an `evaluation` column of undocumented engine and depth,
White-relative, with 1,100 rows holding a *TEXT* mate score in an INTEGER column and a tail that
overstates Stockfish by a median 11.0× above 2000 cp. Tuning against that would encode its errors
as Voyager's evaluation. `derived.db` replaces it with ground truth whose provenance is recorded
and whose reproducibility is verified, which is the difference between a tuned parameter set that
can be defended and one that cannot.

**One D-4 point is settled here rather than left to be re-argued:** using `sf_cp` / `sf_mate` as
**labels** for supervised tuning is categorically not the copying of a "tuned parameter set" that
D-4 forbids — no parameter, table, or line of code is transcribed. The cost it does carry is
different and real: it imports Stockfish's biases and caps improvement at its level, which is why
D-29 plans replacement by self-play labels rather than treating it as optional.

**The corpus is now load-bearing for the functional signature, not only for tuning and testing.**
D-39 draws the bench positions from it — which is precisely why D-39 commits the selected FENs as a
`const` list instead of a query, so a rebuild cannot silently move `bench`.

Two traps to encode in the harness: SQLite returns bitboards as *signed* 64-bit, so round-trip
anything with h8 set; and `result` is non-null only for the 47 terminal positions, where a mate
score of 0 carries no sign.

**Alternatives rejected.** *Fitting on the upstream `evaluation` column* — already available, and
demonstrably wrong in its tail. *Generating fresh labels per tuning run* — always current, at ~55
minutes on 10 workers per rebuild and no fixed reference to compare against. *Treating the
databases as writable* — convenient, and it destroys the provenance story.

**What it constrains.** The provenance of any tuned parameter set that ships, and a rebuild
dependency: retuning after an engine or depth change means rerunning `build_derived.py` (resumable)
and re-checking with `verify_derived.py`.

### D-44. Speed measurement and profiling discipline

**Decision.** `bench` at fixed depth (D-39) is the functional signature; the **median wall-clock
time** of N runs of that same bench, on an otherwise idle machine with a pinned CPU governor, is
the speed metric. A speedup patch must leave the node count **byte-identical** and reduce median
time; if it changes the node count it is functional and needs an SPRT (D-41). The position set and
depth never change without a version bump, because every historical comparison hangs off them.

Four questions are parked here rather than left open, and are the first work this discipline exists
for: D-6's packed `[u8; 64]` mailbox, D-10's incremental piece-square accumulator, D-14's staged
move picker, and D-27's pawn hash.

**Why.** NPS alone is a misleading metric — a change that searches more nodes per second while
searching worse nodes looks like an improvement. Splitting the two measurements is what makes
"faster" and "stronger" separately falsifiable, and the byte-identical rule is what enforces the
split mechanically rather than by judgment.

The parked four are parked for the same reason: each is a speedup that leaves `bench` untouched —
the picker by explicit construction, the pawn hash because it is a pure cache — so timing alone
decides them and no argument can. For the pawn hash that invariant does double duty: a pure cache
that changes the node count is a *wrong* cache, so `bench` equality is simultaneously its sharpest
correctness test.

**Alternatives rejected.** *NPS as the headline metric* — intuitive and confounded. *A single
timing run rather than a median* — faster to collect, and dominated by scheduler noise at the
effect sizes that matter. *Allowing "obviously faster" patches without measurement* — the category
that contains most performance regressions.

**What it constrains.** Comparability of every performance measurement in the project's history.

### D-45. Versioning, releases, and rating lists

**Decision.** Semantic-ish versioning with a release cut whenever accumulated SPRT gain over the
last release exceeds roughly 30 Elo. Ship per-architecture binaries — the `v3` baseline and an
optional `v4`, per D-2 — plus source. Submit to CCRL/CEGT once past a first stable release.

**Why.** Releasing on every SPRT-passing patch produces version noise that means nothing to anyone
outside the project; ~30 Elo is a gap a human opponent would notice and a rating list can resolve.
External rating matters more than it appears to: self-play Elo systematically overstates gains
against other opponents, so an external list is the only measurement in the project not biased by
Voyager playing itself.

**This entry is what makes Voyager a distributed work**, which is what gives D-4's license its
teeth and what made D-33's tablebase choice a real constraint rather than a preference. A GPL-3.0
dependency would force these released binaries to GPL-3.0 and undo D-4's permissive licensing —
and since rating-list submission requires distributable binaries, there is no configuration in
which Voyager avoids the question by not shipping.

Rating lists also require stable, reproducible, book-free binaries — which D-32, D-34 and D-39
already guarantee, for their own reasons.

**Alternatives rejected.** *A version per merged patch* — perfect traceability, meaningless
externally. *Periodic time-based releases* — predictable, and decoupled from whether anything
improved. *Source-only distribution* — no per-arch build matrix to maintain, and it excludes
Voyager from external rating entirely. *Never submitting for external rating* — avoids the
comparison, and leaves progress measured only against Voyager's own past.

**What it constrains.** Whether progress is measured against Voyager's own past only.

---

## Current implementation status

**Mostly observed state of `voyager-rs/`, not ratified design.** Two things below are now
ratified rather than observed: the bitboards-plus-mailbox representation with its eight-board
layout (D-6), and the LERF square numbering (D-8). Everything else in the table is a fact about
the code rather than a decision, and the open decisions from D-16 onward may overrule any of it.
Groups C, D and E added no ratified code — there is no `Move` type, no movegen crate, no search,
no transposition table, no move picker, no evaluation, no `Score` type, and no tuner yet, so all
nineteen of their decisions describe work that does not exist. **Group G is the exception**, and
the first section since Group B to ratify rather than describe: D-35 ratifies `crates/uci`'s
UCI-only command enum and its `Display`-rendered responses, and D-38 ratifies `crates/fen`'s FEN
and EPD parse/write. What is missing there is the surface itself — `position`, `go`, `setoption`,
`bestmove`, `info`, and `option` do not exist yet.

| Crate | Path | What exists |
| --- | --- | --- |
| `voyager-core` | `crates/core` | `Color`, `Piece`, `PieceKind`, and `Square`/`File`/`Rank` newtypes. Squares are indexed a1 = 0 … h8 = 63 (LERF), built as `const` tables. |
| `voyager-bitboard` | `crates/bitboard` | `Bitboard(u64)` set operations; `Position` holding piece bitboards plus per-color occupancy, a 4-bit `CastlingRights`, and the remaining FEN state; a `const` king-attack table used for legality checks. |
| `voyager-fen` | `crates/fen` | FEN and EPD parse/serialize via a hand-written DFA, with a criterion benchmark. |
| `voyager-uci` | `crates/uci` | UCI `Command` parsing and `Response` rendering. No I/O, no search. |
| `voyager` | `crates/engine` | The binary: stdin/stdout loop handling `uci`, `isready`, `ucinewgame`, `debug`, `stop`, `quit`. **No search, no move generation.** |

Workspace-wide: `unsafe_code = "forbid"`, `missing_docs = "warn"`, `clippy::pedantic = "warn"`;
`thiserror` in libraries, `anyhow` only in `crates/engine`; no `unwrap` outside `#[cfg(test)]`.
Protocol and notation specs are vendored in `voyager-rs/docs/uci.md` and `docs/fen.md`.

Verify with:

```sh
cd voyager-rs
cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace
printf 'uci\nisready\nquit\n' | cargo run -q -p voyager
```

---

## What happens next

**There are no open decisions.** All 45 are settled and recorded above; the questions behind them,
and the departures each answer records, are archived in
[`voyager-engine-key-decisions.md`](voyager-engine-key-decisions.md). What follows is build order,
not a decision queue.

**1. Perft, before a line of search.** D-40 is the gate: the standard suite with divide, a slow
non-bulk unhashed authoritative mode, D-10's `debug_assert!` recomputes enabled, and **both**
required differentials over `derived.db` — D-12's legal-move check, because pseudo-legal generation
makes perft self-consistent rather than independent, and D-20's evasion set-equality check. CI runs
depth 5 plus a sampled differential per push; depth 6+ and the full corpus run nightly.

**2. The minimum protocol surface.** D-35's command set, D-38's FEN and EPD I/O, D-37's reader
thread and stop flag, D-31's soft/hard time manager. The engine must be *playable* before it can be
strong, because D-41 cannot measure anything it cannot run.

**3. The measurement discipline.** D-41's `fast-chess` SPRT loop, D-39's `bench` (including the
one-time position selection from `derived.db` and committing the resulting FENs), D-44's timing
protocol, D-42's smoke suites. The `bench` *command* is a search at fixed depth and necessarily
lands with the search in step 4; what lands here is the harness, the pinned position list, and the
timing protocol it will run. Stand this up before the search gets interesting — it is what makes
every later change measurable rather than argued.

**4. The search core**, then the evaluation, then selectivity one SPRT at a time (D-22's order),
then the scale-out phase: Lazy SMP, SPSA tuning, Syzygy, and NNUE.

### Code obligations carried forward

Five primitives are required by settled decisions and exist nowhere yet:

- **`Position::is_pseudo_legal(Move)`** (D-19) — every TT move is validated before it is played,
  because two positions sharing a 64-bit Zobrist key are indistinguishable to the table and D-12
  leaves no generated list to check membership against.
- **The moving-piece lookup from D-6's mailbox** (D-21) — ordering needs it because D-13's
  `Move(u16)` does not carry a piece.
- **The `ThreadData` layout** (D-24) — heap-allocated, keeping D-18's 128 KB PV table off a search
  stack that D-15 has already filled to ~393 KB.
- **`Position::mirror()`** (D-28) — castling rights and en passant included, which is what makes
  the symmetry test as strong as it looks.
- **The committed bench FEN list** (D-39) — selected once from `derived.db` by a recorded rule,
  then pinned as `const` so a corpus rebuild cannot move the engine's functional signature.

### Sequencing facts the build order does not show

- **D-29's first Texel pass needs D-20's quiescence search**, since it tunes on quiet positions.
- **D-27's pawn hash is a D-44 timing item, not a D-41 SPRT item** — it is a pure cache, so it must
  leave `bench` byte-identical, which is also its sharpest correctness test.
- **D-33's KPK bitbase is the opposite**: it changes `bench`, so it enters through an SPRT.

### Four questions parked on D-44

D-6's packed `[u8; 64]` mailbox, D-10's PST accumulator, D-14's staged move picker, and D-27's pawn
hash. All four leave the `bench` signature untouched — the picker by explicit construction — so
timing decides them and there is nothing to argue about until there is a profile.

### Two process rules that define "done"

- **No functional patch merges without a passing SPRT** (D-41). The only exception is a bug fix
  proved correct by perft or a mirror test. Retuned evaluation weights are functional (D-29).
- **`bench` node count is the engine's functional signature** (D-39). A change that alters it is
  functional; a change that does not is a speedup, measured by timing alone (D-44).

### One licensing constraint worth keeping visible

Voyager is **MIT OR Apache-2.0** (D-4) and is a *distributed* work (D-45). A GPL-3.0 dependency
would force released binaries to GPL-3.0, and **attribution does not discharge that** — copyleft
asks for the license of the combined work, not for credit. This is why D-33 uses `pyrrhic-rs`
(MIT) rather than the more popular `shakmaty-syzygy` (`GPL-3.0-or-later`). The full reasoning,
including the two structures that would preserve permissive releases and why neither is needed, is
in D-33.

---

_Chess Programming Wiki references cited by the decisions document live in
`chessprogramming-org-reference-data/markdown/` under CC BY-SA 3.0; see
[ATTRIBUTION.md](chessprogramming-org-reference-data/ATTRIBUTION.md)._

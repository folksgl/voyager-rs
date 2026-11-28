# Build order and current state

**There are no open decisions.** All 45 are settled and recorded in [INDEX.md](INDEX.md). What
follows is build order, not a decision queue: each stage depends on the ones above it.

This file says what the stages are and why they are ordered that way. **Where the work has actually
got to lives in [BUILD_STATUS.md](BUILD_STATUS.md)**, which carries one row per item with its
blockers and is queried with `python3 docs/decisions/status.py --ready`. Keeping the answer in one
place is the point: prose describing current state drifts the moment work starts.

## Order

1. **Perft, before a line of search.** D-40 is the gate: the standard suite with divide, a slow
   non-bulk unhashed ray-walk-backed authoritative mode, D-10's `debug_assert!` recomputes enabled, and **both**
   required differentials over D-43's position corpus (amended 2026-11-26: `derived.db` is gone) — D-12's legal-move check, because pseudo-legal
   generation makes perft self-consistent rather than independent, and D-20's evasion set-equality
   check. CI runs depth 5 plus a sampled differential per push; depth 6+ and the full corpus run
   nightly.

   **Amended:** this stage is a stage, not an item. Perft cannot begin until `Move`, attack
   generation, make/unmake and a bulk generator exist, none of which did when this was written, so
   the line above named a gate rather than any work that could be started. It decomposes into items
   S1.1–S1.12 in [BUILD_STATUS.md](BUILD_STATUS.md). **D-20's evasion generator is part of it**
   (S1.9), pulled forward from stage 4: this stage requires the evasion differential, and a gate
   cannot run before the thing it gates exists.

2. **The minimum protocol surface.** D-35's command set, D-38's FEN and EPD I/O, D-37's reader thread
   and stop flag, D-31's soft/hard time manager, and D-36's v1 option surface (`Hash`, `Threads`,
   `Move Overhead`, `Ponder`), which D-31 reads for `Move Overhead`. The engine must be _playable_
   before it can be strong, because D-41 cannot measure anything it cannot run.

   **Amended 2026-11-26: built ahead of stage 1, over stubs.** The full command surface, game
   state, options, time manager, reader thread and stop/ponder lifecycle were written before
   S1.8. That puts the architecture and game control in place first, and the complex pieces fill
   stable seams afterwards. Stage 1's own pieces are inert `STUB(S1.8)`/`STUB(S4.1)` seams with
   their final signatures, and the search core is a `STUB(S4.5)`. BUILD_STATUS lists them all.
   All three are filled now: S1.8, then S4.1, then S4.5 on 2026-11-27, after perft.
   D-40's "perft before a line of search" held: the root search searched nothing until then. Move
   tokens follow D-38 strictly, so they stay rejected until S1.8 lands (S2.6). No decision record
   changes.

   **One stub signature did change when S1.8 filled it:** `is_legal(&Position, Move)` became
   `is_legal(&Position, &CheckInfo, Move)`. D-9's amendment already required it — the node-local
   `CheckInfo` is "passed to generation and to D-12's `is_legal`, which additionally makes it
   impossible to call the legality test without the masks it reads" — and the stub had missed
   that. The code moved to the record, so no record changes.
3. **The measurement discipline.** D-41's `fast-chess` SPRT loop, D-39's `bench` (including the
   one-time position selection from the position corpus's real-game rows and committing the resulting FENs), D-44's timing
   protocol, D-42's smoke suites. The `bench` _command_ is a search at fixed depth and necessarily
   lands with the search in stage 4; what lands here is the harness, the pinned position list, and the
   timing protocol it will run. Stand this up before the search gets interesting — it is what makes
   every later change measurable rather than argued.
4. **The search core** — D-16, D-17, D-18, D-19, D-23, D-21, D-14. One obligation lands before
   the first node is searched: `movegen::is_pseudo_legal(&Position, Move)` (D-19). The second — the evasion
   generator plus its D-40 differential (D-20) — **moved to stage 1**, where the differential that
   requires it is a gate.
5. **The evaluation core** — D-25 (v1 = NNUE, trained in the separate net project), D-26, D-28, D-30.
   The net is embedded with its provenance, the accumulator stack lands in `ThreadData`, and
   `evaluate` is wired into search and quiescence.

   **Amended 2026-10-02 by D-25:** this stage was a hand-crafted evaluation, D-27's pawn hash and
   D-29's first Texel pass. None of them remain.
6. **Selectivity, one SPRT at a time** (D-22's order): mate-distance pruning → null-move pruning →
   reverse futility → late move reductions → late move pruning → futility → internal iterative
   reductions → singular extensions. D-36's `tune` registry lands with null-move pruning, the first
   of them with a parameter to tune (D-36, amended 2026-11-28). The unpruned baseline from stage 4
   is the reference point and cannot be reconstructed later.
7. **Scale out** — Lazy SMP (D-24, now an implementation task rather than a question, since v1 owns no
   global mutable state), SPSA tuning over D-36's registry (search parameters only), and D-33's
   Syzygy.
8. **Releases** — D-45's process begins once there is something to release. D-32 (no book) and D-34
   (no persistence) are permanent rules rather than postponed work.

## Code obligations carried forward

Five primitives are required by settled decisions. As of 2026-11-27, all five exist: the mailbox
read (`Position::piece_at`), `Position::mirror()`, the heap `ThreadData` with its PV table, the
bench FEN list (`bench::POSITIONS`, S3.1) and `movegen::is_pseudo_legal` (S4.1). A sixth,
`legal_destinations`, was dropped on 2026-11-26 with the corpus it served (D-40, amended):

- **`movegen::is_pseudo_legal(&Position, Move)`** (D-19) — every TT move is validated before it is
  played, because two positions sharing a 64-bit Zobrist key are indistinguishable to the table and
  D-12 leaves no generated list to check membership against. A free function rather than a
  `Position` method: `Move` is a `movegen` type, and a `board` method taking one would invert the
  layering.
- **The moving-piece lookup from the mailbox** (D-21) — ordering needs it because D-13's `Move(u16)`
  does not carry a piece. `Position::piece_at` is the read; wiring it into ordering alongside SEE
  and MVV-LVA is S4.2.
- **The `ThreadData` layout** (D-24) — heap-allocated, keeping D-18's 128 KB PV table off a search
  stack that D-15 has already filled to ~393 KB.
- **`Position::mirror()`** (D-28) — castling rights and en passant included, which is what makes the
  symmetry test as strong as it looks.
- **The committed bench FEN list** (D-39) — selected once from the position corpus's real-game rows
  (D-43) by a recorded rule, then pinned as `const` so a corpus rebuild cannot move the engine's
  functional signature.

## Sequencing facts the order does not show

- **A new net or inference crate version is a D-41 SPRT item**, never a D-44 timing item: the net is
  embedded, so it moves `bench`.
- **D-33's KPK bitbase is the same**: it changes `bench`, so it enters through an SPRT.

## Two questions parked on D-44

D-6's packed `[u8; 64]` mailbox and D-14's staged move picker. Both leave the `bench` signature
untouched — the picker by explicit construction — so timing decides them and there is nothing to
argue about until there is a profile. (D-10's PST accumulator and D-27's pawn hash were parked here
too, until D-25's amendment of 2026-10-02 dropped them.)

## Deliberately deferred

These look like pre-development decisions and are not. Do not spend time on them before the engine
plays and can be measured.

- Reduction and margin constants for LMR, futility, and null move (SPSA, after D-36).
- Contempt value, `MultiPV`, `UCI_ShowWDL`, and other cosmetic protocol surface. (`UCI_Chess960` is
  not deferred but excluded — D-3.) D-18 keeps the root move list first-class so `MultiPV` stays an
  additive change, and D-23/D-30 route every draw through one function so contempt is a one-line
  change.
- NNUE architecture details (feature set, bucket count, layer sizes, quantization scheme) are not
  deferred but **out of scope**: the separate net project decides them, and its inference crate
  hides them behind feature indices (D-25).
- Countermove and continuation history (D-21) — v2 SPRT items, not open questions: the indexing
  convention, the shared `history_bonus(depth)` scale, and the mailbox lookup are fixed now, which is
  what keeps them additions rather than a refactor.
- Which GUI to use for manual play.
- Opening book format (D-32 settled that none ships; the format question only arises if that is ever
  revisited).
- Syzygy adoption details beyond the licensing constraint D-33 fixed — when it lands, and verifying
  `pyrrhic-rs`'s upstream provenance at that point.

## Current implementation status

Moved to **[BUILD_STATUS.md](BUILD_STATUS.md)**, which is checked by CI rather than maintained by
hand. Ask it directly:

```sh
python3 docs/decisions/status.py            # percent complete per stage
python3 docs/decisions/status.py --ready    # what can be started right now
python3 docs/decisions/status.py --next     # brief for the next item (or --next S4.9)
python3 docs/decisions/status.py --blocked  # what cannot, and what is holding it
```

Four facts here were ratified design rather than observation, and stay: D-6's bitboards-plus-mailbox
representation and eight-board layout, D-8's LERF numbering, D-35's UCI-only command surface, and
D-38's FEN/EPD I/O. The module map is in [../../README.md](../../README.md).

Workspace-wide lint and error conventions, the verify command, and the vendored protocol specs are in
[../../CLAUDE.md](../../CLAUDE.md).

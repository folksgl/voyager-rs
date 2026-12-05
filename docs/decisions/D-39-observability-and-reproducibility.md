---
id: D-39
title: Observability and reproducibility
group: G
group_name: Interface, I/O, and observability
hard_to_reverse: false
status: settled
decided: 2026-09-04
amended_by:
- D-25
- D-46
ratifies_existing_code: false
one_line: Full info set from v1; bench (fixed committed FENs, fixed depth) is the engine's functional signature
depends_on:
- D-11
- D-12
- D-18
- D-19
- D-20
- D-23
- D-24
- D-26
- D-30
- D-33
- D-34
- D-35
- D-37
- D-43
constrains:
- D-44
- D-41
- D-43
obligations:
- committed bench FEN list
refs:
- Search_Statistics.md
- Logging.md
- Debugging.md
- Branching_Factor.md
- Nodes_per_Second.md
---

## Decision

Emit the full `info` set from v1 — `depth`, `seldepth`, `score`, `nodes`, `nps`, `time`, `hashfull`,
`tbhits`, `pv`, `currmove`. Score reporting reads D-26's bands directly: at or above
`MATE_IN_MAX_PLY` is `score mate N` in *moves*; the tablebase band is reported as `score cp` at a
large fixed magnitude with `tbhits` telling the real story, never as a mate; everything else is
`score cp` from D-26's single centipawn value. `nodes`
counts positions actually searched — moves that passed D-12's `is_legal`.

**`bench` is the engine's functional signature**: a fixed position set searched to a fixed depth,
single-threaded, with a cleared TT, printing total nodes. The set is chosen once by a recorded
deterministic rule over `derived.db` — a fixed count at a fixed stride — and **the selected FENs are
then committed as a `const` list**, with the rule recorded beside them. Changing the set or the depth
requires a version bump (see INVARIANTS).

**Amended 2026-11-26:** `derived.db` is gone. The rule runs over the real-game rows of D-43's
position corpus instead. The FENs are still committed as a `const` list, and that is what makes
rebuilding the corpus harmless to the signature.

**Amended 2026-10-02 by D-25.** The embedded net and the exact-pinned inference crate version are
part of what `bench` signs. Changing either moves the node count and is a functional change. The net
is never loaded at runtime, so `bench` stays reproducible from the repository alone.

**Amended 2026-12-01: a second command-line mode, `genfens`.** `voyager "genfens N seed S book
None"` prints `N` seeded opening FENs as `info string genfens <FEN>` lines and exits. That is the
contract of OpenBench's `Client/genfens.py` at `8b53673`, which builds every DATAGEN game's opening
this way and accepts nothing else. The reason is D-29's 2026-12-01 amendment: the net's self-play
data comes from DATAGEN. Like `bench`, the mode lives at the top of the library
(`src/genfens.rs`), prints only from `main.rs`, and depends only on its argument. It leaves
`bench` alone: the positions, depth, table and signature are unchanged.

**Amended 2026-12-02: a `stats` build.** The `stats` Cargo feature compiles search statistics
into the engine (`search::stats`). They count events: table cutoffs, pruning, the order cutoffs
come in. And they count nodes, by the context each was searched under: a null move, its
verification, a singular search, a re-search, a losing capture, a late root move, an aspiration
re-search. `voyager bench` prints them to stderr after the totals, so its stdout and its single
`Nodes searched` line are unchanged. They are the search block's measuring instrument,
read through `tools/selectivity/compare.py --stats`. They are write-only: nothing
in the search reads them, so a `stats` build's `bench` equals the release build's, and CI checks
it (INVARIANT 40). Without the feature they compile to nothing, and like `tune` it is never
enabled in a release or an OpenBench build.

**Amended 2026-12-05: root scores, and a strength search's reports (D-46).** A `Report` carries
`root_scores`: in a strength search, every root move's exact score for that iteration, in generation
order, which is what the strength table is fitted from; empty otherwise. A strength search also
reports its static depth 0 as an iteration at depth 0, and when the move it draws isn't its
principal variation's first move, it sends one more report, at the last completed depth, whose
score and line are the drawn move's, so the last `info` line agrees with `bestmove`. A full-strength
search's reports are unchanged, and `bench` never sets a strength.

## Why

- The `info` set is the primary debugging instrument, and an instrument that is incomplete gets
  supplemented by `println!`, which then ships.
- Both score rules have a wrong answer that looks right: a tablebase win reported as a mate tells the
  GUI the engine has found a forced mate it has not found; and a net output that escapes its band
  would do the same, which is why D-26 clamps it.
- **Committing the FENs rather than the query is the part that matters.** D-43 makes rebuilding
  `derived.db` a real event. If the bench set were a query against that database, a rebuild could
  silently change which positions are searched, moving the engine's functional signature without a
  line of engine code changing. Selecting once and committing pins the signature to the repository;
  the rule is recorded so the selection is reproducible and auditable, not so it is re-run.
- Reproducibility rests on three things settled elsewhere: D-11's Zobrist tables from a fixed-seed
  `const fn`; a deterministic single-threaded mode (D-24); and a draw score of exactly 0 (D-23,
  D-30). One consequence looks like an exception and is not — aspiration windows (D-17) change which
  nodes are visited, so they alter `bench` and need an SPRT.

## Rejected

- **A minimal `info` set** — less code, and it removes the instrument.
- **Defining the bench set as a live query over `derived.db`** — self-updating, and it lets a
  database rebuild move the engine's functional signature.
- **Adopting a public bench list** — loosely comparable node counts against other engines, largely
  illusory anyway, in exchange for adopting another project's curated selection.
- **A hand-picked set** — better guaranteed phase coverage, at the cost of curation time and embedded
  judgment about what is representative.

## Constrains

The whole development workflow — OpenBench and most patch-review practice depend on a stable `bench`.

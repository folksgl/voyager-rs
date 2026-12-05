---
id: D-5
title: Module boundaries and crate layout
group: A
group_name: Project frame
hard_to_reverse: false
status: settled
decided: 2026-09-04
amended_by:
- D-25
departs_from_recommendation: false
ratifies_existing_code: false
one_line:
  One `voyager` crate holds the engine as modules; separate packages only for tools
  with dependencies the engine must not link
depends_on: []
constrains:
  - D-29
  - D-40
refs:
  - Hiding_the_Implementation.md
  - Design_Principles.md
---

## Decision

**One library crate, `voyager`, holds the whole engine as modules**, with the binary as a
second target in the same package. Separate packages exist only for tools that carry
dependencies the engine must not link.

```
crates/voyager/          lib + bin
  src/board/             piece, square, bitboard, position, shift, castling, zobrist, mirror
  src/movegen/           moves, attacks, magic, generate, evasions, legality, picker
  src/eval/              score, net (embedded file + provenance), accumulator, evaluate
  src/search/            tt, ordering, history, pv, quiescence, thread_data, time, params
  src/notation/          fen/, algebraic
  src/uci/               command, response, options
  src/bench.rs           D-39 functional signature
  src/main.rs            the only I/O
```

**That tree is illustrative, not normative.** What it fixes is the layering and the package
boundary; the filenames are a sketch of the shape, and the module a piece of work actually lands in
is whichever one the code puts it in (`docs/development.md`'s module map is the current list). A record that pins filenames goes stale on
every refactor, and nothing this decision actually decides — one crate, one-way layering, packages
only for dependencies the engine must not link — depends on the list.

Modules are layered one way: `board` depends on nothing above it, `movegen` on `board`,
`eval` on both, `search` on all three; `notation` and `uci` are leaf codecs. `crates/voyager`
depends on no workspace package; tool packages depend on it and never on each other.

Invariants (see INVARIANTS): the internal layering stays one-way and acyclic; the binary
target is the only place that owns I/O; a new _package_ is warranted only by dependencies
the engine must not link.

**A developer tool that links nothing the engine must not goes in `crates/voyager/examples/`** —
not a package, and not a second `src/` binary. Two decisions have now landed there for the same
pair of reasons: D-40's perft CLI and D-7's magic searcher. A package would be unearned under the
rule above, and `examples/` sits outside the `src/` tree INVARIANT 3 greps, so a tool whose whole
job is writing to stdout needs no exemption from the I/O rule.

## Why

Judged against the four things a Rust package boundary actually decides:

- **Compilation unit.** A crate is the inlining boundary. `Position` ↔ movegen ↔ eval ↔
  search is one optimization domain. Splitting it made `lto = "thin"` load-bearing for
  performance correctness rather than a tuning choice; inside one crate those calls inline
  unconditionally.
- **Namespace and privacy.** Rust's privacy unit is the module. D-6's bitboard/mailbox
  redundancy and D-10's incrementally maintained fields want private fields and a narrow
  public surface. Across a crate boundary, make/unmake forces every `Position` mutator to be
  `pub`, so any consumer can desynchronize them silently. Under this layout `empty`, `put`,
  the setters and the legality checks are `pub(crate)`, and `Position`'s public API is the read
  accessors alone.
- **Build and shareability.** Nothing consumes `voyager-bitboard`. D-45 ships binaries. The
  split bought semver obligations on internals with no consumer.
- **Multi-package management.** The real need is keeping the tuner's and perft harness's
  dependencies out of the engine's graph and its release build — which calls for separate
  packages around the _tools_, not around the engine.

Two costs the previous record did not weigh: the `pext` (D-2, D-7) and `tune` (D-29, D-36)
features cut across board, movegen, search and the option surface, and forwarding a feature
through five manifests is the classic workspace failure mode; and D-38's rule S4 had to be
smuggled across a boundary as a public `CheckDetector` trait purely because the notation code
could not see attack generation. Both disappear here — the features are declared once, and
S4 becomes a direct call when movegen lands.

## Why this was reopened

INDEX requires a stated reason to revisit a settled decision, "in practice an SPRT result
(D-41) or a profile (D-44), not an argument," and the previous record named its own trigger
as "if a boundary ever blocks an optimization." Neither applies literally, and this is a
deliberate bend of that rule, recorded so it is not quietly weakened for the next decision.

The reason is narrower and factual rather than an argument on the merits: **the premise of the
previous departure was false.** It kept the five-crate split because "the split already
exists, already works, and already carries per-crate rules" — but what existed was 2,757
lines of vocabulary types, `Bitboard`, `Position`, a FEN/EPD DFA and a UCI codec. None of
the hot path existed: no `Move`, no movegen, no eval, no `Score`, no search, no transposition
table, no picker. So the split being protected from a rewrite covered ~1,300 lines of board
code, while the cost was paid by every line not yet written. The refactor was mechanical and
behaviour-preserving, and would not have been once movegen, eval and search were in place.

## Rejected

- **The five-crate split** (`core <- bitboard <- fen`, `core <- uci`, `engine` on top, with
  `movegen`, `eval`, `search` joining it) — the previous decision. Costs listed above: public
  `Position` mutators, LTO as a correctness dependency, a feature chain through eight
  manifests, and a trait existing only to cross a boundary.
- **A separate `voyager-cli` package for the binary** — would put a package boundary around
  the I/O loop, matching how the old INVARIANT 3 read. Rejected: the boundary never enforced
  anything (a library crate may `use std::io` freely), and a lib target plus a bin target in
  one package is the idiomatic shape. The rule is enforced by a CI grep instead.
- **Splitting a crate out pre-emptively for `unsafe`** — D-2's allowlist mechanism needs a
  crate that opts out of the workspace lint table. Rejected as premature: keep `forbid`
  engine-wide, and extract only the leaf that needs it, if one ever does.

## Constrains

**Amended 2026-10-02 by D-25.** The engine links the separate net project's **inference crate** as an
ordinary external dependency. That is not a new workspace package, so the package rule above is
untouched. Voyager never reimplements the net's arithmetic, and the inference crate never depends
on Voyager. Because the crate is published, `voyager` remains publishable.

**Note 2026-11-26: a `control` layer on top.** The game-control skeleton added a `control`
module above `search`. It holds the game (root, moves, repetition keys), D-36's options, and the
`Engine`, which owns the search thread's lifecycle. Its I/O goes through a sink that `main.rs`
supplies, so it owns none of its own. The layering is now `board <- movegen <- eval <- search <-
control`, with `main.rs` driving `control`. `uci` stays a codec. Its `resolve` reads `movegen`,
which is where D-38 places position-aware resolution. Nothing this record decides changes: one
crate, one-way layering, and packages only for dependencies the engine must not link. This adds a
module, the answer this record gives for everything that isn't a package.

**Note 2026-10-03.** `voyager-nnue` is not yet on crates.io: the net project has deferred
publishing, so the workspace depends on it by path (`../nnue/crates/voyager-nnue`, pinned
`=0.1.0`). Until it is published, `voyager` cannot be published either.

**Note 2026-11-28.** The path became a git dependency pinned to one nnue commit
(`rev = ...`, still `=0.1.0`). OpenBench's workers build each commit from a GitHub zipball, where
`../nnue` doesn't exist (D-41's amendment). A pinned commit also makes every voyager commit
name its net, which the path never did: a base worktree built against whatever nnue held that
day. Publishing is still blocked the same way.

D-29's tuner and D-40's perft differential harness are the two packages this layout
anticipates; both link `voyager` and neither may put its dependencies into the engine. The
in-engine `perft` command stays in `crates/voyager` — only the SQLite differential harness is
a separate package.

**Amended 2026-11-26: no perft package.** `crates/voyager-perft` is no longer planned, and its line
is gone from the layout above. Its only warrant was `rusqlite`, needed to read `derived.db`. That
database was deleted (D-43). Its replacement is a plain-text position corpus that D-40's legality
differential reads from an integration test, `crates/voyager/tests/position_corpus.rs`, which links
nothing the engine must not. This record's own rule therefore gives the harness no package. Keeping
the package for symmetry with the plan would have been adherence to a reason that no longer exists.
**D-29's tuner is now the only package this layout anticipates.** The rule itself is unchanged:
packages only for dependencies the engine must not link.

**Amended 2026-11-28: no tuner package either.** D-29's SPSA runs as OpenBench's tune workload on
D-41's harness (D-29, amended the same day), driven by `tools/openbench-aws/ob tune`. Its line is
gone from the layout above. **This layout now anticipates no package beyond `crates/voyager`.** The
rule stands: a tool whose dependencies the engine must not link still gets a package, and a tool
that links nothing forbidden is an example.

**Amended 2026-12-02: one workspace package for `unsafe`.** The engine depends on
`crates/voyager-sys`, INVARIANT 1's leaf: the only `unsafe` code in the workspace, for the
transposition table's prefetch and huge pages (D-2, D-19). It is the case the rejected
"pre-emptive split" left open: extracted when a profile asked for it, and only that leaf. It links
nothing the engine didn't already link (`libc` came with `pyrrhic-rs`). Every other rule stands, and
a new module is still the answer to everything else.

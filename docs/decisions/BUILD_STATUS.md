# Voyager build status

What is built, what is next, and what is blocked. **This file is the single source of truth for
completion state** — `BUILD_ORDER.md` says what the stages are and why they are ordered that way;
this file says where the work has actually got to.

Query and update it with [`status.py`](status.py) rather than by hand:

```sh
python3 docs/decisions/status.py            # summary, percent complete per stage
python3 docs/decisions/status.py --ready    # what can be started right now
python3 docs/decisions/status.py --next     # brief for the next item (or --next S4.9)
python3 docs/decisions/status.py --blocked  # what cannot, and what is holding it
python3 docs/decisions/status.py --stage 1  # one stage in detail
python3 docs/decisions/status.py --done S1.4
python3 docs/decisions/status.py --check    # validate; CI runs this
```

`--check` refuses an item marked `done` whose blockers are not all `done`, so the table cannot claim
work resting on unbuilt foundations. Editing a `Status` cell by hand is fine; everything else in a
row is checked.

**Status** is `todo`, `wip`, or `done`. **Blockers** are item IDs, or `-` for none. **Effort** is
XS (< half a day), S (~a day), M (2-3 days), L (~a week).

## Stage 1 - move generation and perft

Perft comes before a line of search (D-40). BUILD_ORDER states that as one line; these twelve items
are what it decomposes into, because perft cannot run until `Move`, attack generation, make/unmake
and a bulk generator all exist.

| ID    | Status | Item                                                                                                                                                                                     | Decisions        | Blockers         | Effort |
| ----- | ------ | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------- | ---------------- | ------ |
| S1.1  | done   | `board::shift` named direction helpers; `Bitboard::pop_lsb` and iteration; `Position::startpos`                                                                                          | D-6, D-8         | -                | S      |
| S1.2  | done   | `board::zobrist` - main, pawn and material keys from a fixed-seed `const fn` PRNG                                                                                                        | D-11             | -                | S      |
| S1.3  | done   | `movegen::moves` - `Move(u16)`, flag layout, `Move::NONE`, UCI long-algebraic codec                                                                                                      | D-13, D-38       | -                | S      |
| S1.4  | done   | `movegen::attacks` - leapers plus the classical ray-walk sliders, kept permanently as the oracle                                                                                         | D-7              | S1.1             | M      |
| S1.5  | done   | Close FEN rule S4 - drop both `TODO(D-40)` stubs and call attack generation directly                                                                                                     | D-5, D-38        | S1.4             | XS     |
| S1.6  | done   | `movegen::magic` - `examples/magic_search.rs` dev binary (fixed-seed xorshift, no new dependency), checked-in literals, `const fn` tables, test re-verifying every constant against S1.4 | D-5, D-7         | S1.4             | L      |
| S1.7  | done   | make/unmake plus the linear per-ply `Undo` token; incremental keys and material counts, each with a `debug_assert!` recompute; the en-passant key gated on a pawn-shift test             | D-9, D-10, D-11  | S1.1, S1.2, S1.3 | L      |
| S1.8  | done   | `movegen::generate` - bulk pseudo-legal, node-local `CheckInfo` (checker and pin masks), en-passant special case, fixed per-ply arrays; `is_legal(m)` in `movegen::legality`             | D-12, D-14, D-15 | S1.6, S1.7       | L      |
| S1.9  | done   | `movegen::evasions` - the dedicated evasion generator, pulled forward from stage 4; every perft mode generates evasions at in-check nodes, and `Checked` verifies them against full generation at each one | D-20             | S1.8             | M      |
| S1.10 | done   | `go perft <depth>` - divide, bulk, and the slow non-bulk unhashed ray-walk-backed authoritative mode; plus an `examples/perft.rs` CLI over the same function                             | D-35, D-40       | S1.8             | M      |
| S1.11 | done   | Both required differentials over the position corpus (D-43) in `tests/position_corpus.rs` - legality against python-chess, and evasion set-equality on the in-check rows; sample per push, full corpus nightly | D-40, D-43       | S1.9, S1.10      | M      |
| S1.12 | done   | CI perft tiering - depth 5 plus sampled differentials per push; depth 6+, the full corpus and the non-bulk ray-walk-backed run nightly                                                    | D-40             | S1.11            | S      |

## Stage 2 - the minimum protocol surface

The engine must be playable before it can be strong: D-41 cannot measure what it cannot run. `go`
returns a legal move until stage 4 gives it something to search.

| ID   | Status | Item                                                                                                 | Decisions  | Blockers         | Effort |
| ---- | ------ | ---------------------------------------------------------------------------------------------------- | ---------- | ---------------- | ------ |
| S2.1 | done   | `uci::command` - `position`, `go` (with `go perft`), `setoption`, `ponderhit`; `control::Game` and the `Engine` dispatch | D-35, D-38 | S1.3, S1.7       | M      |
| S2.6 | done   | `position ... moves` resolved by generation through `uci::resolve` - wired, inert until the generator lands | D-38       | S1.8             | XS     |
| S2.2 | done   | `uci::response` - `bestmove`, the full `info` set, `option`                                          | D-35, D-39 | S1.3             | S      |
| S2.3 | done   | Dedicated stdin reader thread and the `AtomicBool` stop flag polled every 1024 nodes                 | D-37       | S2.1             | M      |
| S2.4 | done   | Time manager - soft and hard limits, stability multiplier stubbed at 1.0                             | D-31       | S2.1, S2.5       | M      |
| S2.5 | done   | Option surface - `Hash`, `Threads` capped at 1, `Move Overhead`, `Ponder`                            | D-36       | S2.1             | S      |

## Stage 3 - the measurement discipline

Stand this up before the search gets interesting: it is what makes every later change measurable
rather than argued.

| ID   | Status | Item                                                                                                                       | Decisions | Blockers | Effort |
| ---- | ------ | -------------------------------------------------------------------------------------------------------------------------- | --------- | -------- | ------ |
| S3.1 | done   | Bench FEN selection - run the recorded rule over the position corpus's real-game rows (D-43), commit the FENs as a `const` list with the rule beside them | D-39, D-43 | -        | S      |
| S3.2 | done   | `fast-chess` SPRT loop, 8-move balanced book supplied by the harness, D-41's bound ladder                                  | D-41      | S2.3     | M      |
| S3.3 | done   | Timing protocol - median wall-clock over the same bench                                                                    | D-44      | S3.1     | S      |
| S3.4 | done   | Smoke suites - WAC and null-move positions                                                                                 | D-42      | S4.6     | S      |

## Stage 4 - the search core

| ID    | Status | Item                                                                                                               | Decisions        | Blockers         | Effort |
| ----- | ------ | ------------------------------------------------------------------------------------------------------------------ | ---------------- | ---------------- | ------ |
| S4.1  | done   | `movegen::is_pseudo_legal(&Position, Move)` - every TT move is validated before it is played                       | D-19             | S1.8             | S      |
| S4.2  | done   | Moving-piece mailbox lookup and ordering primitives - SEE swap-list, MVV-LVA                                       | D-21             | S1.7             | M      |
| S4.3  | done   | `search::thread_data` - heap-allocated `ThreadData` holding the triangular PV table                                | D-18, D-24       | S1.3             | S      |
| S4.4  | done   | `search::tt` - 16-byte entries, 4 per bucket, lockless XOR in safe Rust, bound flag derived at a single store site | D-19             | S4.1, S4.3       | L      |
| S4.5  | done   | Negamax alpha-beta, PVS, fail-soft bounds, iterative deepening, aspiration windows; mate, stalemate and the fifty-move draw | D-16, D-17, D-18 | S4.3, S4.4       | L      |
| S4.6  | done   | Quiescence - stand-pat, captures and queen promotions, SEE >= 0, delta pruning                                     | D-20             | S1.9, S4.2, S4.5 | M      |
| S4.7  | done   | Move ordering and butterfly history behind one gravity-bounded `history_bonus(depth)`                              | D-21             | S4.2, S4.5       | M      |
| S4.8  | done   | Repetition key stack, GHI handling, and the single `draw_score(ply)` choke point. The scan clamps to the keys available: a FEN root's halfmove clock can exceed `Game::history().len()` | D-23, D-30       | S4.5             | M      |
| S4.9  | done   | Staged move picker plus the byte-identical differential against the bulk sequence                                  | D-14             | S4.7             | M      |
| S4.10 | done   | `bench` command - committed FENs, fixed depth, single-threaded, cleared TT                                         | D-39             | S3.1, S4.5       | S      |

## Stage 5 - the evaluation core

| ID   | Status | Item                                                                                                                   | Decisions        | Blockers         | Effort |
| ---- | ------ | ---------------------------------------------------------------------------------------------------------------------- | ---------------- | ---------------- | ------ |
| S5.1 | done   | `eval::score` - one centipawn value, clamped strictly inside the normal-eval band                                      | D-26             | -                | XS     |
| S5.2 | done   | `Position::mirror()` - pieces, castling rights, en passant and side to move                                            | D-28             | S1.1             | S      |
| S5.3 | done   | Embedded net - committed file via `include_bytes!`, provenance file, hash check, exact-pinned inference crate          | D-4, D-25, D-39  | -                | S      |
| S5.4 | done   | `ThreadData` accumulator stack - move-to-feature changes, refresh policy, `debug_assert!` incremental equals refresh   | D-24, D-25       | S1.7, S4.3, S5.3 | M      |
| S5.5 | done   | `evaluate` - concrete call over the position and the current ply's accumulator, wired into search and quiescence       | D-25, D-26       | S4.6, S5.1, S5.4 | M      |
| S5.6 | done   | Mirror-symmetry test - `eval(pos) == eval(mirror(pos))` over the position corpus                                       | D-28, D-43       | S5.2, S5.5       | S      |

## Stage 6 - selectivity, one SPRT at a time

D-22 fixes the order. The unpruned baseline, frozen as the tag `baseline-unpruned` and measured in
`docs/benchmarks.md`, is the reference point for all of it and cannot be
reconstructed later.

| ID   | Status | Item                                                     | Decisions | Blockers    | Effort |
| ---- | ------ | -------------------------------------------------------- | --------- | ----------- | ------ |
| S6.0 | done   | Record the unpruned baseline                             | D-22      | S3.2, S4.6, S4.7, S4.8, S4.10 | S      |
| S6.1 | done   | Mate-distance pruning                                    | D-22      | S6.0        | S      |
| S6.2 | done   | Null-move pruning                                        | D-22      | S6.1        | M      |
| S6.3 | done   | Reverse futility                                         | D-22      | S6.2        | S      |
| S6.4 | done   | Late move reductions                                     | D-22      | S6.3        | M      |
| S6.5 | done   | Late move pruning, counting moves that passed `is_legal` | D-22      | S6.4        | S      |
| S6.6 | done   | Futility                                                 | D-22      | S6.5        | S      |
| S6.7 | done   | Internal iterative reductions                            | D-22      | S6.6        | S      |
| S6.8 | done   | Singular extensions                                      | D-22      | S6.7        | M      |
| S6.9 | done   | `tune` parameter registry, landing with S6.2             | D-36      | S6.0        | M      |

## Stage 7 - scale out

| ID   | Status | Item                                                                       | Decisions  | Blockers | Effort |
| ---- | ------ | -------------------------------------------------------------------------- | ---------- | -------- | ------ |
| S7.1 | done   | Lazy SMP                                                                   | D-24       | S6.8     | L      |
| S7.2 | done   | SPSA over the `tune` registry, search parameters only                      | D-29, D-36 | S6.9     | M      |
| S7.3 | done   | Self-generated KPK bitbase - changes `bench`, so it enters through an SPRT | D-33       | S5.5     | M      |
| S7.4 | done   | Syzygy via `pyrrhic-rs` - WDL in search, DTZ at the root                   | D-33       | S7.3     | L      |

## Stage 8 - releases

| ID   | Status | Item                                                                      | Decisions | Blockers | Effort |
| ---- | ------ | ------------------------------------------------------------------------- | --------- | -------- | ------ |
| S8.1 | todo   | Release process - per-arch binaries plus source                           | D-45      | S6.8     | M      |
| S8.2 | todo   | CCRL and CEGT submission                                                  | D-45      | S8.1     | S      |

## Stubs in place

None. The protocol and game-control skeleton (stage 2) was built ahead of S1.8, over inert stubs,
each with its final signature, a body that did nothing safely, and a `STUB(<item>)` mark in the
source. Every one has been filled: `movegen::generate` and `movegen::is_legal` by S1.8,
`movegen::is_pseudo_legal` by S4.1, `search::TranspositionTable` by S4.4, and the root search by
S4.5. `grep -rn 'STUB(S' crates/voyager/src` comes back empty. Should a new seam be built ahead of
its item, it takes the same mark and gets a row here.

`go` now searches: iterative deepening over fail-soft PVS with quiescence at the horizon (S4.6),
D-21's move ordering with killers and butterfly history (S4.7), and every draw D-3 adjudicates
in-engine (S4.8): the fifty-move rule, repetition (twofold inside the search, threefold with the
game, from D-23's one key stack), stalemate and insufficient material, each through
`draw_score(ply)`. Insufficient material had no item of its own; it landed with S4.8 to complete
INVARIANT 18's list. Graph-history interaction is handled as D-23 accepts it: draws are detected
before the table probe and never stored.

## The position corpus

`derived.db` is gone. D-43 (amended 2026-11-26) names its replacement: a generated corpus of
real-game and random-playout positions, each carrying python-chess's legal moves. It is built by
`../training/position_corpus/build.py`. The 10,000-row sample is committed as
`crates/voyager/tests/data/position-corpus.tsv`, and the 200,000-row full set is rebuilt on demand.
S1.11, S3.1 and S5.6 all read it. Their rows above say how.

## Not tracked here, deliberately

- **D-32 (no opening book) and D-34 (no persistent learning) are permanent rules**, not postponed
  work. They have no completion state.
- The two items **parked on a D-44 profile** - D-6's packed `[u8; 64]` mailbox and D-14's staged
  picker - are not schedulable. S4.9 built the picker on 2026-11-28 and D-44's timing parked it:
  1.008× against the bulk path, inside an A/A run's 0.993×. It waits, byte-identical and tested,
  on the branch `s4.9-picker` (D-14's amendment). Time it again after stage 6's pruning. D-10's PST accumulator and D-27's pawn hash were dropped by D-25.

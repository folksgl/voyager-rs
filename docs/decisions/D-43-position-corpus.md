---
id: D-43
title: Role of the local position corpus
group: H
group_name: Testing and development process
hard_to_reverse: false
status: settled
decided: 2026-09-04
amended_by:
- D-25
ratifies_existing_code: false
one_line: A generated corpus of real-game and random-playout positions with python-chess's legal
  moves is the legality oracle and position source; derived.db is gone
depends_on:
- D-4
- D-39
constrains:
- D-29
- D-28
- D-39
- D-40
refs:
- Automated_Tuning.md
- Test-Positions.md
---

## Decision

**`derived.db` is the oracle for anything numeric.** Built locally by `build_derived.py` with
recorded provenance (see CONSTANTS), `ucinewgame` before every position, engine/depth/source-hash/
build-date in a `meta` table, verified reproducible 400/400 across independent runs. It supplies
D-28's mirror-symmetry corpus, the legal-move oracle behind the first of D-40's
two differentials and the position corpus for the second, and D-39's bench position selection.

**Amended 2026-10-02 by D-25.** `derived.db` no longer supplies Texel labels, because there is no
Texel tuner. Its `sf_cp` / `sf_mate` columns remain available as a comparison oracle. What the
shipped net was trained on is the net project's decision, recorded in its provenance file (D-4);
the labels point below still applies to anything it uses.

**Amended 2026-11-26: the corpus no longer exists.** `derived.db`, `chess_analysis.db`,
`build_derived.py`, `verify_derived.py` and the vendored Stockfish 16.1 fixture predate the split of
training and data curation into `../training`, and they were deleted with it. They are not to be
recreated without a good reason. Everything this record says about them is a description of what
was, not of a resource that can be read. Each obligation it supplied therefore needs a new source,
not yet decided: D-28's mirror-symmetry corpus (S5.6), both of D-40's differentials (S1.11) and
D-39's bench position selection (S3.1). Stated reason: a fact about the workspace, recorded so the
dependent build items are not started against a file that is gone. The decision is otherwise
unchanged.

**Amended 2026-11-26: what replaces it — the position corpus.** Decided the same day, so the
obligations above have a source again:

- **What it is.** Each row is a position and the exact set of legal moves for its side to move.
  The moves come from **python-chess**, the independent implementation `derived.db`'s movegen
  blob came from. The rows come from two sources: positions sampled from real games in the
  read-only Lichess Elite PGNs that `../training` keeps (about 70%), and positions from random
  legal games started from the standard position and from roots rich in castling, promotions and
  en passant (about 30%). FENs record the en passant square after every double push
  (`docs/fen.md` §5.3), so Voyager meets pseudo-legal captures that turn out to be illegal. At
  least 10% of rows are in check where the pool has them.
- **Where it comes from.** `../training/position_corpus/build.py` builds it deterministically:
  same seed, PGNs and python-chess version, same bytes. Data curation is that project's job, and
  its Python environment already has python-chess. The build writes the full corpus, 200,000 rows,
  to `../training/data/position_corpus/positions.tsv`, and a 10,000-row sample drawn from it to
  `crates/voyager/tests/data/position-corpus.tsv`, which is committed here. The format is plain
  text, one tab-separated row per position, described in that directory's README.
- **Who reads it.**
  - D-40's legality differential checks every row against `generate` plus `is_legal`.
  - D-40's evasion differential runs on its in-check rows.
  - D-28's mirror-symmetry test runs over its positions.
  - D-39's bench rule runs over its real-game rows.
- **What it does not replace.** Nothing numeric. `derived.db`'s `sf_cp`/`sf_mate` columns have no
  successor, because nothing in v1 consumes them: D-25 removed the Texel tuner, and the net's labels
  are the net project's. The rest of this record — the oracle-for-anything-numeric role, the four
  traps, the rebuild cost — describes the deleted databases and is kept as history.

Rejected while deciding:
- **Real-game positions only** (`derived.db`'s shape). Realistic, and it almost never reaches
  under-promotions, en passant pins or bare-king endgames, which random play reaches at once.
- **Stockfish's `go perft 1` as the oracle.** Faster, but the workspace reserves Stockfish for
  labelling, and python-chess is the implementation D-40 already trusted.
- **The colour-merged blob format.** It doubled coverage per row by adding the side not to move.
  The cost was a colour-flipped clone the search never produces, and a `legal_destinations`
  primitive to build it. Twice the rows buys more coverage, more simply.
- **Committing the full corpus.** About 47 MB of text. The sample gates every push; the full set
  is rebuilt for the nightly tier.

Stated reason: the deletion recorded above left four build items with no source. D-40 and D-5 are
amended alongside this, for the differential's shape and for the package it no longer needs.

`chess_analysis.db` is used **only** as the FEN source and for its derived features. Never fit on its
raw `evaluation` column, and branch on `typeof(evaluation)='integer'` if it is read at all. Both
databases stay read-only (see INVARIANTS). The vendored Stockfish 16.1 is a GPLv3 **test fixture**
that is never linked into or distributed with Voyager (D-4).

## Why

- The upstream corpus has an `evaluation` column of undocumented engine and depth, White-relative,
  with 1,100 rows holding a *TEXT* mate score in an INTEGER column and a tail that overstates
  Stockfish by a median 11.0× above 2000 cp. Tuning against that would encode its errors as Voyager's
  evaluation. `derived.db` replaces it with ground truth whose provenance is recorded and whose
  reproducibility is verified — the difference between a tuned parameter set that can be defended and
  one that cannot.
- **One D-4 point is settled here rather than left to be re-argued:** using `sf_cp` / `sf_mate` as
  **labels** for supervised tuning is categorically not the copying of a "tuned parameter set" — no
  parameter, table, or line of code is transcribed. The cost it does carry is different and real: it
  imports Stockfish's biases and caps improvement at its level, which is why D-29 plans replacement by
  self-play labels rather than treating it as optional.
- **The corpus is load-bearing for the functional signature, not only for tuning and testing** — D-39
  draws the bench positions from it, which is precisely why D-39 commits the selected FENs as a
  `const` list instead of a query.
- Four traps to encode in the harness. SQLite returns bitboards as *signed* 64-bit, so round-trip
  anything with h8 set. `result` is non-null only for the 47 terminal positions, where a mate score
  of 0 carries no sign. The `movegen` blob is **512 bytes — 64 bitboards indexed by from-square,
  merged over both colours**, not 128 bitboards; each occupied square's entry was generated with the
  turn set to that piece's own colour. And that blob comes from **python-chess, not Stockfish** —
  `build_derived.py`'s `static_rows` is "everything derivable without the engine", so the legality
  oracle is an independent implementation rather than the engine that produced the `eval` labels.
  Two consequences for matching it: the non-mover contributes no en-passant captures, and castling
  appears as king-to-G1/C1.

## Rejected

- **Fitting on the upstream `evaluation` column** — already available, and demonstrably wrong in its
  tail.
- **Generating fresh labels per tuning run** — always current, at ~55 minutes on 10 workers per
  rebuild and no fixed reference to compare against.
- **Treating the databases as writable** — convenient, and it destroys the provenance story.

## Constrains

The provenance of any tuned parameter set that ships, and a rebuild dependency: retuning after an
engine or depth change means rerunning `build_derived.py` (resumable) and re-checking with
`verify_derived.py`.

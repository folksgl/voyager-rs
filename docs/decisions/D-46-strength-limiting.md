---
id: D-46
title: Strength limiting
group: D
group_name: Search architecture
hard_to_reverse: false
status: settled
decided: 2026-12-05
ratifies_existing_code: false
amends:
- D-31
- D-32
- D-36
- D-39
one_line: A weaker move drawn by softmax over every root move's exact score from a node-limited search, at a rating's fitted node budget and temperature, replayable from one log
depends_on:
- D-17
- D-18
- D-19
- D-23
- D-24
- D-26
- D-30
- D-31
- D-33
- D-39
constrains: []
refs:
- Playing_Strength.md
- Pawn_Advantage,_Win_Percentage,_and_Elo.md
- Iterative_Deepening.md
---

## Decision

Voyager can play weaker on purpose, at a stated rating, for people to play against. The scale
is **Lichess Rapid**: a level of rating R should make the mistakes, in size and frequency, that
Lichess Rapid players of rating R make. It is the closest public pool to untimed and 10–25
minute games, and its games are CC0 with ratings and clocks, so the scale can be fitted, not
guessed.

**Mechanism.** `search::strength`, reached through `Limits::strength`, so that every caller of
`search::search` gets it, not only `control`. A strength search:

1. clears the transposition table and thread data it is given, runs single-threaded and
   without tablebases, so its move depends on the root alone;
2. scores each root move **statically at depth 0**, by the evaluation of the position after it
   (a mate, stalemate or draw by rule scored as such), seeing no reply at all, not even a
   capture: the bottom levels leave pieces hanging the way beginners do;
3. searches depth 1, 2, … within the level's **node budget**, giving every root move the full
   window, so each has an exact score (no root scouts, no aspiration window). An aborted
   iteration is discarded whole, depth 1 included, with depth 0 standing in;
4. plays a move drawn from the last completed iteration's root scores, with weight
   `exp((U(m) − U_max) / τ)`, where `U` is the score's utility, `σ(cp/280) + κ·(σ(cp/1000) − ½)`
   for centipawn scores, above which lie the tablebase band and then the mates (CONSTANTS).

A level is a node budget N and a temperature τ. A committed table maps a rating to both,
interpolated between rows in integers. N is how far it sees, τ how far it strays from its best
move. Nodes, not time, because the browser build runs on devices about ten times apart in speed.

**Replay.** The move depends only on the scores of the deepest iteration whose cumulative node
count `C_d` (its report's `nodes`) is below N, or depth 0 if even depth 1 didn't finish, plus the
seed and the root's key. One search at a large budget, logging each iteration's root scores,
predicts the move at every smaller budget exactly. That is how the table is fitted: one log per
position, then any (N, τ) is evaluated without searching again.

**Determinism.** The draw is a stateless function of the game's seed and the root's key
(SplitMix64, the generator genfens already used), and the weights use only basic IEEE operations,
with a hand-written `exp`, so the same root and seed give the same move natively and in
WebAssembly. A strength search's results are reproducible exactly when its node budget, not the
clock or a `stop`, ends it.

**The table.** Fitted to Lichess Rapid games: per 100-point rating bucket, τ is set so the
policy's mean expected-score loss (against Stockfish 19's evaluation of every legal move) equals
the human players' in the same positions, and of those (N, τ) pairs, the one under which the
humans' actual moves are most likely is kept. Until that fit lands, `TABLE` holds placeholder
rows and no UCI option reaches it. The options, `UCI_LimitStrength` and `UCI_Elo`, arrive with
the fitted table and D-36's amendment.

**Full strength is untouched.** With `Limits::strength` at `None`, the default, the search, its
reports' content and `bench` are what they were: the root takes one extra branch per move.

## Why

- **Every root move's exact score is the whole design.** Depth caps alone barely weaken an engine
  whose quiescence sees every capture, and random moves beside a perfect search are not human. A
  draw over exact scores, in winning-chances terms, makes mistakes that scale with what is at
  stake: a big lead is played carelessly and a level position carefully, as people do.
- **The search, not the caller, has to own it.** A website that calls `search::search` directly
  would otherwise reimplement it, untested, and the table would drift from what was measured.
- **Replay makes the fit cheap and exact.** Because only completed iterations count, and the
  search clears its own state, one logged search per position stands for every budget below it.
  Without that, each candidate (N, τ) would need its own searches.
- **κ keeps won games moving.** σ(cp/280) flattens past about +8 pawns, where a pure
  winning-chances utility would let the bot shuffle. The slower curve and the banded tablebase
  and mate utilities keep a best move, mates shortest first, and a lost position resisting
  longest. 280 is the net's own scale (`voyager_nnue::SCALE`), asserted at compile time.

## Rejected

- **Depth or time caps alone.** Quiescence still sees every capture, so the bottom levels stay
  strong. Time varies with the device.
- **Stockfish-style skill levels** (a weighted pick among a few best moves): cheap, but its
  blunders are random by construction and its floor is high.
- **A human move-prediction net (Maia-style).** The most human, but it needs a policy trainer
  this workspace doesn't have, GPU training and a bigger WebAssembly download.
- **Noise added to the evaluation.** It perturbs every node, so the tree depends on the noise and
  nothing replays.
- **MultiPV passes for the root scores.** About one search per move plus scouts, more code, and no
  saving over the full window at the root.
- **PVS with a margin at the root.** Gives bounds, not scores, and what it searches would depend on
  τ, breaking replay from one log.
- **RNG state in `ThreadData`.** A stateless draw needs nothing cleared and can't drift.
- **An engine-scale (CCRL) rating.** Precise and cheap to measure, but engine Elo isn't human Elo,
  and the numbers would not match players' ratings.

## Constrains

Every new net or search change can move what a level plays like; the calibration must be
re-checked at each release. The table is meaningful only at its fitted transposition-table size
(`strength::HASH_MB`) and with release `Params`.

**Amended 2026-12-06: a rated level opens from its players' book.** The first fit matched each
rating's mean loss on held-out games, within noise at every bucket, but by phase the levels lost
more than their humans from ply 10 to 19 and less in the endgame. Plies 0 to 9 weren't sampled at
all. Human openings are learned moves, which a node-limited search doesn't reproduce. So a strength
search first asks a book (`search::strength::book`, `Settings::book`):

- **What it holds.** For each rating group (800–1099, 1100–1399, 1400–1699, 1700–1999,
  2000–2299, 2300–2699), the positions within the first 24 plies that the group's players
  reached at least 800 times in Lichess Rapid games from July to November 2026, and the moves
  they chose there with their frequencies. Move choice changes slowly with rating, so a group
  pools three 100-point buckets: fewer weight rows, and more positions with well-measured choices.
  About 20,000 positions in 1.8 MB: they hold about a third of every group's moves in the first 24 plies, essentially the
  first six to ten. A larger book buys little: 24 MB would add about ten points, because
  positions from ply 10 on are too varied for any book of a sensible size.
- **How it plays.** While the root is in the book for the level's rating, the move is drawn with
  the group's weights by the same stateless draw, from the game's seed and the root's key, and
  nothing is searched. Out of the book, the strength search takes over. A `Level::Elo` level
  names its own rating; a `Level::Fixed` one names none unless its settings do, so the
  calibration log and the replay rule are unchanged. A search restricted by `searchmoves` never
  uses it.
- **Provenance (D-4).** `tools/strength/book_games.py` extracts the openings of the games
  `sample.py` keeps, held-out games excluded, from the five months
  (`lichess_db_standard_rated_2026-07` … `-11.pgn.zst`, SHA-256 in `tools/strength/README.md`).
  `examples/strength_book.rs` replays them with Voyager's move generator and keys, and
  `tools/strength/book.py pack --min 800` writes `book.bin`. The games are CC0.
- **The fit.** Positions the book covers are left out of matching τ, since the level plays
  its humans' own choices there. The held-out report gives the book's loss beside its humans'.

Rejected: per-bucket books (the first measurement: 18 MB for coverage below this one's, because
each position carried 19 weight rows); a lower threshold (noisier frequencies, a much larger
book); a Polyglot book (D-32: only Voyager reads it, and D-11's keys are already exact).

**Amended 2026-12-06: the fitted table, and the options.** `TABLE` now holds 19 fitted rows, one
per 100-point bucket from 800 to 2600, at each bucket's mean rating (853 to 2629), so the
placeholders and "until that fit lands" above are history. The fit (`tools/strength/fit.py`,
report in `docs/strength.md`) used 446,923 positions from Lichess Rapid games, every legal move
labelled by Stockfish 19, and Voyager's log of every position at 2^19 nodes. It changed in two
ways from the plan:

- **The budget is the cheapest human-like one.** With τ matched, the humans' moves were about as
  likely at every budget from a few hundred nodes up, so the kept budget is the smallest within one
  standard error of the most likely, made non-decreasing with rating. Budgets run from 724 nodes
  at 853 to 2^19 at the top two rows.
- **Targets are pooled only where they invert.** A smooth curve through the humans' loss missed
  real structure (nine buckets by more than 2.5 SE), so weighted isotonic regression pools only
  buckets whose humans lose more than the bucket below. One pair, 1200 and 1300, was pooled.

τ is not monotone across rows: where the budget jumps, the level sees more and needs more
temperature to stray as far. Strength still rises at every row, which the fit checks on a common
set of held-out positions. On each bucket's own held-out games, every level's mean loss is within
two standard errors of its humans'. In the opening (plies 10 to 19, past the book) levels still
lose more than their humans, and in the endgame less.

`UCI_LimitStrength` and `UCI_Elo` reach it (D-36's amendment). `tests/strength_calibration.rs`
re-runs 380 held-out positions that no level plays from the book and fails when a level's expected
loss moves by more than 10%. At the fit it reproduced every row to six decimals. It runs at each
release (`docs/releasing.md`). When it fails, the log and the fit are rerun; the Stockfish labels
and the book don't depend on Voyager.

**Amended 2026-12-08: calibration v2, the table relabelled from anchor games.** The mechanism,
the replay rule (INVARIANT 41) and the book are unchanged; `TABLE` is new. The reason is a
measurement: borrowed anchors, reproduced Lichess bots rated by people (`tools/strength/anchors.py`,
`replay.py`), played 1.1.0's levels on Spot and found them compressed: the level labelled 853
played about 885, the one labelled 1900 about 1697 (all anchors, the scale chosen below). Matching a rating's mean loss doesn't put a
level at that rating, and 100-point buckets were too noisy to place rows 50 points apart (a
50-point step moves the humans' loss by about 2%, and 1.1.0's targets were good to about ±1.7%).
What changed:

- **More positions, fitted every 50 points.** 3,959,263 positions from five months, 600 to 2600,
  sampled with an established-player filter that no longer depends on the game's result.
  `tools/strength/fit2.py` matches a setting every 50 points to a local linear target over exact
  ratings, with budgets rising at most half a power of two a step. Losses stay in Stockfish's
  expected score: a table matched in a win-probability model by rating (`units.py`) played
  about 100 points stronger at the bottom in the anchor games, and no closer at the top.
- **Each row's rating is measured.** `tools/strength/anchor_games.py` played every setting
  from 600 to 2300 against 13 anchors (863 to 1845 by people) and its neighbours, 168,000 games,
  fitted jointly with a self-play factor and widened for the anchors' disagreement.
  `tools/strength/relabel.py` keeps the settings, smooths the measured curve and gives each row
  the rating it played at: 32 rows, every 50 from 800 to 2300, and 2347, the strongest setting.
- **All thirteen anchors set the scale** (the user's choice). Seven agree with their human ratings
  within two standard errors. The four lowest all play stronger in the games than people rate
  them, so keeping only the seven would have left the bottom to setting-against-setting games
  alone, 30 to 46 points higher.
- **Above 2000 the rows are not measured.** No anchor reaches there. The offset measured from
  settings 2000 to 2300 (about −270) is carried to the strongest setting, so `UCI_Elo`'s maximum
  falls from 2629 to 2347 (the user's choice, over blending back to the human fit).

Rejected: keeping 1.1.0's labels (the anchors measured them about 30 points too high at the
bottom and 200 too low at 1900); matching in the win-probability units (measured worse); labels from
the seven consistent anchors only (above); blending back to the human fit above the anchors (it
would label the top rows about 250 points too high, against the trend the games showed). The
report is `docs/strength.md`; the error is about ±100 below 1350 and ±50 to ±75 from 1350 to 2000,
from the anchors' disagreement, and the rows above 2000 could be off by 100 to 150 either way.
`tests/strength_calibration.rs` was rebuilt for the new rows and reproduces every one to six
decimals. A last anchor run played the shipped table itself (120,800 games): every level from 800
to 2050 measured within 11 points of its label.

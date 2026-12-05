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

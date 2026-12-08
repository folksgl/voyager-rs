# Changelog

Each release's section is also its GitHub Release notes (`tools/release/package.py`).
`docs/releasing.md` says when a release is cut. Elo figures are self-play SPRT results from
`docs/sprt.md`. Gains measured against Voyager's own past overstate gains against other engines.

## Unreleased

**Licence**
- Voyager is now licensed MIT only (`LICENSE`). Releases up to 1.2.0 remain available under
  MIT OR Apache-2.0.

## 1.2.0 - 2026-12-08

Strength limiting, recalibrated. Full strength is unchanged: the search and the net are 1.1.0's, and
`bench` gives the same node count.

**Strength limiting**
- `UCI_Elo` now runs from 800 to 2347 (1.1.0: 853 to 2629), with a level every 50 points. A saved
  setting above 2347 is now refused, and the level stays where it was. Each level's rating was
  measured in 168,000 games against 13 bots that people have rated on Lichess, instead of being
  read off the human moves it imitates. 1.1.0's levels were too close together: its weakest
  played about 30 points above its label and its 1900 about 200 below.
- The levels' node budgets and temperatures were refitted to 3.96 million positions from human
  games, nine times as many. Strength rises at every level.
- Above 2000 no rated bot reaches, so those levels carry the offset measured just below them.
  `docs/strength.md` has the method, the measurements and how far to trust them.

## 1.1.0 - 2026-12-07

The first public release. It beats 1.0.0 by **+297.8 ± 6.3** Elo in short games (8 s + 0.08 s) and
**+244.8 ± 8.4** in longer ones (40 s + 0.4 s). Those were measured on 2 December. Two search changes
added since then gained a little more. It can also play weaker, at a chosen human rating.

**Strength limiting**
- `UCI_LimitStrength` and `UCI_Elo` make Voyager play like a Lichess Rapid player rated 853 to
  2629 (default 1500). Full strength is unchanged.
- Each level draws its move from every root move's exact score in a short search. Its node budget
  and temperature were fitted to 446,923 positions from human games, so its mistakes match the
  size and frequency of its rating's. Each level opens from a book of what players of its rating
  chose.
- In engine games every level beats the one below it. On CCRL Blitz the levels range from about
  500 to 2430.
- `docs/strength.md` has the method, the held-out results and the engine ladder.

**Evaluation**
- A new NNUE network, `k1m-80`, with eight king buckets. It was trained on 520 million positions:
  Lichess Elite games scored by Stockfish 19, and Leela Chess Zero training data
  (`PROVENANCE.json`).

**Search**
- Continuation history and pawn correction history.
- Multicut, double extensions, and singular extensions from depth 6.
- Late moves are reduced more at expected cut nodes.
- Pruning margins retuned by SPSA.
- `voyager bench` now prints 6,485,777 nodes.

**Time management**
- Voyager stops sooner when its best move is stable and has taken most of the search, and keeps a
  soft limit below the hard one.

**Speed**
- Faster move generation, move ordering and network updates, and a transposition table on huge
  pages (Linux).
- Release binaries are now built with profile-guided optimization.

## 1.0.0 - 2026-11-29

The first release.

**Protocol**
- UCI (`docs/uci.md`): `go` with clocks, `movestogo`, `movetime`, `depth`, `nodes`,
  `infinite`, `searchmoves` and pondering, plus `go perft`.
- Options:
  - `Hash` (1–65536 MiB);
  - `Threads` (1–1024);
  - `Move Overhead`;
  - `Ponder`;
  - `SyzygyPath`.
- `voyager bench` prints the engine's functional signature: 7,271,965 nodes.

**Board and moves**
- Bitboards with magic sliding attacks.
- Legal move generation, checked by perft against a standard suite and a position corpus whose
  legal moves come from python-chess.

**Evaluation**
- An NNUE network, `v1a-40`, embedded in the binary. It was trained on positions from Lichess
  Elite games, labelled by Stockfish 19 (`PROVENANCE.json`).
- Inference uses AVX2 in the `x86-64-v3` build and AVX-512 in the `x86-64-v4` build.

**Search**
- **Core:** fail-soft PVS with iterative deepening and aspiration windows. Lockless transposition
  table. Move ordering by SEE, killers and history.
- **Pruning** (gain over the previous step, Threads=1):

  | Technique | Elo |
  |---|---|
  | Null-move pruning | +220.6 ± 64.6 |
  | Reverse futility | +141.7 ± 48.5 |
  | Late move reductions | +147.8 ± 43.1 |
  | Late move pruning | +41.4 ± 24.3 |
  | Futility | +18.7 ± 13.8 |
  | Internal iterative reductions | +24.1 ± 14.9 |
  | Singular extensions | +52.4 ± 21.2 |

  Mate-distance pruning is also in, passed as a non-regression.
- **Tuning:** SPSA over the search margins on OpenBench, worth another +7.8 ± 5.4.
- **Threads:** Lazy SMP. 4 threads beat 1 by +139.2 ± 32.8.
- **Endgames:**
  - a built-in KPK bitbase recognises drawn king-and-pawn endings;
  - Syzygy tablebases (`SyzygyPath`) give WDL scores inside the search and the DTZ move at a
    covered root.
- **Time management:** soft and hard limits, with `Move Overhead` held back for lag.

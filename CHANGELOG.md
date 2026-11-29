# Changelog

Each release's section is also its GitHub Release notes (`tools/release/package.py`).
`docs/releasing.md` says when a release is cut. Elo figures are self-play SPRT results from
`docs/sprt.md`. Gains measured against Voyager's own past overstate gains against other engines.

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

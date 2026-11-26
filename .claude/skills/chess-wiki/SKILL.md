---
name: chess-wiki
description: Index of the local Chess Programming Wiki pages in ../reference/. Use when designing or reviewing search (alpha-beta, quiescence, iterative deepening, transposition table, move ordering, repetition, draws), evaluation (material, piece-square tables, tapered eval, SEE, NNUE, tuning), board representation, bitboards, Zobrist hashing, move encoding, tablebases, opening books, or engine testing (SPRT, Elo, test suites) — and before recalling a chess-programming technique from memory.
---

# Chess Programming Wiki (local subset)

77 pages from <https://chessprogramming.org>, converted to Markdown, live in `../reference/`
(relative to the repo root: `/home/folksgl/chess/reference/`). They are a **curated subset**, not
the whole wiki. Read the page before designing from memory; the settled choices are still the
records in `docs/decisions/`, and the wiki is background, not authority over them.

## Reading them

- Sizes vary from 2K to 187K. For anything marked **large** below, Grep for `^## ` headings or a
  keyword first, then Read with `offset`/`limit`. Never read a page over ~40K whole.
- Most of each page past the prose is `## Publications`, `## Forum Posts`, `## External Links` —
  skip those unless hunting for a source.
- In-page links like `[Minimax](Minimax.md)` usually point at pages that are **not** local.
  If a page isn't in the index below, say so and cite `https://chessprogramming.org/<Title>` rather
  than presenting recalled content as the wiki's.
- The decision records' `refs:` cite ~170 pages; only ~57 are here. Check the file exists before
  relying on it.
- Licence: CC BY-SA 3.0 (`../reference/ATTRIBUTION.md`). Cite the page by name in comments and
  decision records; don't paste passages into Voyager source.

## Index

### Board (`board`)
- `Board_Representation.md` (10K) — overview: piece-centric vs square-centric, hybrid layouts.
- `Bitboards.md` (34K) — bitboard basics, set operations, general techniques.
- `Square_Mapping_Considerations.md` (7K) — square ↔ bit index mapping, file/rank deduction, endianness.
- `Bitboard_Serialization.md` (16K) — iterating set bits (bitscan loops, reset-LS1B).
- `Population_Count.md` (46K, large) — popcount methods, hardware vs SWAR.
- `SIMD_and_SWAR_Techniques.md` (16K) — SIMD/SWAR bit tricks.
- `Flipping_Mirroring_and_Rotating.md` (41K, large) — bitboard flips, mirrors, rotations.
- `Vertical_Flipping.md` (3K), `Horizontal_Mirroring.md` (3K), `Color_Flipping.md` (10K) — the individual transforms; colour flip for eval symmetry testing.
- `Zobrist_Hashing.md` (29K) — key generation, incremental update, collisions.
- `Chess_Position.md` (13K) — what defines a position (incl. state beyond piece placement).
- `Side_to_move.md` (2K) — side-to-move conventions.

### Make/unmake and moves (`board`, `movegen`)
- `Make_Move.md` (5K) — make-move responsibilities.
- `Copy-Make.md` (6K) — copy-make vs make/unmake trade-off.
- `Incremental_Updates.md` (9K) — incrementally maintained state (hash, material, PST).
- `Move_Generation.md` (35K) — pseudo-legal vs legal generation, staged generation.
- `Encoding_Moves.md` (22K) — packed move formats, information required, decorations.

### Search (`search`)
- `Search.md` (45K, large) — overview and taxonomy of search techniques.
- `Alpha-Beta.md` (51K, large) — alpha-beta, fail-hard/soft, pseudocode.
- `Iterative_Deepening.md` (18K) — ID loop, PV reuse, time control interplay.
- `Principal_Variation.md` (22K) — collecting and reporting the PV.
- `Quiescence_Search.md` (33K) — stand-pat, captures/checks in qsearch, limits.
- `Transposition_Table.md` (81K, large) — entry contents, bound types, replacement, mate scores, parallel TT.
- `Move_Ordering.md` (42K, large) — hash move, MVV-LVA, killers, history, staged ordering.
- `Depth.md` (35K) — draft vs ply index, fractional plies, max depth.
- `Ply.md` (3K) — ply definition.
- `Score.md` (27K) — score ranges, mate scores, score types.
- `Horizon_Effect.md` (19K) — horizon effect and mitigations.
- `Search_Instability.md` (8K) — causes of instability (TT, pruning, GHI).
- `Repetitions.md` (44K, large) — repetition detection, rules, draw score assignment.
- `Fifty-move_Rule.md` (9K) — 50-move rule and halfmove clock.
- `Draw_Evaluation.md` (8K) — scoring draws.
- `Contempt_Factor.md` (7K) — draw contempt.

### Evaluation (`eval`)
- `Evaluation.md` (48K, large) — overview: terms, linear combination, design.
- `Evaluation_Philosophy.md` (5K) — general design principles for eval.
- `Material.md` (21K) — material balance, insufficient material, material hashing.
- `Point_Value.md` (22K) — piece values across programs.
- `Point_Value_by_Regression_Analysis.md` (34K) — deriving piece values from game data.
- `Centipawns.md` (8K), `Millipawns.md` (4K) — score units.
- `Pawn_Advantage,_Win_Percentage,_and_Elo.md` (10K) — mapping eval to win probability.
- `Piece-Square_Tables.md` (23K) — PST design and use.
- `Simplified_Evaluation_Function.md` (12K) — Tomasz Michniewski's ready-made PSTs and values.
- `Tapered_Eval.md` (13K) — mg/eg interpolation by phase.
- `Game_Phases.md` (3K) — phase definitions.
- `Static_Exchange_Evaluation.md` (29K) — SEE algorithms and uses.
- `Lazy_Evaluation.md` (5K) — early-exit eval with margins.
- `Asymmetric_Evaluation.md` (7K) — side-dependent eval terms.
- `Evaluation_Discontinuity.md` (3K) — discontinuities and their effects.

### NNUE, tuning and learning (`eval`, training)
- `NNUE.md` (73K, large) — architecture, accumulator, incremental update, quantization.
- `Stockfish_NNUE.md` (40K) — Stockfish's NNUE specifics and history.
- `Neural_Networks.md` (187K, large) — general NN background.
- `Deep_Learning.md` (92K, large) — deep learning background.
- `Automated_Tuning.md` (119K, large) — Texel tuning, gradient methods, SPSA overview.
- `Minimax_Tree_Optimization.md` (12K) — MMTO supervised tuning.
- `Eval_Tuning_in_Deep_Thought.md` (19K) — historical eval tuning.
- `Learning.md` (173K, large) — learning in chess programs, overview.
- `Supervised_Learning.md` (12K), `Reinforcement_Learning.md` (69K, large), `Temporal_Difference_Learning.md` (58K, large) — learning paradigms.
- `AlphaZero.md` (55K, large), `Leela_Chess_Zero.md` (47K, large) — MCTS + NN engines.

### Notation and test data (`notation`, tests)
- `Forsyth-Edwards_Notation.md` (15K) — FEN (`docs/fen.md` is the authority for Voyager).
- `Extended_Position_Description.md` (12K) — EPD opcodes (`bm`, `am`, `id`, …).
- `Portable_Game_Notation.md` (17K) — PGN.
- `Algebraic_Chess_Notation.md` (23K) — SAN/LAN.
- `Test-Positions.md` (49K, large) — test suites catalogue.
- `Silent_but_Deadly.md` (14K) — Dann Corbit's EPD tuning test suite.

### Endgame, books, databases
- `Endgame_Tablebases.md` (103K, large) — tablebase formats and use in search.
- `Syzygy_Bases.md` (55K, large) — Syzygy WDL/DTZ, probing.
- `Opening_Book.md` (44K, large) — book formats and handling.
- `Databases.md` (10K) — game databases.

### Engine testing and strength
- `Engine_Testing.md` (29K) — testing methodology.
- `Sequential_Probability_Ratio_Test.md` (8K) — SPRT.
- `Match_Statistics.md` (102K, large) — Elo error bars, LOS, statistics.
- `Playing_Strength.md` (73K, large) — Elo, rating, strength factors.

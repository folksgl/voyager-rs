# Voyager constants

Every fixed number the settled decisions pin down, with the decision that owns it. Change one only by
amending that record.

## Score layout (D-26)

```
INFINITE          = 32001
MATE              = 32000     mate band:   [31744, 32000]
MATE_IN_MAX_PLY   = 31744     = MATE - MAX_PLY
TB_WIN            = 31743     TB band:     [31487, 31743]
TB_WIN_IN_MAX_PLY = 31487     = TB_WIN - MAX_PLY
MAX_PLY           = 256       normal eval: |score| < 31487
```

Everything fits in `i16` (`i16::MAX` is 32767) so negation never overflows, and the bands are ordered
so a single comparison classifies a score. The TB band is reserved by D-33 and is exempt from D-19's
ply adjustment. Search arithmetic is nevertheless `i32` (INVARIANTS 24).

`evaluate`'s result is clamped to `(-TB_WIN_IN_MAX_PLY, TB_WIN_IN_MAX_PLY)` exclusive, so a net
output can never enter the TB or mate band (D-26).

NNUE accumulator stack: `MAX_PLY + 1` entries per thread in `ThreadData` (D-24, D-25).

## Memory and layout

| Value | Meaning | Owner |
| --- | --- | --- |
| 16 bytes | Transposition-table entry — `[AtomicU64; 2]`: `data` (16-bit move, 16-bit score, 16-bit static eval, 8-bit depth, packed generation+bound byte) and `key ^ data` | D-19 |
| 4 entries / 64 B | Bucket, `#[repr(align(64))] struct Bucket([[AtomicU64; 2]; 4])`, one cache line | D-19 |
| move 0–15, score 16–31, eval 32–47, depth 48–55, bound 56–57, generation 58–63 | The `data` word's bit layout. Bound codes: 0 empty, 1 upper, 2 lower, 3 exact. The generation is the table age's low 6 bits. Static eval `i16::MIN` means none | D-19 |
| depth + 1, clamped to `[−1, 254]` | Stored depth, as a `u8` | D-19 |
| `(key × buckets) >> 64` | Bucket index (multiply-high; amended 2026-11-27) | D-19 |
| first 1000 entries | `hashfull` sample: occupied entries stored this search, in permille | D-19 |
| `depth + 2 * (age match)` | Replacement score within a bucket | D-19 |
| ~840 KiB | Magic attack tables, built by `const fn` from checked-in magic literals (black-magic variants would be ≈692 KiB) | D-7 |
| 24 KiB, 196,608 bits | D-33's KPK bitbase, `kpk.bin`: one bit per position, set when the pawn's side wins; index `((stm × 24 + pawn) × 64 + strong king) × 64 + weak king` after normalising the pawn's side to White and the pawn to files a–d (`pawn = (rank − 1) × 4 + file`, ranks 2–7). 111,282 wins (S7.3) | D-33 |
| 128 KB | Triangular PV table, 256 × 256 × 2, in heap `ThreadData` | D-18 |
| 2,568 B / ply | A `MoveList` (`[Move; 256]` and its length) + `[i64; 256]` of packed keys, `MAX_PLY + 1` of them in heap `ThreadData` (~645 KiB a thread) | D-15 |
| 8 MiB | Explicit `stack_size` for spawned search threads (Rust's default is 2 MiB) | D-24 |
| ~32 KB / thread | Butterfly history | D-21 |
| 128 KB / thread | Pawn correction history: 2 × 16,384 `i32` entries in 1/256 cp, indexed by side to move and the pawn key's low 14 bits; a correction is at most ±64 cp, and an update weighs `depth + 1` (at most 16) parts in 256 (S4) | D-22 |
| ~2.4 MB / thread | Continuation history, `[previous piece][previous to][piece][to]` as `i32`, read at one and two plies (S3) | D-21 |
| 2 bytes | Mailbox element, `Option<Piece>` via a `PieceKind` niche — 128 B, two cache lines | D-6 |
| 256 | Move-list bound (pseudo-legal; the quoted 218 is the *legal* maximum and not the relevant bound) | D-15 |

## Search and time

| Value | Meaning | Owner |
| --- | --- | --- |
| ±25 cp | Initial aspiration window at the root, widening exponentially on failure | D-17 |
| P 100, N 300, B 300, R 500, Q 900, K 20,000 | `movegen::SEE_VALUES`, exchange values for SEE only (the evaluation is the net); set at S4.2 (a `const`, not in the `tune` registry). Quiescence's SEE filter and delta pruning read them, so changing one moves `bench` | D-20, D-21 |
| 263 cp | Quiescence's per-move delta-pruning margin: skip a capture when stand-pat + victim's SEE value + 263 ≤ alpha (S4.6, 200 until S7.2's SPSA, 259 until R0's); the `tune` parameter `DeltaMargin`, 0–1,000 (S6.9) | D-20 |
| 3 | `NmpMinDepth`: the shallowest depth null-move pruning is tried at (S6.2); `tune`, 1–8 | D-22 |
| 3 + depth / 3 | Null-move reduction R: `NmpBase` (3, `tune` 1–6) + depth / `NmpDivisor` (3, `tune` 1–12); the null move is searched to depth − 1 − R (S6.2) | D-22 |
| 6 | `NmpVerifyDepth`: a null-move fail-high this deep is verified by a search at depth − R with null moves off in its whole subtree (S6.2); `tune`, 1–32 | D-22 |
| 8 | `RfpMaxDepth`: the deepest depth reverse futility pruning is tried at; never inside a null-move verification search (S6.3); `tune`, 1–16 | D-22 |
| 66 × depth | Reverse futility margin: a non-PV node out of check is cut, returning static eval − margin, when that still reaches beta; `RfpMargin` (66, `tune` 10–400) per ply (S6.3; 80 until S7.2, 72 until R0) | D-22 |
| trunc(0.67 + ln(depth) × ln(moves) / 1.66) | Late move reduction table, by depth and legal-move number (both capped at 63): `LmrBase` (67 hundredths, `tune` 0–300) and `LmrDivisor` (166 hundredths, `tune` 100–600), 50 and 200 until S7.2; one ply less at PV nodes, clamped so the scout stays at depth ≥ 1 (S6.4) | D-22 |
| 3 | `LmrMinDepth`: the shallowest depth late quiet moves are reduced at (S6.4); `tune`, 1–8 | D-22 |
| 3 | `LmrMinMoves`: legal moves searched in full at a node before any is reduced; captures, promotions, checks and evasions are never reduced (S6.4); `tune`, 1–16 | D-22 |
| 2 | `LmrCutNode`: plies more a late quiet move is reduced at an expected cut node, before the clamp (search block patch 4b); `tune`, 0–4 | D-22 |
| max(1, 5 + 120 × depth² / 100) | Late move pruning: legal moves searched at a non-PV node out of check before its remaining quiet moves are skipped, and only once something searched isn't a forced loss: `LmpBase` (5, `tune` 1–20) and `LmpScale` (120 hundredths, `tune` 25–400), 4 and 100 until S7.2; 6, 9, 15, 24, 35, 48 at depths 1–6 (S6.5) | D-22 |
| 6 | `LmpMaxDepth`: the deepest depth late move pruning is tried at (S6.5); `tune`, 1–16 | D-22 |
| 99 + 76 × depth | Futility margin, in centipawns: a non-PV node out of check, with alpha outside the mate and tablebase bands, whose static eval plus this is at or below alpha skips its quiet moves once something searched isn't a forced loss, each raising the fail-soft score to that value: `FutBase` (99, `tune` 0–500) and `FutMargin` (76 per ply, `tune` 10–400), both 100 until S7.2, 106 and 80 until R0 (S6.6) | D-22 |
| 6 | `FutMaxDepth`: the deepest depth futility pruning is tried at (S6.6); `tune`, 1–16 | D-22 |
| 4 | `IirMinDepth`: the shallowest depth at which a node with no table move is searched one ply shallower, after reverse futility and null move (internal iterative reductions, S6.7); `tune`, 2–16 | D-22 |
| 6 | `SeMinDepth`: the shallowest depth at which the table move is tested for a singular extension, below twice the iteration's depth (S6.8; 8 until S6d); `tune`, 4–16 | D-22 |
| 3 | `SeDepthMargin`: how much shallower than the node a lower-bound or exact table entry may be and still be tested for a singular extension (S6.8); `tune`, 1–8 | D-22 |
| 19 cp | `SeDoubleMargin`: a non-PV node's table move is extended two plies, not one, when the singular search fails more than this below the singular beta (S6b, 20 until R0); `tune`, 0–200 | D-22 |
| 6 | `SeDoubleLimit`: the most double extensions one path from the root may take (S6b); `tune`, 0–16, frozen in SPSA like the depth thresholds | D-22 |
| 2 × depth | Singular margin, in centipawns: the table move is extended by a ply when a search of the node without it, at `(depth − 1) / 2`, can't reach the table score minus this. `SeMargin` (2 per ply, `tune` 0–10; 3 from S7.2 until R0) (S6.8) | D-22 |
| 0 | The depth quiescence stores in the transposition table | D-19, D-20 |
| 16,384 | `HISTORY_MAX`: gravity keeps every butterfly-history entry within ±16,384 (S4.7); a `tune` parameter from stage 6 | D-21 |
| min(16 × depth², 1,536) | `history_bonus(depth)`, the one history scale: +bonus to the quiet that cut, −bonus to each quiet searched before it, applied as `entry += bonus − entry × \|bonus\| / 16,384` (S4.7); both numbers `tune` parameters from stage 6 | D-21 |
| 2³⁰ / 2²⁸ + key / 2²⁷ + 1, 2²⁷ / history / −2²⁸ + key / −2²⁹ | Ordering bands, high first: table move; SEE ≥ 0 capture or queen promotion, by `tactical_key`; killers, newest first; other quiets by history; SEE < 0 capture or queen promotion; under-promotion. Ties in generation order (S4.7) | D-21 |
| `remaining / 20 + increment / 2` | Base time allocation (`movestogo` divides instead of 20, clamped to 1–20). The soft limit is `TmSoftPct` (60%, `tune` 20–100) of it; the hard limit `TmHardPct` (200%, `tune` 100–500) of it, at most `TmMaxPct` (80%, `tune` 30–95) of the remaining time; both less `Move Overhead`. Until S1.1 (2026-11-30), soft = hard = the base | D-31 |
| 140%, −15 per iteration, ≥ 70% | Best-move stability's scale on the soft limit after each completed iteration: `TmStabMax` (140%, `tune` 50–300) just after the best move changed, `TmStabStep` (15 points, `tune` 0–50) less per further iteration it holds, at least `TmStabMin` (70%, `tune` 20–100). Never past the hard limit; `movetime` is never scaled. Stubbed at 1.0 until S1.2 (2026-11-30) | D-31 |
| (150% − share) × 135% | Node-fraction scale on the soft limit after each completed iteration, the share being the best move's part of the last root search's nodes: `TmNodeBase` (150%, `tune` 100–250) and `TmNodeMul` (135%, `tune` 50–300). Multiplies the stability scale; never past the hard limit. Added in S1.3 (2026-11-30) | D-31 |
| every 1024 nodes | Stop-flag poll interval | D-31, D-37 |
| 1 | `MultiPV` in v1 | D-18 |

## Strength limiting (D-46)

| Value | Meaning | Owner |
| --- | --- | --- |
| 280 cp | `strength::CP_SCALE`: the winning-chances curve σ(cp / 280), the net's own scale (`voyager_nnue::SCALE`, asserted at compile time) | D-46 |
| κ = 0.05, 1000 cp | `strength::KAPPA` and `PROGRESS_SCALE`: the slower curve's weight and scale, U(cp) = σ(cp/280) + κ·(σ(cp/1000) − ½) | D-46 |
| 1 + κ·(½ + 1/(4(p + 1))), 1 + κ·(1 + 1/p) | Utility of a tablebase win p plies from `TB_WIN`, and of a mate p plies from `MATE`; U(−s) = 1 − U(s), a draw ½ | D-46 |
| millionths of a utility point | The unit of a level's temperature τ; 0 always plays the best move, the first of equals in generation order | D-46 |
| exp((U − U_max) / τ) | A root move's weight in the draw | D-46 |
| SplitMix64(SplitMix64(seed).next() ⊕ key).next() >> 11, × 2⁻⁵³ | The draw in [0, 1) from the game's seed and the root's Zobrist key | D-46 |
| 16 MiB | `strength::HASH_MB`: the table size the strength table is fitted at | D-46 |
| 800 – 2347, default 1500 | `strength::TABLE`'s range and `ELO_DEFAULT`, Lichess Rapid: 32 rows, settings fitted to human moves and ratings measured against anchors, 2026-12-08 (`docs/strength.md`) | D-46 |
| ± 10% | `tests/strength_calibration.rs`'s tolerance on a row's expected loss before the table needs refitting | D-46 |
| 800, 1100, 1400, 1700, 2000, 2300 – 2699 | The book's rating groups (`book.py --groups`) | D-46, D-32 |
| 24 plies, 800 games | The book's depth, and how often a group's players must reach a position for it to enter the group's book | D-46 |
| round(255 · count / top), dropped below 1/510 | A book move's weight | D-46 |

## UCI options (D-36)

| Option | Default | Range / note |
| --- | --- | --- |
| `Hash` | 16 MiB | 1 – 65536 |
| `Threads` | 1 | 1 – 1024: Lazy SMP (D-24, S7.1) |
| `Move Overhead` | 10 ms | subtracted from the hard limit (D-31) |
| `Ponder` | — | |
| `SyzygyPath` | empty (`<empty>`) | table directories, `:`-separated (`;` on Windows); empty means none (D-33, S7.4, S8.1) |
| `UCI_LimitStrength` | false | play at `UCI_Elo` (D-46) |
| `UCI_Elo` | 1500 | 800 – 2347, Lichess Rapid; the table's range (D-46) |
| `MultiPV` | — | appears only when the feature lands |
| `UCI_Chess960` | — | never appears (D-3) |

## Testing and release

| Value | Meaning | Owner |
| --- | --- | --- |
| `[0, 10]` / `[-10, 0]` | SPRT bounds for gainers / non-regressions, in **normalized** Elo (OpenBench's pentanomial SPRT; fastchess `model=normalized` locally), α = β = 0.05. Amended 2026-11-29 from `[0, 20]` / `[-20, 0]`: the top-200 step of the schedule below, at about 3304 CCRL Blitz. (Amended 2026-11-28 from logistic `[0, 10]` / `[-10, 0]`, the same resolution at Voyager's draw rate.) | D-41 |
| `[0, 6]` / `[-6, 2]` (nElo) | The next tightening, inside the top 30 (the logistic `[0, 3]` rescaled by about 2.2) | D-41 |
| 100,000 pairs | SPRT cap: the scaler finishes a test at 200,000 games without a verdict and it is reported as inconclusive (`openbench/scaler.json`). Amended 2026-11-29 from 20,000 pairs | D-41 |
| ~8s + 0.08s, Hash 16 | STC self-play time control, adjudication on | D-41 |
| 40s + 0.4s, Hash 64 | LTC self-play time control (`ltc`, `ltc-nonreg`; `smp-ltc` at Threads=4, Hash 256), the same bounds and adjudication. Added 2026-11-29 | D-41 |
| `openbench/scaler.json`'s spend caps | A monthly cap and a total one, with fleet time priced per vCPU-hour. Added 2026-11-29 | D-41, D-1 |
| 8-move balanced book | Supplied by the *harness*, never by the engine (D-32): `8moves_v3.pgn`, 34,700 openings, kept in the workspace's `books/` and never committed; source and SHA-256 in `docs/sprt.md` | D-41 |
| draw: move 40+, 8 moves within 10 cp; resign: 3 moves at 600 cp, both sides agreeing | Self-play adjudication thresholds (`examples/sprt.rs`) | D-41 |
| 50 positions | `bench` set: game row 1 and every 140th after it, from the committed corpus sample's real-game rows, pinned in `src/bench.rs`, searched to depth 12 (`bench::DEPTH`; 6 until version 0.2.0) in a 16 MiB table (`bench::HASH_MB`) cleared before each position | D-39 |
| 5 timed + 1 warm-up runs per command, ABBA-interleaved; start refused above load 0.5 | Timing protocol defaults (`examples/timing.rs`) | D-44 |
| depth 5 + sampled differentials | Per-push perft gate | D-40 |
| depth 6+, full-corpus differentials, slow non-bulk unhashed run | Nightly / on-demand perft gate | D-40 |
| ~30 Elo | Accumulated SPRT gain that triggers a release | D-45 |
| 200,000 rows, about 70% real-game / 30% random-playout, at least 10% in check where available | The position corpus: positions with python-chess's legal moves for the side to move; rebuilt by `../training/position_corpus`, never committed whole | D-43, D-40 |
| 10,000 rows | The committed sample of it, `crates/voyager/tests/data/position-corpus.tsv`, checked by every `cargo test` | D-43, D-40 |

## Toolchain (D-2)

Rust `stable`, edition 2024, `rust-version = "1.99"`. CPU baseline `x86-64-v3` (AVX2, BMI1/BMI2, FMA,
MOVBE, `popcnt`), with a `v4` (AVX-512) release build beside it (`RUSTFLAGS` plus an explicit
`--target`). No `v2` build and no runtime dispatch.

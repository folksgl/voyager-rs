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
| 4 entries / 64 B | Bucket, `#[repr(align(64))] struct Bucket([AtomicU64; 8])`, one cache line | D-19 |
| `depth + 2 * (age match)` | Replacement score within a bucket | D-19 |
| ~840 KiB | Magic attack tables, built by `const fn` from checked-in magic literals (black-magic variants would be ≈692 KiB) | D-7 |
| 128 KB | Triangular PV table, 256 × 256 × 2, in heap `ThreadData` | D-18 |
| 1,536 B / ply | `[Move; 256]` + `[i32; 256]` on the stack (~393 KB at the 256-ply maximum) | D-15 |
| 8 MiB | Explicit `stack_size` for spawned search threads (Rust's default is 2 MiB) | D-24 |
| ~32 KB / thread | Butterfly history | D-21 |
| 2 bytes | Mailbox element, `Option<Piece>` via a `PieceKind` niche — 128 B, two cache lines | D-6 |
| 256 | Move-list bound (pseudo-legal; the quoted 218 is the *legal* maximum and not the relevant bound) | D-15 |

## Search and time

| Value | Meaning | Owner |
| --- | --- | --- |
| ±25 cp | Initial aspiration window at the root, widening exponentially on failure | D-17 |
| `remaining / 20 + increment / 2` | v1 time cap, structured as a soft and a hard limit with the stability multiplier stubbed at 1.0 | D-31 |
| every 1024 nodes | Stop-flag poll interval | D-31, D-37 |
| 1 | `MultiPV` in v1 | D-18 |

## UCI options (D-36)

| Option | Default | Range / note |
| --- | --- | --- |
| `Hash` | 16 MiB | 1 – 65536 |
| `Threads` | 1 | capped at 1 until Lazy SMP ships (D-24) |
| `Move Overhead` | 10 ms | subtracted from the hard limit (D-31) |
| `Ponder` | — | |
| `MultiPV`, `SyzygyPath` | — | appear only when those features land |
| `UCI_Chess960` | — | never appears (D-3) |

## Testing and release

| Value | Meaning | Owner |
| --- | --- | --- |
| `[0, 10]` / `[-10, 0]` | SPRT bounds for gainers / non-regressions | D-41 |
| `[0, 5]` / `[-5, 0]`, then `[0, 3]` / `[-3, 1]` | Tightened bounds inside the top 200, then the top 30 | D-41 |
| ~8s + 0.08s | STC self-play time control, adjudication on | D-41 |
| 8-move balanced book | Supplied by the *harness*, never by the engine (D-32) | D-41 |
| depth 5 + sampled differentials | Per-push perft gate | D-40 |
| depth 6+, full 200,000-position differentials, slow non-bulk unhashed run | Nightly / on-demand perft gate | D-40 |
| ~30 Elo | Accumulated SPRT gain that triggers a release | D-45 |
| Stockfish 16.1, depth 14, `Threads=1` | `derived.db` provenance, `ucinewgame` before every position, reproducible 400/400 | D-43 |
| 200,000 FENs × one 512-byte blob = 64 bitboards, from-square indexed, both colours merged | `derived.db`'s `movegen` blob — the independent legality oracle, produced by python-chess (not Stockfish) | D-43, D-40 |
| 47 | Terminal positions in the corpus (the only rows where `result` is non-null) | D-43 |
| ~55 min on 10 workers | Cost of a full `derived.db` rebuild | D-43 |

The last four rows describe `derived.db`, which no longer exists (D-43, amended 2026-11-26). They
record what it was, not a corpus that can be read.

## Toolchain (D-2)

Rust `stable`, edition 2024, `rust-version = "1.99"`. CPU baseline `x86-64-v3` (AVX2, BMI1/BMI2, FMA,
MOVBE, `popcnt`), with an optional `v4` (AVX-512) release build. No `v2` build and no runtime
dispatch in v1.

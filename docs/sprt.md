# Voyager SPRT record

D-41: no functional patch merges without a passing SPRT. The only exception is a bug fix proved
correct by perft or the mirror test (INVARIANT 36). This file records how the test is run, where
its opening book came from, and every SPRT result that decided a patch. Like
`docs/benchmarks.md`, it is the durable copy. fastchess's own output lives under `target/sprt/`
and is gitignored.

## Running one

```sh
# 1. Build the base: the commit the patch is measured against.
git worktree add ../voyager-base <base-commit>
cargo build --release --manifest-path ../voyager-base/Cargo.toml
# 2. Build the patch.
cargo build --release -p voyager
# 3. Test it.
cargo run --release --example sprt -- ../voyager-base/target/release/voyager target/release/voyager
cargo run --release --example sprt -- --bounds nonreg BASE NEW   # a patch that only must not lose
```

`examples/sprt.rs` drives `fastchess` with D-41's settings fixed, so a test can't run with the
wrong ones. `--dry-run` prints the exact fastchess command. Each test runs in
`target/sprt/<seed>/`, which holds fastchess's `config.json` (its resume state) and
`games.pgn`. The exit status is 0 for a pass (H1 accepted), 1 for a fail (H0), an
inconclusive run or a fastchess error, and 2 for a usage error.

## Running one on AWS

A test can run for hours, so it normally runs on a rented Spot instance rather than this machine:
`tools/sprt-aws/` (D-41's amendment). The instance runs this same driver, with D-41's settings
fixed in it. It resumes from fastchess's saved state (`sprt --resume`) after an interruption,
and costs about $1–3 for a typical test, about $5 for one that runs to the 40,000-game cap. The instance types are limited to one CPU family so a resume
never changes the per-core speed.

```sh
tools/sprt-aws/sprt-aws stage --run NAME --base BASE_COMMIT --bounds nonreg   # new = working tree
tools/sprt-aws/sprt-aws launch --run NAME
tools/sprt-aws/sprt-aws status --run NAME --watch 600
tools/sprt-aws/sprt-aws pull --run NAME                                    # prints the Results row
```

`tools/sprt-aws/README.md` has the setup, the S3 layout and what to do when a run fails.

## The settings (CONSTANTS, D-41)

| Setting | Value |
| --- | --- |
| Tool | fastchess alpha 1.8.3 (`20261125-07fc150`): `/usr/local/bin/fastchess` locally; on AWS a static release build of the same commit (`sprt-aws build-fastchess`) |
| Time control | 8 s + 0.08 s; 1 thread and 16 MiB hash per engine |
| Bounds | gain `[0, 10]`, non-regression `[-10, 0]`, **logistic** Elo |
| Error rates | α = β = 0.05 (LLR bounds ±2.94) |
| Openings | `8moves_v3.pgn`, random order (`-srand` seed printed per test), each opening played twice with colours reversed |
| Adjudication | draw after move 40 once 8 consecutive moves score within 10 cp; resign once 3 consecutive moves score ≥ 600 cp for both engines |
| Concurrency | about one game per physical core: half the hardware threads by default locally (6 on this machine); on AWS's c8a (no SMT) the core count minus 2, e.g. 62 on a c8a.16xlarge |
| Hardware | where the test ran: local, or a c8a (AMD Zen 5) Spot instance via `tools/sprt-aws/`. Both engines always share it. The Results table records it |
| Cap | 20,000 pairs (40,000 games); hitting it is reported as inconclusive |

**The Elo model was settled on 2026-11-27.** CONSTANTS gave the bounds without a unit, and
fastchess defaults to normalized Elo. Read in nElo, `[0, 10]` would detect only very large
changes; Fishtest's bounds are about `[0, 2]` nElo. The bounds mean plain (logistic) Elo, the
reading CONSTANTS appears to intend and the right coarseness for an engine whose early patches
gain a lot.

## The opening book

D-32: the engine never has a book. The harness supplies a balanced one.

| | |
| --- | --- |
| File | `8moves_v3.pgn`, 34,700 openings of 8 moves each |
| Source | `https://github.com/official-stockfish/books/raw/master/8moves_v3.pgn.zip`, downloaded 2026-11-27 |
| SHA-256 (zip) | `7e1e9dd118b4bb97d8a8b5b8a790c86e21f8509d59a27d2883767d94477be02e` |
| SHA-256 (pgn) | `5835239f88cc2c7511b177c32392a69f3ede21819cf0616f80a7f907cd21d17e` |
| Location | `~/chess/books/8moves_v3.pgn`, found as `../books/8moves_v3.pgn` from the repo root, or via `$VOYAGER_SPRT_BOOK` |

It is harness data, never committed and never shipped, so D-4's rule against shipping another
project's book isn't engaged. If the file is ever replaced, check its hash against this table.
A different book makes results incomparable across the change.

## Smoke tests, 2026-11-27

The engine plays the first legal move (the root search is S4.5), so these test the harness, not
strength. Both sides are the same release binary.

| Test | Result |
| --- | --- |
| `--rounds 4` | 8 games, LLR −0.11, **inconclusive**, exit 1 |
| `--bounds gain --rounds 200` | **H0 accepted** after 204 games, LLR −2.97, exit 1 |
| `--bounds nonreg --rounds 200` | **H1 accepted** after 204 games, LLR +2.97, exit 0 |

Every pair split 1–1 (pentanomial `[0, 0, 102, 0, 0]`). Two identical deterministic engines play
the same game from each side of an opening, so each colour wins it once. Games end in about a
second, by adjudication on the stub's static-eval scores.

## Results

None yet. The first entry is S6.0's unpruned baseline (D-22).

| Date | Patch | Base | Bounds | Games | Elo ± | LLR | Verdict | Hardware |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |

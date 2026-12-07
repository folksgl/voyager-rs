# Developing Voyager

How the engine is laid out, built, tested and released. The [README](../README.md) introduces it.

## Layout

The engine is **one crate**. Board state, move generation, evaluation and search are a
single optimization domain: they inline into each other without relying on link-time
optimization, and `Position`'s representation invariants stay private to `board` rather
than being forced public by a crate boundary. See
[D-5](decisions/D-05-module-boundaries-crate-layout.md). Its only `unsafe` code sits apart, in
the leaf package `crates/voyager-sys` (INVARIANT 1).

| Module     | Path            | Role                                                                                                                                                                                                                                   |
| ---------- | --------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `board`    | `src/board/`    | Vocabulary types (`Color`, `Piece`, `Square`, …), `Bitboard(u64)`, `CastlingRights`, Zobrist keys, direction shifts, and the `Position` board state. Construction and mutation are `pub(crate)`; the public API is the read accessors. |
| `movegen`  | `src/movegen/`  | `Move`/`MoveList`, leaper and ray-walk attacks, magic bitboards, make/unmake with the `Undo` token, the bulk pseudo-legal generator and its two halves (tactical moves, quiet moves), the evasion generator for in-check nodes, `CheckInfo` and the lazy `is_legal` filter, and perft (bulk, full and checked modes, divide, breakdowns, the standard suite). `is_pseudo_legal` for untrusted (transposition-table) moves. The ordering primitives: `see` (D-20's swap-list exchange evaluator, x-rays included, pins ignored), `mvv_lva`, `tactical_key` and `captured_kind`; `search` combines them into D-21's order. Outside check the search generates in D-14's two stages: the tactical moves first, the quiet moves when its picker reaches them. |
| `eval`     | `src/eval/`     | Score sentinels and the clamp, the embedded net `k1m-80` (arch 2: eight king buckets) (`net/`, with provenance and test vectors), move-to-feature changes, the two-perspective `Accumulators` and the `RefreshCache` for king-bucket refreshes, and `evaluate`. Inference is the net project's `voyager-nnue` crate (D-25); the per-ply accumulator stack lives in search's `ThreadData`. |
| `search`   | `src/search/`   | The iterative-deepening shell, D-31's soft/hard `TimeManager`, the stop/ponder `Signals`, heap `ThreadData` with the triangular PV table, the per-ply move lists and the accumulator stack, D-24's Lazy SMP (`search_threads` over a `ThreadSet`: the main thread keeps time and reports, helpers share only the table and their node counts), D-33's KPK bitbase (`kpk`: a drawn king-and-pawn ending below the root is a draw without a search; `kpk.bin` is `examples/kpk_gen.rs`'s output) and its Syzygy probing (`syzygy`, through `pyrrhic-rs`: WDL in the search, DTZ at the root), `draw_score`, and D-19's transposition table (lockless XOR verification in safe Rust, the bound derived at its one store site, table moves handed out only through `is_pseudo_legal`, its buckets on `voyager-sys`'s huge-page memory and prefetched as each move is made). The search core: fail-soft PVS with aspiration windows at the root, mate and stalemate through `draw_score`, the fifty-move draw, repetition (D-23's one key stack over the game and the search path: twofold inside the search, threefold with the game, checked before the table probe) and insufficient material, every draw through `draw_score`, and the NNUE accumulator stack advanced beside make/unmake. The `stats` build's write-only counters (`stats`, D-39). D-21's move ordering: the table move, SEE-partitioned captures, two killers per ply and gravity-bounded butterfly history, all in `ThreadData`. |
| `notation` | `src/notation/` | FEN/EPD parsing and serialization. A leaf over `board`; moves are `movegen`'s.                                                                                                                                                         |
| `uci`      | `src/uci/`      | UCI protocol codec covering all of `docs/uci.md` in both directions: `Command` and `Response` each parse and render, and `resolve` (D-38's move-token resolution by generation). No I/O, no state. |
| `control`  | `src/control/`  | Game control: the `Game` (root, moves, repetition keys), the D-36 `Options`, and the `Engine`, which owns the search thread's lifecycle (`go`/`stop`/`ponderhit`/`quit`, one `bestmove` per `go`). Commands arrive on a channel and responses leave on one; `Engine::run` is the control loop. |
| `bench`    | `src/bench.rs`  | D-39's committed `bench` position set: 50 real-game FENs, chosen once by a recorded stride rule over the position corpus and pinned, and `run`, which searches them to the fixed depth for `voyager bench`. |
| `genfens`  | `src/genfens.rs` | OpenBench's data-generation hook: seeded random openings (8 or 9 random plies, kept when a depth-8 search scores them within 400 cp) for `voyager "genfens N seed S book None"`, which DATAGEN workloads run. |
| —          | `src/main.rs`   | The `voyager` binary: `voyager bench` prints the signature and exits, `voyager "genfens …"` prints openings and exits; otherwise a stdin reader thread parses lines into commands for `control::Engine::run`, and a writer thread is stdout's only owner. **The only I/O in the workspace.**                                                                                                         |

Modules layer one way, and the binary target sits on top of all of them:

```
board <- movegen <- eval <- search <- control
notation, uci      (codecs; uci::resolve reads movegen, per D-38)
main.rs -> control
```

Separate **packages** exist only for tools carrying dependencies the engine must not link (there
are none), and for `crates/voyager-sys`: the leaf that holds the workspace's only `unsafe` code, the
transposition table's cache prefetch and huge-page memory (INVARIANT 1, D-2). Developer tools are examples in `crates/voyager/examples/` (perft, the magic
searcher, timing, the SPRT driver, the KPK generator), and D-29's SPSA runs on OpenBench (D-5).
Scripts that link nothing live in `tools/`: `release/` (packaging, licence notices and the
profile-guided build), `speed/` (the speedup A/B) and `openbench-aws/` (the SPRT fleet).

The design is recorded as 45 settled decisions in `docs/decisions/` (`INDEX.md` lists them;
`INVARIANTS.md` and `CONSTANTS.md` hold the binding rules and numbers). `CHANGELOG.md` says what
each release contains.

## Features

| Feature | Default | What it does                                                               |
| ------- | ------- | -------------------------------------------------------------------------- |
| `pext`  | off     | BMI2 `PEXT` sliding attacks. Never the default (D-2, D-7).                 |
| `tune`  | off     | The SPSA search-parameter registry, compiled out of releases (D-29, D-36). |
| `stats` | off     | Search statistics, which `bench` prints to stderr. Write-only: the same `bench` count, compiled out of releases (D-39, INVARIANT 40). |

## Building

```sh
cargo build --workspace
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --check
```

The net project's inference crate (D-25) is a git dependency on the
[nnue](https://github.com/folksgl/nnue) repo, pinned to one commit in `Cargo.toml`. To build against a local checkout of `nnue` while working
on both, see the comment beside the dependency.

The CPU baseline is `x86-64-v3` (D-2), set in `.cargo/config.toml`. The AVX-512 build sets
`RUSTFLAGS`, which replaces it:

```sh
cargo build --release -p voyager --bin voyager       # x86-64-v3, in target/release/
RUSTFLAGS="-C target-cpu=x86-64-v4" cargo build --release -p voyager --bin voyager \
    --target x86_64-unknown-linux-gnu                # x86-64-v4, in target/<triple>/release/
```

Keep the explicit `--target` for v4. Without it, `RUSTFLAGS` also compiles build scripts and
proc-macros for v4, and on a CPU without AVX-512 the compiler crashes loading them.

The binaries OpenBench tests and the releases ship are profile-guided (D-2). `make` builds one:
`tools/release/pgo.py` builds the engine instrumented, runs its `bench`, and builds it again from
that profile. The profile makes it faster and never changes the node count. It needs rustup's
`llvm-tools` component, which the script adds if it's missing.

```sh
make                                                 # x86-64-v3, profile-guided, ./voyager
RUSTFLAGS="-C target-cpu=x86-64-v4" python3 tools/release/pgo.py --out voyager-v4
```

## Running

```sh
cargo run -p voyager
uci
isready
quit
```

## Endgame tablebases

Voyager probes Syzygy tables when `SyzygyPath` names them (D-33). It takes a list of
directories separated by `:` (`;` on Windows), e.g. `setoption name SyzygyPath value
/data/syzygy/345`, and answers with an `info string` naming the largest piece count it found.
Inside the search, WDL scores the positions the tables cover. At a covered root, the move comes
straight from DTZ. With the option empty, the default, nothing is read from disk and the search
is unchanged; `bench` never sets it.
`pyrrhic-rs` splits on `:` on every platform, so a Windows directory can't carry a drive letter:
write `\syzygy` for a folder on the engine's drive, or a path relative to its working directory.

The tests that need tables read them from `VOYAGER_SYZYGY` and skip themselves without it:

```sh
VOYAGER_SYZYGY=$(realpath ../syzygy) cargo test -p voyager --lib -- syzygy tablebase   # absolute: tests run in crates/voyager
```

## Perft

`go perft <depth>` (D-35's one protocol extension) prints divide and a total, and stops on
`stop` or `quit` — so a script that pipes `go perft 5` followed by `quit` (or closes stdin)
stops the count at once. For scripted counts use the command-line tool, which is checked
against `movegen::STANDARD_SUITE`, whose counts come from three independent sources (D-40):

```sh
cargo run --release --example perft -- --depth 5                       # startpos
cargo run --release --example perft -- --fen "<fen>" --depth 4 --divide
cargo run --release --example perft -- --suite --max-depth 5           # every count must match
cargo run --release --example perft -- --suite --max-depth 5 --stats   # captures, checks, mates…
cargo run --profile perft --example perft -- --suite --mode checked --backend raywalk
```

The last is D-40's authoritative run: optimized with debug assertions on (`[profile.perft]`),
no magic table, and the lazy legality filter compared with making every move. The depth-5
suite also runs as `cargo test --release -p voyager -- --ignored standard_suite`.

Legality is also checked against an independent implementation. `tests/position_corpus.rs` compares
Voyager's legal moves with python-chess's on every row of the position corpus (D-40, D-43). On the
same rows it also checks:
- evasions against full generation, as sets, on the in-check rows;
- `is_pseudo_legal` against `generate`, every 100th row over all 65,536 move encodings.

The committed 10,000-row sample runs in every `cargo test`. The full 200,000 rows are built by
`../training/position_corpus` and checked with
`VOYAGER_POSITION_CORPUS=$(realpath ../training/data/position_corpus/positions.tsv) cargo test --release -p voyager --test position_corpus -- --ignored`.
The path must be absolute: integration tests run from `crates/voyager`, so a path relative to the
repo root isn't found.

## Continuous integration

GitHub Actions runs D-40's two perft tiers, D-42's smoke suites and D-45's releases:

| Tier | Workflow | What runs |
| ---- | -------- | --------- |
| Per push and pull request that changes code | `ci.yml` | fmt; the invariant greps; the decision-record and licence checks; clippy; `cargo test` (T0, and both differentials over the committed corpus sample); the depth-5 suite and the D1–D5 random-game fuzz under `--profile perft`; a release build; D-42's smoke suites |
| Nightly, 08:00 UTC, or by hand | `nightly.yml` | the suite to depth 6; both differentials over the full corpus; the authoritative run (checked, ray walk, debug assertions, depths 1–5) |
| A pushed `v*` tag, or by hand (dry run) | `release.yml` | the release binaries and source tarball, each checked against the tag's `Bench:` line (`docs/releasing.md`) |

A scheduled nightly is skipped when `main` hasn't moved since the last green one. Start one by
hand with `gh workflow run nightly.yml`.

**Every external action is pinned to a full commit SHA**, with its version in a comment at the end
of the line, `uses: actions/checkout@<40-hex sha> # v7.0.1`: the repository's Actions settings
refuse to run a tag or a branch. To move one to a new release, resolve its tag with
`gh api repos/OWNER/ACTION/commits/TAG --jq .sha` and update the comment with it.
`dtolnay/rust-toolchain` has no releases, only a `v1` tag beside its toolchain branches, so it is
pinned at `v1` and given `toolchain: stable`. Local actions (`./voyager-rs/.github/actions/…`)
need no pin.

**CI reaches the private `nnue` repo through a read-only deploy key.** Its public half is on
`folksgl/nnue` (Settings → Deploy keys, "voyager-rs CI"), its private half is this repository's
`NNUE_DEPLOY_KEY` secret, and `.github/actions/setup` points git at it. Every caller passes the
secret as `nnue-ssh-key`. A pull request from a fork gets no secrets, so it can't build. When
`nnue` goes public, delete the key and the secret and take the step out.

**The full corpus** is the release asset `positions.tsv.gz`, pinned by `CORPUS_TAG` and
`CORPUS_SHA256` in `nightly.yml`. To refresh it after rebuilding with `../training/position_corpus`:

```sh
gzip -n -9 -c ../training/data/position_corpus/positions.tsv > positions.tsv.gz   # -n: reproducible
sha256sum positions.tsv.gz
gh release create corpus-<date> positions.tsv.gz --title "Position corpus <date>" --notes "<rows, seed>"
```

Then set `CORPUS_TAG` and `CORPUS_SHA256` in `nightly.yml` to match, and commit.

## Smoke suites

D-42: Win at Chess (300 positions) and the five null-move (zugzwang) test positions run in
CI on every push. `tests/smoke_suites.rs` searches each position for a fixed node count from
a cleared table. At least `WAC_FLOOR` of the WAC positions must be solved, and every
null-move position. The floor is a regression gate. **No suite result overrides an SPRT**,
and nothing gets tuned toward these positions. The module doc records how the floor and the
budgets were measured.

```sh
cargo test --release -p voyager --test smoke_suites -- --ignored --nocapture   # ~45 s
```

The positions come from the Chess Programming Wiki (CC BY-SA 3.0). Their attribution is in the
header of each file in `crates/voyager/tests/data/*.epd`.

## Strength calibration

D-46's levels (`UCI_LimitStrength`, `UCI_Elo`) are fitted to Lichess Rapid games
(`docs/strength.md`, tools in `tools/strength/`). `tests/strength_calibration.rs` checks that
each level still loses what it was fitted to lose, on 380 held-out positions. It runs at each
release, not in CI: a functional search patch is expected to move it a little, and a refit belongs
to a release.

```sh
cargo test --release -p voyager --test strength_calibration -- --ignored --nocapture   # ~15 s
```

## Strength testing (SPRT)

D-41: no functional patch merges without a passing SPRT: 8 s + 0.08 s, the harness-supplied
`8moves_v3.pgn` book, normalized-Elo bounds `[0, 10]` for a gain or `[-10, 0]` for a
non-regression (since 2026-11-29), adjudication on. Tests run on Voyager's self-hosted OpenBench
on AWS Spot, where six c8a workers (192–288 vCPUs) finish a typical SPRT in minutes: push the branch, then
`tools/openbench-aws/ob test --dev BRANCH --preset default|nonreg`, and `ob tune` for SPSA. See
`tools/openbench-aws/README.md`; the settings and every result are in `docs/sprt.md`.

`examples/sprt.rs` drives `fastchess` locally with the same settings, for checking the harness
only: a real SPRT never runs on a development machine.

## Bench

`voyager bench` is D-39's functional signature: the 50 positions in `src/bench.rs`, searched
to `bench::DEPTH` (12) single-threaded, in a 16 MiB table cleared before each one. It prints one
line per position, then `Total time (ms)`, `Nodes searched` and `Nodes/second`, and exits.
A speedup must leave `Nodes searched` unchanged. A functional commit states the new count as
`Bench: <N>` in its message.

```sh
cargo build --release && target/release/voyager bench
```

## Timing

D-44's protocol: median wall-clock over repeated runs, with the node count checked first. Any
command that prints `Nodes searched: <N>` works; `voyager bench` is the one D-44 means. The
rules and the signature history are in `docs/benchmarks.md`.

```sh
cargo build --release --example timing
target/release/examples/timing "target/release/voyager bench"
target/release/examples/timing "BASE COMMAND" "NEW COMMAND"   # A/B: same nodes, lower median?
tools/speed/ab.sh BASE_BINARY NEW_BINARY 9                      # the same, fresh copies + perf stat
```

A speedup is claimed through `tools/speed/ab.sh`. It runs every timed run from a fresh copy of
its binary, because where the page cache placed one file moved `bench` by up to 30% against an
identical copy. It then prints `perf stat`'s instructions, which are deterministic, beside the
medians. Each accepted speedup is a row in `docs/benchmarks.md`'s Speedups table.

## References

Protocol and notation specifications live in `docs/`: [FEN](fen.md) and
[UCI](uci.md).

## Releases

A pushed `vX.Y.Z` tag builds a draft GitHub Release through `.github/workflows/release.yml`
(D-45). It contains:
- profile-guided Linux and Windows binaries for `x86-64-v3` and `x86-64-v4`, each bench-checked
  against the tag's `Bench:` line wherever the runner can run it;
- a vendored source tarball that builds offline;
- third-party notices and `SHA256SUMS`.

`docs/releasing.md` covers when to cut one and the steps, and `CHANGELOG.md` lists what each
release changed.

## License

MIT OR Apache-2.0, at your option (`LICENSE-MIT`, `LICENSE-APACHE`). Releases carry
`THIRD-PARTY-NOTICES.txt` for the dependencies the binary contains (`tools/release/notices.py`).

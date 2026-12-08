# Voyager

[![Release](https://img.shields.io/github/v/release/folksgl/voyager-rs)](https://github.com/folksgl/voyager-rs/releases/latest)
[![CI](https://github.com/folksgl/voyager-rs/actions/workflows/ci.yml/badge.svg)](https://github.com/folksgl/voyager-rs/actions/workflows/ci.yml)
[![Licence](https://img.shields.io/badge/licence-MIT%20or%20Apache--2.0-blue)](#licence)

Voyager is a chess engine written in Rust. It speaks UCI, so it works in any chess GUI
that supports UCI engines, such as Cute Chess or En Croissant. You can also play it in your
browser at [voyager-chess.com](https://voyager-chess.com).

- **Strength:** about **3560** on CCRL Blitz and **3480** on CCRL 40/15 ([details](#strength)).
- **Evaluation:** its own neural network (NNUE), trained on 520 million positions and embedded
  in the binary.
- **Search:** alpha-beta with Lazy SMP, so it uses as many threads as you give it.
- **Endgames:** Syzygy tablebases, if you point it at them.
- **Human levels:** it can play like a Lichess Rapid player rated 800 to 2347.

## Download

Get the latest version from the [releases page](https://github.com/folksgl/voyager-rs/releases).
Voyager runs on 64-bit Intel and AMD CPUs:

| Your CPU | Choose |
| --- | --- |
| Intel Haswell (2013), AMD Excavator (2015) or newer | `x86-64-v3` |
| Has AVX-512 (recent AMD Zen 4/5, Intel server chips) | `x86-64-v4`, which is faster |

In your chess GUI, add the `voyager` program as a new UCI engine.

## Strength

Voyager isn't on a rating list yet. These are estimates from 8,004 games against engines the
lists already rate, played under the lists' conditions with one thread
([how they were measured](docs/gauntlet.md)):

| List | Voyager | 1.0.0 |
| --- | --- | --- |
| CCRL Blitz | 3560 ± 11 | 3304 |
| CCRL 40/15 | 3483 ± 11 | 3266 |

3560 would place it about 58th of the 635 engines on CCRL Blitz's best-versions list.

## Build from source

You need [Rust](https://rustup.rs) 1.99 or newer and git.

```sh
git clone https://github.com/folksgl/voyager-rs
cd voyager-rs
cargo build --release
target/release/voyager
```

`make` builds a faster, profile-guided binary as `./voyager`. The
[developer guide](docs/development.md) covers the AVX-512 build.

## Options

| Option | Default | What it does |
| --- | --- | --- |
| `Hash` | 16 | Memory for the transposition table, in MiB |
| `Threads` | 1 | CPU threads to search with |
| `Move Overhead` | 10 | Milliseconds to keep in reserve each move for delays outside the engine |
| `Ponder` | off | Lets the GUI have Voyager think on the opponent's time |
| `SyzygyPath` | empty | Folders holding Syzygy tablebases |
| `UCI_LimitStrength` | off | Plays weaker, at `UCI_Elo` |
| `UCI_Elo` | 1500 | The Lichess Rapid rating to play at, 800 to 2347 ([how it's calibrated](docs/strength.md)) |

## How it's developed

**Every change is measured.** A change that affects play merges only after it passes an SPRT, a
sequential test that keeps playing games until the statistics show whether the change gains Elo,
or at least doesn't lose any. The tests run on a self-hosted
[OpenBench](https://github.com/AndyGrant/OpenBench) server on AWS. Its workers are Spot instances
that exist only while a test is running. The fleet grows to 288 cores when a test is queued and
goes back to zero when it's done, so a typical test finishes in about 40 minutes and the setup
costs about $2 a month when idle. It's defined in Terraform, with spend caps that the server
enforces ([tools/openbench-aws](tools/openbench-aws/README.md)). Every result is in
[docs/sprt.md](docs/sprt.md).

**Move generation is checked against independent sources.** Perft counts come from three
separate sources, and Voyager's legal moves are compared with python-chess's on 200,000 real and
random positions. CI runs the short checks on every push, and a nightly job runs the full ones.

**Releases are reproducible and checked.** Pushing a version tag builds profile-guided Linux and
Windows binaries for two CPU levels. Each binary's `bench` node count has to match the one
committed with the tag before the release is drafted. CI fails on a dependency whose licence
isn't on the allowlist, and every GitHub Action is pinned to a full commit SHA.

**The code has firm rules, and CI checks them.**

- The only `unsafe` code is in one small leaf crate (`crates/voyager-sys`).
- Only `main.rs` does I/O.
- Modules depend on each other in one direction.
- Errors are typed.

The design is written down as [46 decision records](docs/decisions/INDEX.md). Each one says what
was chosen, what lost and why.

**It's built with AI agents.** Voyager is developed with Claude Code. The repository carries the
setup that makes that work, in `.claude/`:

- rules for each module that load when an agent opens its files;
- hooks that run fmt, clippy and the tests before an agent can finish;
- a chess-reviewer agent.

The agents' work goes through the same CI and SPRT gates as any other change.

## Learn more

- [Developer guide](docs/development.md): code layout, testing, benchmarks and CI.
- [Design decisions](docs/decisions/INDEX.md): 46 records of what was chosen, and why.
- [Test results](docs/sprt.md): every strength test behind a change.
- [Changelog](CHANGELOG.md).
- [nnue](https://github.com/folksgl/nnue): the network's training code and inference crate.

## Credits

- The network was trained on games from the [Lichess Elite Database](https://database.nikonoel.fr)
  (CC0), scored by [Stockfish](https://stockfishchess.org), and on training data from the
  [Leela Chess Zero](https://lczero.org) project. Leela's data is available under the
  [Open Database License](https://opendatacommons.org/licenses/odbl/1-0/).
- Tablebase probing uses [pyrrhic-rs](https://crates.io/crates/pyrrhic-rs).
- Much of the design draws on the [Chess Programming Wiki](https://www.chessprogramming.org).

Voyager contains no Stockfish or Leela code, and no network from either.

## Licence

MIT or Apache-2.0, at your option ([MIT](LICENSE-MIT), [Apache-2.0](LICENSE-APACHE)).

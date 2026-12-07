# Voyager

Voyager is a chess engine written in Rust. It speaks UCI, so it works in any chess GUI
that supports UCI engines, such as Cute Chess or En Croissant.

- **Strength:** about **3560** on CCRL Blitz and **3480** on CCRL 40/15. These are estimates from
  8,004 games against engines the lists already rate, with one thread
  ([how they were measured](docs/gauntlet.md)). Voyager isn't on a rating list yet.
- **Evaluation:** its own neural network (NNUE), embedded in the binary.
- **Search:** alpha-beta with Lazy SMP, so it uses as many threads as you give it.
- **Endgames:** Syzygy tablebases, if you point it at them.

## Download

Get the latest version from the [releases page](https://github.com/folksgl/voyager-rs/releases).
Voyager runs on 64-bit Intel and AMD CPUs:

| Your CPU | Choose |
| --- | --- |
| Intel Haswell (2013), AMD Excavator (2015) or newer | `x86-64-v3` |
| Has AVX-512 (recent AMD Zen 4/5, Intel server chips) | `x86-64-v4`, which is faster |

In your chess GUI, add the `voyager` program as a new UCI engine.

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
| `UCI_Elo` | 1500 | The Lichess Rapid rating to play at, 853 to 2629 ([how it's calibrated](docs/strength.md)) |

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

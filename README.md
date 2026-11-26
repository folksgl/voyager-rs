# Voyager

A UCI chess engine in Rust.

## Layout

The engine is **one crate**. Board state, move generation, evaluation and search are a
single optimization domain: they inline into each other without relying on link-time
optimization, and `Position`'s representation invariants stay private to `board` rather
than being forced public by a crate boundary. See
[D-5](docs/decisions/D-05-module-boundaries-crate-layout.md).

| Module     | Path            | Role                                                                                                                                                                                                                                   |
| ---------- | --------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `board`    | `src/board/`    | Vocabulary types (`Color`, `Piece`, `Square`, …), `Bitboard(u64)`, `CastlingRights`, Zobrist keys, direction shifts, and the `Position` board state. Construction and mutation are `pub(crate)`; the public API is the read accessors. |
| `movegen`  | `src/movegen/`  | `Move`/`MoveList`, leaper and ray-walk attacks, magic bitboards, make/unmake with the `Undo` token, and the perft/divide recursion. _Stubs:_ `generate` and `is_legal` (S1.8), `is_pseudo_legal` (S4.1). _Not written yet:_ evasions, the picker. |
| `eval`     | `src/eval/`     | Score sentinels and the clamp, the embedded net `v1a-40` (`net/`, with provenance and test vectors), move-to-feature changes and the two-perspective `Accumulators`, and `evaluate`. Inference is the net project's `voyager-nnue` crate (D-25). _Not yet:_ the per-ply stack in `ThreadData`. |
| `search`   | `src/search/`   | The iterative-deepening shell, D-31's soft/hard `TimeManager`, the stop/ponder `Signals`, heap `ThreadData` with the triangular PV table, and `draw_score`. _Stubs:_ the root search (S4.5) and the transposition table (S4.4). |
| `notation` | `src/notation/` | FEN/EPD parsing and serialization. A leaf over `board`; moves are `movegen`'s.                                                                                                                                                         |
| `uci`      | `src/uci/`      | UCI protocol codec covering all of `docs/uci.md` in both directions: `Command` and `Response` each parse and render, and `resolve` (D-38's move-token resolution by generation). No I/O, no state. |
| `control`  | `src/control/`  | Game control: the `Game` (root, moves, repetition keys), the D-36 `Options`, and the `Engine`, which owns the search thread's lifecycle (`go`/`stop`/`ponderhit`/`quit`, one `bestmove` per `go`). Commands arrive on a channel and responses leave on one; `Engine::run` is the control loop. |
| —          | `src/main.rs`   | The `voyager` binary: a stdin reader thread parses lines into commands for `control::Engine::run`, and a writer thread is stdout's only owner. **The only I/O in the workspace.**                                                                                                         |

Modules layer one way, and the binary target sits on top of all of them:

```
board <- movegen <- eval <- search <- control
notation, uci      (codecs; uci::resolve reads movegen, per D-38)
main.rs -> control
```

Every placeholder is marked in the source with the item that replaces it. `grep -rn 'STUB(S'
crates/voyager/src` lists them, and BUILD_STATUS.md has the same list as a table.

Separate **packages** exist only for tools carrying dependencies the engine must not link:
`crates/voyager-perft` (D-40's SQLite differential harness) and `crates/voyager-tuner`
(D-29's SPSA driver). Neither exists yet. The in-engine `perft` command is not
one of them — it lives in `crates/voyager`.

## Features

| Feature | Default | What it does                                                               |
| ------- | ------- | -------------------------------------------------------------------------- |
| `pext`  | off     | BMI2 `PEXT` sliding attacks. Never the default (D-2, D-7).                 |
| `tune`  | off     | The SPSA search-parameter registry, compiled out of releases (D-29, D-36). |

## Building

```sh
cargo build --workspace
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --check
```

## Running

```sh
cargo run -p voyager
uci
isready
quit
```

## References

Protocol and notation specifications live in `docs/`: [FEN](docs/fen.md) and
[UCI](docs/uci.md).

## License

MIT OR Apache-2.0.

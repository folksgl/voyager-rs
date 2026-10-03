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
| `movegen`  | `src/movegen/`  | `Move`/`MoveList`, leaper and ray-walk attacks, magic bitboards, make/unmake with the `Undo` token. _Not written yet:_ bulk generation, legality, evasions, perft, the picker.                                                         |
| `eval`     | `src/eval/`     | _Not written yet._ `Score`, phase, the hand-crafted evaluation.                                                                                                                                                                        |
| `search`   | `src/search/`   | _Not written yet._ Alpha-beta, transposition table, ordering, time.                                                                                                                                                                    |
| `notation` | `src/notation/` | FEN/EPD parsing and serialization. A leaf over `board`; moves are `movegen`'s.                                                                                                                                                         |
| `uci`      | `src/uci/`      | UCI protocol codec — no I/O, no search.                                                                                                                                                                                                |
| —          | `src/main.rs`   | The `voyager` binary: the stdin/stdout UCI loop. **The only I/O in the workspace.**                                                                                                                                                    |

Modules layer one way, and the binary target sits on top of all of them:

```
board <- movegen <- eval <- search
notation, uci      (leaf codecs over board)
main.rs -> everything
```

Separate **packages** exist only for tools carrying dependencies the engine must not link:
`crates/voyager-perft` (D-40's SQLite differential harness) and `crates/voyager-tuner`
(D-29's Texel and SPSA drivers). Neither exists yet. The in-engine `perft` command is not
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

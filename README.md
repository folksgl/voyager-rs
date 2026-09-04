# Voyager

A UCI chess engine in Rust, built as a set of small, composable libraries.

## Crate map

| Crate | Path | Role |
| --- | --- | --- |
| `voyager-core` | `crates/core` | Vocabulary types (`Color`, `Piece`, `Square`, …). No dependencies. |
| `voyager-bitboard` | `crates/bitboard` | `Bitboard(u64)` set operations, and the `Position` board state every other crate parses into and reasons about. |
| `voyager-fen` | `crates/fen` | FEN/EPD parsing and serialization, into and out of `Position`. |
| `voyager-uci` | `crates/uci` | UCI protocol codec — no I/O, no search. |
| `voyager` | `crates/engine` | The `voyager` binary: stdin/stdout UCI loop and search. |

Dependencies flow one way and nothing depends on the binary:

```
core <- bitboard <- fen
  ^
  \--- uci
engine -> { core, bitboard, fen, uci }
```

Keeping `voyager-core` dependency-free is what makes that graph acyclic; new
crates should depend on `core` rather than on each other where possible.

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

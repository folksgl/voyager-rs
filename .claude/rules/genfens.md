---
paths:
  - "crates/voyager/src/genfens.rs"
---

# OpenBench's `genfens` mode (src/genfens.rs)

Settled in `docs/decisions/`: D-39 (a second command-line mode beside `bench`, amended
2026-12-01), D-35 (it is not a UCI command; the UCI surface is unchanged), D-29 (DATAGEN self-play
is a data source for the net project).

- The contract is OpenBench's `Client/genfens.py` at `8b53673`: the binary is run as
  `voyager "genfens N seed S book <None|path> [extra]" quit`, prints `N` lines of
  `info string genfens <FEN>` (six-field FENs: the client converts them to EPD), and exits. The
  client fails the workload if 15 s pass between lines, so keep each opening's search short.
- The output depends only on the seed: `generate` clears the table and `ThreadData` before every
  filter search, as `bench` does. Keep it that way; a nondeterministic opening book can't be
  reproduced from an OpenBench log.
- Only `book None`. Reading a book would put file I/O outside `main.rs` (INVARIANT 3).
- Changing the plies, depth or score bound changes the data, not `bench`: it is not a
  functional change to play, but record it in the dataset manifest of any data made with it.
- The module sits at the top of the layering like `bench`: it drives `search` on a worker with
  `search::SEARCH_STACK`, does no I/O, and nothing in the library depends on it.

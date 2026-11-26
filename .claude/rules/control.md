---
paths:
  - "crates/voyager/src/control/**/*.rs"
---

# control (src/control/)

Game control: the top library layer, driven only by `src/main.rs`. It owns:
- the `Game` (root, resolved moves, repetition keys)
- the D-36 `Options`
- the transposition table `Arc`, the stop/ponder `Signals`, and the search thread's
  `ThreadData`
- the search thread itself

Binding here (full list in `docs/decisions/INVARIANTS.md`):

- **No I/O.** Every line goes through the `Sink` that `main.rs` supplies. Both the reader thread
  and the search thread call it, so it must write each line whole (INVARIANT 3).
- **Exactly one `bestmove` per `go`** (INVARIANT 32). The search thread emits it on its way
  out. A new `go` (or `go perft`) arriving mid-search stops and joins the old search first,
  never ignores it. If the thread can't be spawned, `go` still answers `bestmove 0000`.
  `go perft` emits no `bestmove`.
- **`quit` cannot deadlock** (D-37). `stop`, `quit`, `ucinewgame` and `Drop` raise the stop
  flag and join. A search waiting under `infinite` or `ponder` returns on the flag.
- `isready` is answered at once, even mid-search.
- `ucinewgame` clears the transposition table and every per-thread learned table (INVARIANT 30).
  When history tables land, `ThreadData::clear` must clear them too.
- Search threads are spawned with an explicit `stack_size` (INVARIANT 21, 8 MiB per
  CONSTANTS).
- Move tokens are played only through `uci::resolve` (D-38). An unresolved token is reported as
  `info string` and the game stops before it.
- The search gets `Limits`, never `uci::Go`. `control` translates, picks the side to move's
  clock, and folds in `Move Overhead`.
- No shared mutable state beyond the TT and the `Signals` atomics (INVARIANT 19).

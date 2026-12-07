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

- **No I/O** (INVARIANT 3). Commands arrive as `Input`s on a channel from `main.rs`'s reader;
  `Engine::run` is the control loop, and a closed channel (EOF) counts as `quit`. Every line
  leaves as a typed `Response` on the `Sink`, an unbounded `mpsc::Sender` whose only receiver
  is `main.rs`'s writer thread. The control loop and the worker each hold a clone; nothing in
  the reader does, so the writer sees the channel close once control and the worker are gone.
- The control loop never blocks on a search except to stop it, so `stop`, `ponderhit` and
  `quit` act the moment they arrive. `go perft` also runs on the worker.
- **Exactly one `bestmove` per `go`** (INVARIANT 32). The search thread emits it on its way
  out. A new `go` (or `go perft`) arriving mid-search stops and joins the old search first,
  never ignores it. If the thread can't be spawned, `go` still answers `bestmove 0000`.
  `go perft` emits no `bestmove`.
- **`quit` cannot deadlock** (D-37). `stop`, `quit`, `ucinewgame` and `Drop` raise the stop
  flag and join. A search waiting under `infinite` or `ponder` returns on the flag.
- `isready` is answered at once, even mid-search.
- `ucinewgame` clears the transposition table and every per-thread learned table (INVARIANT 30):
  `ThreadData::clear` resets the history tables. A new learned table must be cleared there too.
- Search threads are spawned with an explicit `stack_size` (INVARIANT 21, 8 MiB per
  CONSTANTS).
- Move tokens are played only through `uci::resolve` (D-38). An unresolved token is reported as
  `info string` and the game stops before it.
- The search gets `Limits`, never `uci::Go`. `control` translates, picks the side to move's
  clock, and folds in `Move Overhead`.
- `UCI_LimitStrength`/`UCI_Elo` (D-46) fill `Limits::strength` with the game's seed, which
  advances at `ucinewgame`. A limited search gets `strength_tt`, a table of `strength::HASH_MB`
  made on first use, never the `Hash` table: the levels were fitted at that size.
- No shared mutable state beyond the TT and the `Signals` atomics (INVARIANT 19). The Syzygy
  tables are shared read-only data: control owns them as `Option<Arc<Syzygy>>`, and a
  `SyzygyPath` change stops the search and closes the old set before opening the new one (one
  open set per process, D-33).

---
paths:
  - "crates/voyager/src/bench.rs"
---

# The `bench` signature (src/bench.rs)

Settled in `docs/decisions/`: D-39 (bench is the functional signature, FENs committed as a
`const`), D-43 (the position corpus the rule ran over), D-44 (the timing protocol over the same
bench).

- `POSITIONS` is pinned. **Never re-run the selection rule to refresh it.** After a corpus
  rebuild the rule prints different FENs, and the list stays as it is. No test may compare the
  list against the corpus (D-39).
- Changing the list, `DEPTH` or `HASH_MB` moves the signature and needs a version bump
  (INVARIANT 35).
- A speedup must leave the `bench` node count byte-identical; a change that moves it is
  functional and needs an SPRT (INVARIANT 37).
- `run` clears the table and `ThreadData` before every position (the `ucinewgame` pair), so each
  position's count stands alone. Keep it that way: it is what lets a moved signature be bisected
  one position at a time.
- A bad FEN is an error, never a skip; a skip would move the signature silently.
- `voyager bench` (in `main.rs`, the only I/O) must print exactly one `Nodes searched: <N>`
  line. D-44's timing harness, `examples/timing.rs`, reads it.
- The module sits at the top of the layering: `run` drives `search` on a worker with
  `control::SEARCH_STACK`, and nothing in the library depends on it.

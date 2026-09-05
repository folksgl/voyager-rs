---
id: D-37
title: I/O and threading model for the protocol
group: G
group_name: Interface, I/O, and observability
hard_to_reverse: false
status: settled
decided: 2026-09-04
ratifies_existing_code: false
one_line: Dedicated stdin reader thread and an AtomicBool stop flag polled every 1024 nodes
depends_on:
- D-18
- D-24
- D-35
constrains:
- D-31
- D-24
- D-39
refs:
- UCI.md
- Thread.md
- Process.md
---

## Decision

A dedicated stdin reader thread, an `AtomicBool` stop flag polled every 1024 nodes, and the invariant
that **exactly one `bestmove` follows every `go`** (see INVARIANTS). `go ponder` converts to a normal
search on `ponderhit` with the clock started, without restarting. `quit` cannot deadlock against a
running search.

## Why

- Polling stdin from the search thread is awkward to do portably and gives poor `stop` latency — and
  `stop` latency is what decides whether the engine hangs a tournament.
- The reader thread is the shape D-24 already assumes: the stop flag is the only *control* state
  shared with the search, D-19's table is the only shared search data, and everything else lives in
  the per-thread `ThreadData`.
- The poll interval has a constraint that is easy to miss: polling every 1024 nodes may end a search
  *earlier*, but it must never change *what is searched* at a fixed depth, or D-39's `bench`
  signature stops being reproducible.
- Designing this before the search loop exists is the point: adding an abort path to a deeply
  recursive search afterwards means touching every return in it.

## Rejected

- **Search on the main thread, polling stdin periodically** — no threads at all, at the cost of
  portability and `stop` latency.
- **A blocking read with no abort flag** — simplest of all, and the engine never answers `stop`.

## Constrains

D-31's abort semantics, D-24's SMP structure, and whether the engine hangs a tournament.

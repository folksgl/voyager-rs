---
id: D-24
title: Parallel search model
group: D
group_name: Search architecture
hard_to_reverse: true
status: settled
decided: 2026-09-04
amended_by:
- D-25
ratifies_existing_code: false
one_line: v1 single-threaded, but all shared-state decisions made as though Lazy SMP were already here
depends_on:
- D-1
- D-9
- D-15
- D-18
- D-19
- D-21
- D-23
- D-25
- D-37
constrains:
- D-39
- D-37
- D-18
- D-27
- D-21
obligations:
- ThreadData layout
refs:
- Parallel_Search.md
- Lazy_SMP.md
- Shared_Hash_Table.md
- ABDADA.md
- Young_Brothers_Wait_Concept.md
- Thread.md
---

## Decision

**v1 is single-threaded**, but every shared-state decision is made now as though Lazy SMP were
already here:

- D-19's transposition table is the only *search data* shared between threads — an
  `Arc<Vec<Bucket>>` of `AtomicU64` words, safe by construction. D-37's `AtomicBool` stop flag is the
  one other piece of cross-thread state, and it is control rather than data.
- Everything mutable lives in a per-thread, heap-allocated `ThreadData`: the `Position` (D-9),
  D-23's repetition key stack, D-21's history tables and killers, D-18's triangular PV table, D-25's
  NNUE accumulator stack (one entry per ply; amended 2026-10-02 by D-25), and the node counter. D-9's undo records need no slot here — they are linear per-ply `Undo` tokens living
  in each thread's own recursion frames, which is what makes "its own `Position` **and** its own
  `StateInfo` stack" true by construction rather than by allocation.
- **No global mutable state anywhere**, and spawned search threads set `stack_size` explicitly (see
  INVARIANTS and CONSTANTS).

When Lazy SMP arrives it is spawning threads and adding a `Threads` UCI option. The scheme is Lazy
SMP: threads search the same root at varied depths and orderings, communicating only through the
shared table.

## Amendment

**Amended 2026-11-28: Lazy SMP ships (S7.1), and each helper publishes its node count.** `info
nodes`, `nps` and `go nodes` count every thread's nodes, as GUIs expect and as Stockfish does. The
main thread can't read another thread's `ThreadData`, so each helper also writes its count to its
own `AtomicU64` at every 1024-node poll. That makes these counters a third piece of shared state,
next to the table and the stop flag. They are control state, not search data:
- a thread writes only its own counter, with `Relaxed` stores;
- only the main thread reads them, for reporting and the node limit;
- nothing the search decides depends on them.

The shipped scheme (`search::smp`):
- The thread that runs `go` is the **main** thread. It alone keeps the clock, sends `info` and
  chooses `bestmove` (its own result: there is no voting).
- **Helpers** run the same iterative-deepening loop over their own `ThreadData`, with no clock
  and no node limit. Nothing varies their depths or move order on purpose: their timing and the
  shared table do that. Depth skipping and voting are left to later SPRTs.
- When the main thread finishes, it raises the stop flag, and every helper is joined before the
  `bestmove` goes out. A drop guard raises the flag even if the main thread panics, and a
  helper that panics is joined and dropped without losing the main thread's result.
- `Threads=1` takes the single-threaded path unchanged, so D-39's `bench` doesn't move.

## Why

- Single-threaded v1 is measurement, not conservatism: SPRT results (D-41) come faster per core from
  a deterministic engine, and a nondeterministic search is materially harder to debug during exactly
  the period when the search is most likely to be wrong.
- What is *not* deferrable is state ownership: retrofitting per-thread state into an engine built on
  globals means touching every search function, and it is the single most common reason engines stay
  single-threaded longer than their authors intended.
- Lazy SMP rather than YBWC is the right target: worse time-to-depth scaling, but competitive
  *strength* scaling past eight cores with no split points, no work stealing, and no synchronization
  beyond the table — Stockfish moved to it in 2016 for exactly this reason.
- The 8 MiB stack figure starts from D-15's arithmetic and adds margin deliberately; D-18's PV table
  stays off the stack precisely so this number does not have to grow further.
- Determinism has one more consequence (D-39): SMP search results are nondeterministic, so the
  `bench` signature is defined as single-threaded.

## Rejected

- **Lazy SMP from day one** — no retrofit at all, at the cost of nondeterministic results during the
  period when correctness is least established.
- **YBWC / ABDADA / DTS** — better speedup in principle, far more machinery, and D-1's target does
  not need it.
- **Globals now, per-thread state later** — simpler v1 code, and the retrofit this decision exists to
  prevent.

## Constrains

Everything about state ownership; D-39's `bench` determinism; D-37's threading model, whose stdin
reader and `AtomicBool` stop flag are already the shape this assumes.

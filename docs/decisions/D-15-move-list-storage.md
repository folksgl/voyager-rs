---
id: D-15
title: Move-list storage
group: C
group_name: Move generation and representation
hard_to_reverse: false
status: settled
decided: 2026-09-04
ratifies_existing_code: false
one_line: Fixed [Move; 256] plus parallel [i32; 256] per ply on the stack; no allocation in search
depends_on:
- D-9
- D-12
- D-13
constrains:
- D-24
- D-14
refs:
- Move_List.md
- Space-Time_Tradeoff.md
---

## Decision

A fixed-size `[Move; 256]` with a parallel `[i32; 256]` score array, one per ply, on the stack inside
the move picker. No allocation anywhere in the search (see INVARIANTS).

## Why

- 256 is the accepted bound for a **pseudo-legal** move list, which is what D-12 makes this array
  hold — the often-quoted 218 is the maximum *legal* move count and is not the relevant bound.
- `i32` scores stay `i32` because the ordering key stacks a TT-move sentinel, SEE values, and
  gravity-bounded history together, which overflows `i16`.
- The per-ply stack cost (see CONSTANTS) has a consequence for D-24: Rust's 2 MiB default thread
  stack is not a budget to inherit silently, so Lazy SMP threads must set `stack_size` explicitly.

## Rejected

- **Per-thread arena with a ply stack pointer** — one allocation at thread start, contiguous, and it
  keeps stack frames small; a reasonable second choice if the staged picker turns out to want to
  hold state across plies.
- **Heap `Vec` per node** — allocation in the hottest loop in the engine.

## Constrains

The stack-depth budget per search thread (D-24), and the picker's internal interface (D-14).

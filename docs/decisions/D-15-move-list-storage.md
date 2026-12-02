---
id: D-15
title: Move-list storage
group: C
group_name: Move generation and representation
hard_to_reverse: false
status: settled
decided: 2026-09-04
ratifies_existing_code: false
one_line: Fixed [Move; 256] plus a parallel array of keys per ply, in heap ThreadData since 2026-12-02; no allocation in search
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

## Amendment

**Amended 2026-12-02: the per-ply lists live in `ThreadData`.** This is the rejected per-thread
arena below. Each thread owns `MAX_PLY + 1` `PlyMoves` (a `MoveList` and its `[i32; 256]` of keys,
1,544 bytes), allocated once when the thread is made, so the search still allocates nothing. A node
generates straight into its ply's list, keys the moves in place and picks there.
- **What it saves.** Before, every node zeroed a fresh `MoveList`, zeroed a `[Move; 256]` and a
  `[i32; 256]`, and copied the generated moves across: about 2 KB of stores before its first move.
  `memset` and `memmove` were 2–3% of `bench`'s cycles. The recursion's stack frame shrinks by the
  same 2 KB.
- **Why it is safe.** A node's list must survive its children, and children use deeper plies. The
  searches that reuse the node's own ply all return before the node generates: the drop into
  quiescence, the null move's verification search and the singular search.
- **Measured** on D-44's protocol: below the clock's noise alone (−1.0% instructions, 0.999× on
  `v1a-30`), so it merged as one commit with the packed keys below.

**Amended 2026-12-02: the keys are packed `i64`.** Each key is `key × 256 + (255 − generation
index)` (`ordering::Packed`), so every key in a list is distinct and the earlier generated of two
equal keys packs higher, which is D-21's tie rule. A pick's choice then depends only on which moves
are left, so the picker swaps the best move into place rather than rotating the others up a slot
(INVARIANT 11's sequence is unchanged). The keys double to 2 KB a ply. Measured with the per-ply lists, on net `k1m-80`: 1.085× (9 of 9
ABBA pairs), −2.64% instructions and −17.8% branch misses, with `bench` unchanged.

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

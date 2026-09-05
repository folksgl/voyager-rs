---
id: D-8
title: Square mapping and bit ordering
group: B
group_name: Board representation
hard_to_reverse: true
status: settled
decided: 2026-09-04
ratifies_existing_code: true
one_line: Little-Endian Rank-File behind the Square newtype, with named direction-shift helpers
depends_on:
- D-2
constrains:
- D-7
- D-13
refs:
- Square_Mapping_Considerations.md
- BitScan.md
- Little-endian.md
- De_Bruijn_Sequence.md
- Bitboard_Serialization.md
---

## Decision

**Little-Endian Rank-File** — a1 = 0, h8 = 63, `sq = rank*8 + file`, north = `<<8` — through the
single `Square` newtype that `crates/voyager/src/board/square.rs` already implements. Direction shifts get
named helpers (see INVARIANTS). Bitscans use `trailing_zeros` and `count_ones` directly, relying on
the D-2 baseline for `tzcnt` and `popcnt`.

## Why

- LERF is what essentially every published bitboard snippet and every Chess Programming Wiki page
  assumes, so it is the mapping under which borrowed logic can be cross-checked rather than mentally
  transposed.
- A late flip is the worst class of bug available here: the engine still runs, it just plays badly.
- Naming the shifts is what stops the mapping leaking — a raw `<<8` is unreviewable, `north(bb)` is
  not.

## Rejected

- **Big-endian rank mapping** (a8 = 0) — marginally simpler FEN parsing, every wiki cross-check
  harder.
- **De Bruijn multiplication** and **table-lookup bitscans** — only relevant if the CPU baseline
  excluded `tzcnt`, and D-2's does not; kept as a documented fallback, not shipped.

## Constrains

Every table, every shift, and every piece of copied-in-spirit wiki logic in the engine.

---
id: D-21
title: Move ordering scheme and history tables
group: D
group_name: Search architecture
hard_to_reverse: false
status: settled
decided: 2026-09-04
ratifies_existing_code: false
one_line: TT move, winning captures by MVV-LVA, two killers, butterfly-history quiets, losing captures
depends_on:
- D-6
- D-13
- D-14
- D-16
- D-19
- D-24
constrains:
- D-22
- D-14
- D-24
refs:
- Move_Ordering.md
- Killer_Heuristic.md
- History_Heuristic.md
- Countermove_Heuristic.md
- Butterfly_Boards.md
- Butterfly_Heuristic.md
---

## Decision

v1 orders: TT move → winning captures by MVV-LVA → two killer moves per ply → remaining quiets by
butterfly history indexed `[side][from][to]` → losing captures. SEE **partitions** the captures here,
it never filters them: a capture with SEE < 0 is a legal move and is still searched, last. SEE as a
filter belongs only to D-20's quiescence path, where the horizon is the point. Countermove and one
ply of continuation history are v2 additions, each behind its own SPRT.

Three conventions are fixed **now**, not when the tables are written (see INVARIANTS): butterfly
history is `[side][from][to]` and continuation history, when it arrives, is `[piece][to]` indexed by
the previous move's `[piece][to]`; a single shared gravity-bounded `history_bonus(depth)` performs
every update; ordering reads the moving piece from D-6's mailbox, because D-13's `Move(u16)` does not
carry it.

## Why

- The v1 set is the smallest ordering that makes PVS worth having; without a TT move and MVV-LVA
  captures, PVS's null-window scouts fail high constantly and cost more than they save.
- SEE walks D-6's mailbox square by square, which together with make/unmake (D-9) is a large part of
  what the redundant mailbox is there for.
- The conventions are fixed early because D-22's late move reductions reduce *by* history score, so
  changing the scale later invalidates every tuned reduction at once. A single `history_bonus` makes
  the scale one number instead of several.
- The mailbox lookup is easy to discover late: butterfly indexing needs only `from` and `to`, but
  continuation history needs the *piece* that made the previous move, and there is no piece in a
  16-bit move. Settling it now keeps continuation history a v2 addition rather than a v2 refactor.

## Rejected

- **Countermove and continuation history in v1** — threading the continuation-history stack through
  the search from the start avoids a later invasive retrofit (the same shape of problem as D-25's
  accumulator slot); rejected because it adds a large untuned surface before D-41's harness exists to
  say whether any of it helps, and makes the first working search harder to debug.
- **Shared history tables under SMP** — cheaper memory, rejected outright by D-24's
  no-global-mutable-state rule.
- **`[piece][to]` butterfly history** — a legitimate alternative indexing, rejected to keep butterfly
  and continuation history on visibly different axes.

## Constrains

D-22's LMR reduction formula, D-14's picker stage order, and the `ThreadData` contents in D-24 —
roughly 32 KB of butterfly history per thread.

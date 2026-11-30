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

## Amendment

**Amended 2026-11-27: the implementation (S4.7) fixes what the record left open.** The decision
itself is unchanged; the numbers are in CONSTANTS.
- **SEE partitions every tactical move**, a capture or a queen promotion: SEE ≥ 0 is "winning"
  and ranks right after the table move, SEE < 0 ranks after every quiet. Both parts are ordered by
  `movegen::tactical_key`, quiescence's key (MVV-LVA plus a queen's victim weight for a queen
  promotion), so a quiet queen promotion onto a safe square ranks with the winning captures.
- **Under-promotions, capturing or not, rank last**, after the losing captures. They are still
  searched.
- **The update rewards and penalizes.** A quiet that causes a beta cutoff gains
  `history_bonus(depth)` = min(16·depth², 1536). Each quiet searched before it at the same node
  loses the same amount. Both go through one gravity update,
  `entry += bonus − entry·|bonus| / 16384`, which keeps every entry within ±16384. A tactical
  move that cuts trains nothing. "Quiet" means neither a capture nor a promotion: castling is
  quiet, en passant is not.
- **Killers are two per ply, newest first**, and a quiet already in the first slot isn't
  inserted twice. They are cleared at every new search, because a killer from the last search
  sits two plies off. History carries over from one search to the next until `ucinewgame`
  (INVARIANT 30).
- **The table move is scored inside the generated list**, not played ahead of it. This is
  equivalent: a legal table move is always generated, evasions included (INVARIANT 12).
- **Ties go to generation order** through the stable selection pick, so the order is total
  (INVARIANT 11).
- **Quiets read history late** (amended again 2026-11-27, S4.9): their keys come from history as
  it stands when the search first reaches the band below the killers, not at node entry. This is
  what lets D-14's staged picker match the bulk order exactly. D-14's amendment gives the reason.
- **The root keeps its own list** and promotes the last iteration's best move (D-18). Quiescence
  keeps `tactical_key` alone (D-20). Neither reads history.

## Amendment 2026-11-30: continuation history at one and two plies (S3)

**Amended 2026-11-30: continuation history arrives, at one and two plies.** It uses the
convention fixed above:
- **The table.** One per-thread table, `[previous piece][previous to][piece][to]`, with the piece
  read from the mailbox: 768 × 768 entries, about 2.4 MB.
- **What a quiet's history is now:** its butterfly entry, plus its continuation entry after the
  move one ply up (the opponent's reply), plus the one after the move two plies up (the side's
  own previous move).
- **One table for both distances.** The same pair of moves means the same thing at either
  distance, and one table learns from both.
- **Where the contexts come from.** Each ply's played move is recorded as the path is searched.
  Above the root, or after a null move, a context is unknown and adds nothing.
- **Training.** A quiet cutoff trains continuation history exactly as it trains butterfly
  history: the same `history_bonus(depth)`, the same gravity bound per entry, and the same
  penalty for the quiets tried first (INVARIANT 22).
- **Lifetime.** It lasts until `ucinewgame`, like butterfly history.
- **The quiet band.** Each part stays within ±16,384, so a quiet's sum stays between the killers
  and the losing captures.

The late read is unchanged: the quiets are keyed from all three parts when the search first
reaches their band. Countermoves and longer continuation distances remain separate SPRTs.

## Amendment 2026-11-30: capture history (S5)

**Amended 2026-11-30: captures and queen promotions are ordered by capture history too.**
- **The table.** One per-thread table, `[piece][to][captured kind]`, with the piece read from the
  mailbox and the victim from `movegen::captured_kind`: 768 × 6 entries, about 18 KB. A queen
  promotion that captures nothing uses the king's column, which no capture uses.
  Under-promotions still rank last and have no entry of their own.
- **The key.** Inside each SEE band, a tactical move's key is `tactical_key × 2,048` plus its
  capture history. One victim step of `tactical_key` is then exactly `HISTORY_MAX`: history can
  outweigh the attacker entirely, and at saturation only ties a capture of the next victim. The
  bands keep their order whatever the history.
- **Training.** Every cutoff trains it with the same `history_bonus(depth)` and gravity as the
  quiet tables (INVARIANT 22). A capture or queen promotion that cuts gains the bonus, and each
  one searched before the cut loses it, whether the cut was tactical or quiet. A quiet cut still
  trains the killers and quiet history as before.
- **A late read, like the quiets'.** At node entry a tactical move is keyed by its band and
  scaled `tactical_key` alone. Capture history is added the first time the pick reaches the
  band below the table move, which is when D-14's staged picker would generate the tactical
  moves. INVARIANT 11 now names both moments. With no table move, that is the first pick.
- **Lifetime.** It lasts until `ucinewgame`, like the other histories.

SEE still only partitions: the winning threshold stays at 0. Making it depend on capture history
is a separate SPRT (roadmap S5b).

**Amended 2026-11-30: quiescence reads capture history too (S5q).** Alone, S5 failed its STC
(OpenBench test 49: −2.2 ± 5.8 Elo over 4,166 games), and most captures are searched in
quiescence, not the main search. Quiescence now orders its captures and queen promotions by the
same in-band key, `tactical_key × 2,048` plus capture history, computed at entry (quiescence has
no staged picker). It only reads the table: the main search's cutoffs alone train it. D-20 is
amended to match.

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

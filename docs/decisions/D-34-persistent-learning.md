---
id: D-34
title: Persistent learning between games
group: F
group_name: Time management and external knowledge
hard_to_reverse: false
status: settled
decided: 2026-09-04
ratifies_existing_code: false
one_line: Nothing survives a game or a session; ucinewgame clears the TT and every history table
depends_on:
- D-19
- D-21
- D-32
- D-41
constrains:
- D-39
- D-44
refs:
- Persistent_Hash_Table.md
- Book_Learning.md
---

## Decision

**Nothing survives a game or a session.** `ucinewgame` clears the transposition table and every
history table (see INVARIANTS).

## Why

- Persistence makes results non-reproducible, breaks the independence assumption SPRT depends on, and
  is disallowed or silently ignored by most testing setups — so it would cost the measurement
  discipline the whole project rests on in exchange for a speculative gain.
- The consequence worth naming: this makes **correct `ucinewgame` handling a correctness requirement,
  not a nicety.** D-39's `bench` reproducibility and D-41's SPRT independence both rest on it, so a
  `ucinewgame` that forgets to clear a history table is not a minor bug — it silently correlates
  games that the statistics assume are independent.

## Rejected

- **A persistent hash table** — real gains in repeated positions and analysis, and irreproducible
  results.
- **Book learning from results** — needs D-32's book, which does not exist.

## Constrains

The reproducibility guarantee behind D-39 and D-44.

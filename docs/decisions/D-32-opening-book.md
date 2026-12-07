---
id: D-32
title: Opening book
group: F
group_name: Time management and external knowledge
hard_to_reverse: false
status: settled
decided: 2026-09-04
amended_by:
- D-46
ratifies_existing_code: false
one_line: No internal book, in any format
depends_on:
- D-11
- D-41
constrains: []
refs:
- Opening_Book.md
- Book_Learning.md
- CTG.md
---

## Decision

**No internal book**, in any format. If one is ever added, a Polyglot book carries its own Zobrist
key definition entirely independent of D-11's.

## Why

- Testing frameworks supply opening suites, rating lists usually disable books, and during
  development a book actively hides evaluation weaknesses by steering the engine away from the
  positions that would expose them.
- This is the most reversible decision in the set, which is the reason to spend no more time on it.
- **Worth separating from D-41, because they look like the same thing and are not:** the *engine*
  ships no book, and the *SPRT harness* supplies an 8-move balanced opening suite. The harness needs
  varied starting positions so self-play games are not all identical; that is a property of the test
  setup, not a capability of the engine.

## Rejected

- **An internal Polyglot book** — a standard format with books freely available, and D-4 forbids
  shipping someone else's book anyway.
- **A custom Zobrist-keyed binary book** — trivially easy given D-11, and it solves a problem Voyager
  does not have.
- **A learning book** — records results across games, which D-34 rules out on reproducibility
  grounds.

## Constrains

Very little, deliberately.

**Amended 2026-12-06: strength levels open from a book of human games.** D-46's first fit
(2026-12-06) matched every rating's mistakes overall but not by phase: the levels lost more than
their humans in the opening, at every rating, and made up for it in the endgame. The fit's data
starts at ply 10, so the first moves had never been measured at all. People open from what they
have learned, not from a search. So a strength level now plays the first moves from a book of
what Lichess Rapid players of its rating chose, in their proportions (D-46's amendment has the
details). The reasons above all concern full strength, and they still hold: a search without
`Limits::strength` never reads the book, so testing, rating lists and `bench` see the engine as
before. The book is Voyager's own, built from CC0 games by tools in this repository (D-4); it
borrows no one's book. It is keyed by D-11's position key, not Polyglot's, because only Voyager
reads it. Its header records the start position's key, so a book built under another key scheme
is never used and a test fails until it is rebuilt.

---
id: D-40
title: 'Correctness harness: perft'
group: H
group_name: Testing and development process
hard_to_reverse: false
status: settled
decided: 2026-09-04
ratifies_existing_code: false
one_line: Perft first, before any search, with two required differentials and tiered gating
depends_on:
- D-3
- D-5
- D-7
- D-10
- D-12
- D-20
- D-43
constrains:
- D-41
refs:
- Perft.md
- Engine_Testing.md
- Debugging.md
---

## Decision

Perft is the first thing written after the board, **before any search**. Ship a `perft` binary with
divide, keep a slow non-bulk unhashed mode as the authoritative correctness run, and enable D-10's
`debug_assert!` recomputes of every incremental field in these builds. A differential fuzzer compares
random legal playouts against D-7's permanently-kept classical ray-walk generator; python-chess
through the corpus tooling is the second opinion.

**Two differentials are required, not suggested**, and both gate the search rather than only perft:

1. **Legality (D-12).** Pseudo-legal generation with a lazy filter means perft applies the *same*
   filter the search applies — a bug in that filter agrees with itself and perft passes.
   `derived.db`'s `movegen` blob holds 64 precomputed **legal**-move bitboards per position for
   **both** colours over 200,000 FENs, produced by Stockfish and never exposed to Voyager's filter; a
   depth-1 differential against it is the independent legality check.
2. **Evasions (D-20).** For every in-check position, evasions filtered by `is_legal` must be
   **set-equal** — not count-equal — to full generation filtered by `is_legal`.

**The gating is tiered.** Per push: the standard suite to depth 5, plus both differentials over a
fixed sample. Nightly or on demand: depth 6 and beyond, the full 200,000-position differentials, and
the slow non-bulk unhashed run.

## Why

- Perft is the only practical way to prove a generator correct, and divide localizes a mismatch in
  minutes rather than days. It comes before the search because a search built on a buggy generator
  produces SPRT results that are noise.
- D-7's ray-walk oracle does not substitute for the legality differential: it validates attack
  generation, not legality. That distinction is the entire reason `derived.db`'s blob is
  load-bearing.
- **The tiering is a decision about whether the gate actually runs.** Depth 5 is a few hundred million
  nodes; depth 6 is billions, and the full differentials cover 200,000 positions twice. A per-push
  gate measured in tens of minutes gets bypassed under deadline, and a bypassed gate is worse than an
  honest two-tier one, because it produces the belief that something was checked.

## Rejected

- **Everything on every push** — the strongest guarantee on paper, and slow enough that it gets
  circumvented.
- **Bulk counting at depth 1 as the authoritative mode** — much faster, and it stops exercising
  make/unmake at the leaves, which is where the inverse bugs live.
- **Hashed perft as the authoritative mode** — same objection.
- **Treating the `derived.db` differential as a cheap first check** — its original framing, upgraded
  to required once D-12 removed perft's independence.

## Constrains

Whether anything downstream can be trusted.

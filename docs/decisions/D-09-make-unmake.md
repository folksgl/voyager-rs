---
id: D-9
title: Make/unmake vs. copy-make
group: B
group_name: Board representation
hard_to_reverse: true
status: settled
decided: 2026-09-04
amended_by:
- D-25
ratifies_existing_code: false
one_line: Make/unmake against a single mutated Position; the irreversible state is a linear per-ply
  Undo token
depends_on:
- D-6
constrains:
- D-15
- D-24
- D-25
- D-10
refs:
- Make_Move.md
- Unmake_Move.md
- Copy-Make.md
- Irreversible_Moves.md
- Incremental_Updates.md
---

## Decision

**Make/unmake** against a single mutated `Position`, with an explicit `StateInfo` stack holding the
irreversible fields: castling rights, en-passant square, halfmove clock, the Zobrist keys (D-11),
and the captured piece.

The stack is **a linear per-ply `Undo` token, not a frame array**. `make_move` returns a
`#[must_use]` `Undo` — deriving neither `Clone` nor `Copy` — carrying exactly those fields;
`unmake_move` consumes it. The recursion's own stack frame *is* the stack, so there is no allocation
(D-15) and no shared structure to own.

## Amendment

**The checkers and pin masks were removed from this list**, which previously ran "…the captured
piece, and the checkers and pin masks."

D-10 already settles that check and pin masks are "recomputed per node", and rejects the incremental
form outright because "pins change on any slider move and on any move of a blocking piece, so the
inverse degenerates into recomputation." Recomputed state has no inverse and therefore has nothing
to restore — carrying it in a record whose whole purpose is restoration was the conflict. The masks
now live in a node-local `CheckInfo` value computed at node entry and passed to generation and to
D-12's `is_legal`, which additionally makes it impossible to call the legality test without the
masks it reads.

The linear-token shape is the second half of the amendment, and it buys two things beyond tidiness.
D-24's requirement that "each thread needs its own `Position` **and** its own `StateInfo` stack,
since neither can be shared" becomes true by construction rather than by discipline. And because
`Undo` is neither `Copy` nor `Clone`, unmaking twice with the same token, or dropping an undo
record without applying it, are **unrepresentable** rather than merely wrong — which is the point,
since this record already observes that "the inverse bugs make/unmake invites are silent."

## Amendment: where it lives, and how linear `Undo` really is

Both points were settled by writing the code at S1.7 and are recorded here rather than left as
folklore.

**`make_move` and `unmake_move` are free functions in `movegen`, not methods on `Position`.**
`Move` is a `movegen` type (D-13) and INVARIANT 3 forbids `board` from depending on `movegen`,
so `Position::make_move` cannot be written at all. This is the same resolution `is_pseudo_legal`
already has for the same reason, and D-5 anticipated it: it describes make/unmake reaching into
the position from outside `board::position` through the `pub(crate)` mutators, which is exactly
what these functions do. D-11's note that "make/unmake does not wait on the attack generator"
is a statement about **build order** and is unaffected — nothing in `movegen::make` calls
`movegen::attacks`.

**The claim above that dropping an undo record is "unrepresentable" is half true.** Rust has no
linear types. Deriving neither `Clone` nor `Copy` makes *unmaking twice with one token* a hard
compile error, and that half holds exactly. *Dropping* a token without applying it is caught
only by `#[must_use]` at the `make_move` call site; once bound to a variable it can be dropped
like any other value. A `Drop` impl that panicked would close the gap at the cost of
`mem::forget` in the hot path, and was not taken. The compensating control is elsewhere and is
stronger: because the make/unmake sequence is an exact XOR involution, `unmake_move` rebuilds
all three keys on its own and `debug_assert!`s them against the token's copies at every ply of
every debug-build perft — so a mispaired or skipped token fails loudly rather than silently.

## Amendment: unmake restores the keys (2026-12-02)

`Undo` always carried the three Zobrist keys (the Decision lists them), but unmake used them only
as an oracle: it re-toggled every key in the mirror of make's sequence and asserted the result
against the token. It now **restores** them. The pieces go back through `_unhashed` variants of
`put`, `remove` and the new `move_piece`, which keep the bitboards, mailbox and counts but leave
the keys alone, and `Position::restore` sets the keys and the rest of the irreversible state from
the token in one step. Nothing in unmake toggles a key, and the en-passant hashing test (INVARIANT
9) no longer runs twice per unmake.

The oracle survives as an assertion. A restored key is right only if the pieces went back exactly,
and `assert_consistent` recomputes all three keys from the board after every unmake in debug
builds, perft and tests included, so an inverse bug still fails loudly at the first wrong ply.

Make gained `move_piece` for a piece that neither captures nor promotes: one XOR of both squares
into its two bitboards and the key toggles, with no material-key churn and no second mailbox test.
Measured on net `k1m-80`: 1.039× (9 of 9 ABBA pairs), −5.40% instructions, with `bench`
unchanged.

## Why

- Copy-make is trivially correct and genuinely competitive while a position is ~200 bytes, but the
  comparison inverts the moment NNUE accumulators arrive (D-25), which D-1 now puts in v1.
- Choosing copy-make now means paying to convert later, at exactly the point where the search is
  hardest to keep stable.
- The inverse bugs make/unmake invites are silent, but they are precisely what perft (D-40) catches,
  and D-10 puts a `debug_assert!` recompute on every incremental field.

## Rejected

- **Copy-make** — no unmake code at all, but the copy cost grows with the accumulator.
- **Hybrid** (copy the small irreversible state, mutate the boards, restore by unmake) — this is
  what `StateInfo` already is; the distinction is naming, not design.
- **A frame array with masks filled in by `make_move`** (Stockfish's shape) — `make_move` pushes a
  frame carrying the irreversible fields *and* the child's freshly computed checkers and pins, and
  unmake is a pointer decrement. Its real advantage is a cheaper checkers computation: the child's
  checkers follow from testing whether the moved piece landed on a check square the parent
  precomputed, plus a discovered-check test, rather than a from-scratch `attackers_to(king_sq)`.
  Rejected for v1 because that is a speed argument and D-44 owns speed arguments — there is no
  profile. The exit is cheap if one ever appears: the computation moves into `make_move` and fills
  the same `CheckInfo`, a local change rather than a reshape. The pin mask gets no such shortcut and
  is fully recomputed under either shape.

## Constrains

The search recursion signature; the threading model (D-24 — each thread needs its own `Position`
**and** its own `StateInfo` stack, since neither can be shared); the NNUE accumulator strategy; and
move-list storage (D-15), which becomes per-ply on a stack.

**Amended 2026-10-02 by D-25: `Undo` never carries evaluation state.** An earlier wording put D-25's
per-ply accumulator on `Undo` "with no change to either signature". That could not work: `Undo` is
pinned at 32 bytes or less, an NNUE accumulator is about a kilobyte, and updating it needs the net's
weights, which `movegen` cannot reach without inverting the module layering. The accumulator stack
lives in D-24's `ThreadData`. Search advances it next to `make_move` and pops it next to
`unmake_move`, and neither signature changes.

**Amended 2026-12-03: `Undo` is pinned at 48 bytes, up from 32.** It saves D-11's two non-pawn keys
with the other three, because unmake restores every key rather than toggling it back.

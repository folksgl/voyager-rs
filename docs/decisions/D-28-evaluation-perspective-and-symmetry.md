---
id: D-28
title: Evaluation perspective and symmetry
group: E
group_name: Evaluation
hard_to_reverse: false
status: settled
decided: 2026-09-04
ratifies_existing_code: false
one_line: Side-to-move-relative scores, strictly colour-symmetric, enforced over the position corpus
depends_on:
- D-16
- D-43
constrains:
- D-19
obligations:
- Position::mirror()
refs:
- Asymmetric_Evaluation.md
- Color_Flipping.md
- Flipping_Mirroring_and_Rotating.md
---

## Decision

Scores are **side-to-move relative**, as negamax requires, and the evaluation is **strictly
colour-symmetric**: `eval(pos) == eval(mirror(pos))` exactly, enforced by a test over D-43's
position corpus (amended 2026-11-26: that is now the generated corpus that replaced the deleted
`derived.db`). Contempt is kept out of the evaluation entirely and applied only at D-30's
draw-scoring points (see INVARIANTS).

This requires a primitive, **`Position::mirror()`** — flip the ranks, swap the colours, and mirror
the castling rights and the en passant square with them.

## Amendment

**Amended 2026-10-03: the identity's sign.** This record wrote `eval(pos) == -eval(mirror(pos))`.
That is wrong for the mirror it defines: `mirror()` also swaps the side to move, and scores are
side-to-move relative, so the side to move in the mirror holds exactly the position the side to
move held before, and a symmetric evaluation returns the **same** value. The negated form holds
only for a white-relative score or a mirror that keeps the side to move. Stated reason: a
correctness error found while implementing S5.2/S5.5, not a change of design. The net project's
requirements (§7.3) and its own symmetry check use the corrected form. INVARIANT 26, the S5.6 row
and `.claude/rules/decisions-eval.md` are corrected to match.

## Why

- The mirror test is the single most useful evaluation regression test there is: one assertion, over
  a corpus that already exists, catching an entire class of bug — a term written for White and
  silently wrong for Black — otherwise found only by losing games in ways nobody can attribute.
- Asymmetric evaluation has real history behind it (deliberate king-safety pessimism, contempt folded
  into the score), but it forfeits this test and interacts unpredictably with D-19's table, which is
  shared between colours and stores scores that both sides read.
- `mirror()` is called out explicitly because the two fields that get it wrong are the two that are
  not a plain rank flip: castling rights must swap sides as well as move, and the en passant square
  must flip rank while remaining consistent with the side to move. A `mirror()` that handles only the
  piece placement passes casual inspection and makes the symmetry test weaker than it looks.

## Rejected

- **Asymmetric evaluation** — historically used, breaks the mirror test, pollutes a colour-shared TT.
- **Contempt inside the evaluation** — the natural place to put it and the wrong one; it makes every
  score asymmetric to buy something D-30's `draw_score(ply)` provides at one site.
- **Testing symmetry on a handful of hand-picked positions** — cheaper than a corpus run and misses
  exactly the irregular positions where a colour bug lives.

## Constrains

The validity of every score in D-19's table, and the evaluation's most valuable regression test.

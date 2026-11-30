---
id: D-1
title: Purpose and target strength
group: A
group_name: Project frame
hard_to_reverse: false
status: settled
decided: 2026-09-04
amended_by:
- D-25
ratifies_existing_code: false
one_line: Competitive engine, staged — v1 ≈ 2500 Elo single-threaded with NNUE, v2 adds Lazy SMP
depends_on: []
constrains:
- D-41
- D-25
- D-24
refs:
- Getting_Started.md
- Playing_Strength.md
---

## Decision

Voyager is a **competitive engine** with a staged target: **v1 ≈ 2500 Elo, single-threaded, NNUE
evaluation**; **v2 adds Lazy SMP**.

**Amended 2026-10-02 by D-25.** v1 previously used a hand-crafted evaluation, with NNUE in v2. The
net is now trained in a separate project and arrives finished, so NNUE moves into v1. The v1 target
rises from ≈ 2000 to ≈ 2500 Elo to match: a trained net from the first playable build is worth far
more than a hand-crafted evaluation, and a target the engine would clear on day one would measure
nothing.

## Amendment

**Amended 2026-11-29: the target is now a rating-list ladder, inside a budget.** v1.0.0 met both
staged targets. The performance profile's gauntlet puts it at about 3304 on CCRL Blitz, against
v1's ≈ 2500, and Lazy SMP is in place. A target the engine has already passed measures nothing,
so the target moves to the rating lists. The "list proxy" is the gauntlet against list-rated
engines that `docs/gauntlet.md` defines:
- **Funded,** within the user's budget of $X of AWS in total from 2026-11-30, with no fixed
  end date:
  - list proxy ≥ **3430** CCRL Blitz, single-CPU, at the end of stage A (February 2027);
  - **3550** at the end of stage B (about July 2027).
- **Unfunded continuation:** 3650 → 3750, then multi-CPU entries on both CCRL lists. Each step
  needs a further budget decision.

`docs/roadmap.md` holds the plan, the costs and the evidence for each step.

## Why

- It is the only choice that makes the rest of the decision set binding rather than advisory.
- A learning vehicle can decline NNUE, SMP, and a testing budget and still succeed; a competitive
  engine cannot, and "clean" is allowed to lose to "fast" when an SPRT says so.

## Rejected

- **Learning vehicle** — correctness and clarity dominate, no obligation to adopt NNUE, SMP, or
  tablebases; makes every decision below advisory.
- **Research platform** — optimizes for swappable components and instrumentation, at a measurable
  cost in NPS.
- **Competitive with no stated ceiling** — same obligations, nothing to measure the roadmap against.

## Constrains

SPRT self-play becomes mandatory for every functional patch (D-41), and its CPU-hours are a real
project cost. NNUE is v1's evaluation (D-25), so each search thread carries a per-ply accumulator stack. Multithreading is on the roadmap (D-24), so no global mutable search state may ever exist.

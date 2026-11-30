---
id: D-20
title: Quiescence search scope
group: D
group_name: Search architecture
hard_to_reverse: false
status: settled
decided: 2026-09-04
departs_from_recommendation: true
ratifies_existing_code: false
one_line: Stand-pat, captures and queen promotions, SEE ≥ 0 and delta pruning; no checks in v1; dedicated evasion generator
depends_on:
- D-12
- D-16
- D-21
constrains:
- D-39
- D-25
- D-14
- D-40
- D-29
obligations:
- dedicated evasion generator + its D-40 set-equality differential
refs:
- Quiescence_Search.md
- Delta_Pruning.md
- Static_Exchange_Evaluation.md
- SEE_-_The_Swap_Algorithm.md
- MVV-LVA.md
- Horizon_Effect.md
---

## Decision

Stand-pat first, then captures and queen promotions, ordered by MVV-LVA and filtered by SEE ≥ 0,
with delta pruning and an absolute depth cap. SEE is the swap-list algorithm, shared with D-21's
ordering. **No checks in quiescence for v1** — adding them is a later SPRT experiment.

In-check nodes use a **dedicated evasion generator** — king moves, captures of the checking piece,
and interpositions along the check ray — not the capture-only path and not the full generator. Once
written it serves in-check nodes in the **main** search too, and D-14's picker gains an evasion stage
set that replaces the normal stages when the side to move is in check.

**Amended — scheduling only, the decision is unchanged.** The evasion generator lands in **stage 1**,
not stage 4. Reason: D-40 makes the evasion set-equality differential a stage-1 gate, and the gate
cannot run before the generator it checks exists. It was built as S1.9.

## Departure

The evasion generator departs from the recommendation to reuse the full generator. It produces far
fewer moves per in-check node than generating everything and filtering, and because in-check nodes
occur throughout the main search, most of its cost is repaid outside the decision that motivated it.

**The cost is a third generation path, and D-12 already made that class of bug hard to catch** —
under pseudo-legal generation with a lazy filter, a wrong evasion generator and the filter that
follows it can agree with each other while both being wrong. The mitigation is exact, cheap, and
required rather than suggested: for every in-check position, evasions filtered by `is_legal` must be
**set-equal** — not merely count-equal — to full generation filtered by `is_legal`, run over
`derived.db`'s in-check positions (D-43). D-40 names it alongside D-12's differential.
*(Amended 2026-11-26: over the position corpus's in-check rows instead, since `derived.db` is gone.
See D-43 and D-40.)*

## Amendment

**Amended 2026-11-27: the implementation (S4.6) fixes what the record left open.** The decision
itself is unchanged; the numbers are in CONSTANTS.
- **Delta pruning is per move, with a 200 cp margin.** A capture is skipped when the stand-pat plus
  its victim's `SEE_VALUES` value plus 200 is still at or below alpha. Promotions are never
  delta-pruned. Fail-soft: the node's best score rises to that futility value, which is a true
  upper bound on the skipped move. Delta pruning and the SEE filter apply only out of check.
  Delta pruning makes a quiescence value depend on its window, so `ThreadData::delta_pruning`
  (always on in play) lets the root-score test switch it off and compare the search against a
  full-width reference exactly.
- **The absolute depth cap is the ply cap.** At `MAX_PLY - 1` quiescence returns the static
  evaluation, in check or not. No smaller cap is needed: without checks, only a capture that
  happens to give check produces an in-check node, and every other node consumes material.
- **Quiescence uses the transposition table.** It probes, and a non-PV node cuts on any bound
  that settles the window, and it stores at depth 0 — the depth D-19's offset storage reserved
  for it — through the same window-derived store (INVARIANT 13), with the abort check first
  (INVARIANT 29) and the stand-pat as the entry's static evaluation. A main-search probe needs
  depth ≥ 1, so a quiescence entry never cuts a main-search node.
- **Moves:** out of check, every capture and every queen promotion; under-promotions, capturing
  or not, are never tried. They come from the bulk generator, filtered (D-14's bulk-first path);
  a capture-only generator would be a speedup, held to an identical `bench`. They are ordered by
  `movegen::tactical_key` — MVV-LVA plus a queen's victim weight for a queen promotion — with
  ties in generation order. There is no table move first; ordering proper is D-21's. In check,
  every evasion, in generation order, with no stand-pat and no SEE or delta filter.
- **The principal variation stops at the horizon.** Quiescence clears its PV row and never
  extends it.

## Amendment 2026-11-30: ordered by capture history (S5q)

**Amended 2026-11-30: quiescence orders its captures and queen promotions by capture history.**
The key is the main search's in-band key: `tactical_key × 2,048` plus the thread's capture
history (D-21, S5), so MVV-LVA still decides between victims and history decides between
attackers. Quiescence never trains the table. SEE still filters, delta pruning is unchanged, and
evasions keep generation order.

## Why

- A capture-only horizon search is the minimum that fixes the horizon effect for material, and queen
  promotions cost nothing to include and change tactical outcomes.
- SEE ≥ 0 filtering and delta pruning are what keep the qsearch tree from dominating the node count;
  checks in qsearch without both of them reliably explode it, which is why they wait for an SPRT.

## Rejected

- **Reusing the full pseudo-legal generator and filtering at in-check nodes** — no new generation
  path, one less thing for D-40 to prove, one less picker stage set; rejected for the node cost at
  every in-check node in the whole search, not just in quiescence.
- **Captures only, no promotions** — marginally simpler, mis-scores promotion tactics.
- **Checks at the first one or two qsearch plies in v1** — catches real tactics, but unmeasurable
  before D-41 exists and prone to node explosion.

## Constrains

Node counts and therefore D-39's `bench` signature, tactical strength, D-25's assumption that the
evaluation only ever sees quiet positions, D-14's picker stage sets, and a second required
differential in D-40.

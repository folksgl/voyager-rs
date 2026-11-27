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
cannot run before the generator it checks exists. Tracked as S1.9 in
[BUILD_STATUS.md](BUILD_STATUS.md); BUILD_ORDER's stages 1 and 4 are amended to match.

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

---
id: D-14
title: Bulk vs. staged move generation
group: C
group_name: Move generation and representation
hard_to_reverse: false
status: settled
decided: 2026-09-04
ratifies_existing_code: false
one_line: Bulk generator first; since 2026-12-02 the search stages it, quiets generated when reached, byte-identical to it
depends_on:
- D-12
- D-13
- D-15
- D-19
- D-20
- D-21
- D-44
constrains:
- D-21
- D-44
refs:
- Move_Ordering.md
- Move_List.md
- MVV-LVA.md
---

## Decision

A **bulk generator first**, then a **staged picker** with incremental selection sort — pick the
highest-scored remaining move on each call, never fully sort — built on the same primitive
generation functions. The search loop is written against the picker's iterator interface from the
start, so the swap is local.

Two constraints beyond the original ask (see INVARIANTS): the picker must yield **exactly** the
sequence the bulk path yields, so swapping it in leaves the `bench` node count byte-identical; and a
differential test asserts the picker's sequence equals that filtered, sorted bulk sequence.
Incremental selection sort is not stable, so the ordering key must be a **total** order — ties
broken by the move's own value or its generated index.

## Amendment

**Amended 2026-11-27: history is read when the quiets are reached, in both paths (S4.9).** As
first built (S4.7), the bulk path keyed every move at node entry, quiets by butterfly history
included. A staged picker can't key a quiet until it has generated it, which happens after the
table move, the winning tacticals and the killers have been searched. By then the nodes two plies
down, played by the same side, have trained history. So the two orders could differ, and `bench`
with them, even though a differential test over frozen tables would pass. The bulk path now keys
the remaining quiets again from history as it stands the first time the best remaining key falls
below the killers (`search::ordering::pick_bulk`), which is the moment the picker generates them.
That change came first, as its own functional commit with its own `Bench` and a non-regression
SPRT, which it passed on OpenBench (`docs/sprt.md`, test 2). The picker was then built against
it as a pure speedup, byte-identical as the decision requires. INVARIANT 11 now names the moment.
The differential test also trains history between picks, so a picker that read it at any other
point would fail.

**Parked 2026-11-28 on D-44's measurement.** The picker gives the same `bench` (6,554,590) but no
speedup:
- against the bulk path, 9 ABBA pairs gave 1.008×, 7 of 9 faster;
- an A/A run of the bulk path against itself gave 0.993×, so the gain is inside the noise.

The unpruned search spends its time in evaluation and quiescence, not in generating quiets at
cut nodes. The picker, its split generators (`generate_tacticals`, `generate_quiets`) and its
differential test live on the branch `s4.9-picker`, one commit over `main`. Rebase it and time
it again once D-22's pruning has changed where the time goes. The bulk path stays the engine's.

**Amended 2026-12-02: two of the picker's stages in the bulk path (speed track).** With D-22's
pruning in, the picker's two cheapest ideas pay. Both keep the bulk sequence exactly, so `bench`
is unchanged:
- **The table move is searched before anything is generated.** Its key makes it the first pick
  anyway. If it cuts, the node generates and keys nothing. If not, the list is generated and the
  table move swapped to its front, which is the pick at 0 it stood in for. The killers it could
  change are deeper plies', and keys no longer read history (S4.9's late read), so the list is
  keyed as it would have been.
- **SEE is read when a capture is reached.** Every capture and queen promotion starts in the
  winning band, and `pick_bulk` works out a move's SEE only when it is the best left, moving a
  loser down to the losing band. Its provisional key is never below its true one, so the first
  that passes is the true best.

Measured with D-44's protocol on net `k1m-80`: 1.016× (9 of 9 ABBA pairs), −1.40% instructions.
Generating quiets lazily, the rest of the parked picker, is still open.

**Amended 2026-12-02: the quiets are generated when the picker reaches them (speed track).** A
node not in check now generates in two stages, and the bulk path is left for evasions:
- **First stage** (`ordering::stage_tacticals`). The tactical moves (`generate_tacticals`), then
  the table move if it is quiet, then each killer that `is_pseudo_legal` accepts. These are every
  move the full list keys at or above the killers, with the same keys.
- **Second stage** (`ordering::stage_quiets`). The quiets (`generate_quiets`), less the table move
  and the killers, keyed from history as they are written. It runs when `pick_bulk` first finds
  nothing left at or above the killers, which is the moment S4.9 made the full list read history.
- **Why the order holds.** Each of `generate`'s two halves keeps its own order, and ties only
  happen inside a band: the winning tacticals, the losing ones, the quiets, the
  under-promotions. Every band is generated whole, in one stage, so every tie breaks as before.
- **Futility's fail-soft bound** asks whether a dropped quiet was skipped. With the quiets not
  generated yet, the node generates them to answer (`ordering::quiet_left`), but only when the
  answer would raise the score.

On `bench`, 64% of the nodes that generate never reach their quiets. 51% cut on a tactical move or
a killer, and 13% drop the quiets first. Those nodes no longer generate or key about 32 quiets
each, and the picker's scans no longer pass over them. A differential test runs both ways over the
corpus's 9,000 positions that aren't in check. Its table moves and killers are quiet, tactical,
foreign or missing; its history is full of ties and trained between picks; and its quiets are
sometimes dropped part-way. Measured with D-44's protocol on net `k1m-80`: 1.031× (9 of 9 ABBA
pairs), −3.76% instructions and −5.9% branch misses, with `bench` unchanged.

## Why

- The bulk generator is not optional — D-40's perft needs one, and perft comes before any search —
  so the only question is what the search uses, and the answer can be deferred without cost.
- The byte-identical constraint is what makes the deferral safe: it turns the picker from a
  functional change needing an SPRT (D-41) into a pure speedup measured by timing (D-44). Without
  it the picker would silently change the search tree and every measurement across the swap would be
  incomparable.
- The differential test matters more under D-12 than it otherwise would: the legality filter now
  lives in the pick loop rather than in the generator, so the picker is correctness-critical code,
  not merely an optimization.

## Rejected

- **Bulk generate then sort, permanently** — simplest, but wastes quiet-move generation at
  cut-nodes, which is most of them.
- **Full sort per node** — wasted work when only the first two moves are usually tried.
- **Staged from the start** — builds the stateful stage machine before perft can validate anything
  it produces.

## Constrains

The search inner-loop shape, where ordering scores are computed, how much D-21 costs, and — because
of D-12 — where legality is enforced.

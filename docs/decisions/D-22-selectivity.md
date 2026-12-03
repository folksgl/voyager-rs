---
id: D-22
title: 'Selectivity: what prunes, reduces, and extends — and when it lands'
group: D
group_name: Search architecture
hard_to_reverse: false
status: settled
decided: 2026-09-04
ratifies_existing_code: false
one_line: Measure an unpruned baseline first, then add eight techniques one SPRT at a time in a fixed order
depends_on:
- D-10
- D-12
- D-16
- D-17
- D-19
- D-21
- D-26
- D-41
constrains:
- D-41
- D-36
refs:
- Null_Move_Pruning.md
- Depth_Reduction_R.md
- Late_Move_Reductions.md
- Futility_Pruning.md
- Internal_Iterative_Reductions.md
- Multi-Cut.md
- Mate_Distance_Pruning.md
- Extensions.md
- Check_Extensions.md
- Improving.md
---

## Decision

A *process* decision, not a technical one. Build a correct, **unpruned** PVS + TT + quiescence +
move-ordering baseline and SPRT-measure it **first**. Then add, one SPRT test at a time and in this
order: mate-distance pruning → null-move pruning → reverse futility → late move reductions → late
move pruning → futility → internal iterative reductions → singular extensions.

Every selectivity feature ships with a UCI-exposed parameter (D-36) so it is SPSA-tunable later, and
no selectivity feature enters without a passing SPRT (D-41).

A feature with nothing to tune, mate-distance pruning first among them, registers nothing; the
registry lands with null-move pruning (D-36, amended 2026-11-28).

Null-move pruning has two guards, not one (amended 2026-11-28): the side to move must have
non-pawn material, and a fail-high at depth ≥ 6 must be verified before it cuts.

Reverse futility never cuts inside that verification search (amended 2026-11-28).

## Why

- Selectivity is where engines gain most of their strength and where they lose it silently. Every
  technique trades correctness for depth; none can be evaluated by reading the code, and several look
  like improvements while costing Elo.
- The ordering is by strength-per-risk: mate-distance pruning is provably safe, null move is the
  largest single gain, and singular extensions are last because they are the hardest to get right and
  depend on everything above them being stable.
- Null-move pruning needs a "side has non-pawn material" query for its zugzwang guard, which D-10's
  incremental per-kind material counts already answer directly.
- Under D-17's fail-soft convention, a null-move fail-high returns a score from a search of a
  position that cannot legally arise — it must never be stored as a mate bound, which is exactly what
  D-17's single-store-site rule prevents.
- Late move pruning must count moves that **passed `is_legal`** (D-12), not moves the picker iterated
  past, or the tuned thresholds stop meaning what they were tuned to mean (see INVARIANTS).

## Amendment

**Amended 2026-11-28: null-move pruning verifies deep fail-highs (S6.2).** The non-pawn-material
guard above was meant to be the whole zugzwang defence. D-42's null-move suite showed it isn't.
With the guard alone, zugzwang.004 and .005 were unsolved even at 20M nodes and depth 21: plain
null move found neither. The unpruned baseline found both within 200k nodes. Both positions have
pieces on the board. What decides them is a zugzwang the null move passes over.

So a null-move fail-high at depth ≥ `NmpVerifyDepth` (6) is verified before it cuts. The node is
searched again at `depth − R` under the same null window, with null moves off for that **whole**
subtree, and must fail high again. Two variants lost:
- Turning null moves off for only the first ¾ of the verification subtree solved .005 but not
  .004.
- Verifying from depth 3 instead of 6 found .004 no sooner (about 2.36M nodes against 2.14M)
  and moved WAC by only two positions, 249 against 247.

At 6, `bench` (depth 6) never reaches a node deep enough to verify, so its count is the same
with or without verification. zugzwang.004 then needs about 2.14M nodes, which got it a 5M
budget in `NULL_MOVE_DEEP`. The verification depth is a `tune` parameter like null move's
reduction (`NmpBase`, `NmpDivisor`) and minimum depth (`NmpMinDepth`), so SPSA can trade
safety for speed later. The SPRT judges what it costs.

**Amended 2026-11-28: no reverse futility inside a null-move verification (S6.3).** Reverse
futility, as first built (non-PV, out of check, depth ≤ `RfpMaxDepth` 8, cut when static eval −
`RfpMargin` 80 × depth ≥ beta), lost zugzwang.004 again: still Bh6 at 40M nodes and depth 21.
It is a static null move, so it has null move's blind spot. After the queen sacrifice, the
defending side is a queen up on the board and in zugzwang, and every shallow node it reaches is
cut on its static eval, including inside the verification search that was meant to catch this.
Measured at 20M nodes, first depth from which Qxh4 holds the PV:
- `RfpMaxDepth` 1, 2 and 3 find it at 1.45M, 2.26M and 3.21M nodes. At 4 it takes 11.8M. At 6
  and 8 it is never found.
- `RfpMargin` 150, 250 and 400 (at depth 8) find it at 4.33M, 1.95M and 1.34M.
- Defaults unchanged, with reverse futility off for the whole verification subtree: 0.98M,
  sooner than null move alone (2.14M).

The guard was kept and the parameters left alone, because the guard is the same reasoning as
the verification itself: the verification subtree searches without null moves, and a static
null move is one. It costs `bench` nothing, since verification never fires at depth 6. Shrinking
the depth or widening the margin would have given up pruning everywhere to fix one class of
node. Both are still `tune` parameters for SPSA.

**Amended 2026-11-29: SPSA's smaller reverse futility margin costs zugzwang.004 depth (S7.2).**
S7.2's tuned margins took `RfpMargin` from 80 to 72, with `RfpMaxDepth` still 8. Outside the
verification search, reverse futility now cuts more of the shallow nodes on the queen-up side, so
zugzwang.004 switches to Qxh4 at 20.8M nodes (depth 30) instead of about 1.1M. The null-move guard
is unchanged and still finds it: only the depth it needs has grown. The margins passed their gain
SPRT (OpenBench test 16, +7.8 ± 5.4 Elo), which is the judgment the S6.3 amendment left to SPSA, so
the smoke suite's budget for the position went from 5M to 25M rather than the margin back to 80.
The same margin makes the rook roller in `search`'s mate test need depth 5 instead of 4.

**Amended 2026-11-30: pawn correction history corrects the static evaluation search prunes on
(S4).** Each thread keeps a table per side to move, indexed by the pawn key's low 14 bits
(D-11's key). An entry is a weighted average of how far a search's score fell from the raw
evaluation at nodes with that pawn structure.
- **Training.** A node `depth` deep weighs `depth + 1` parts in 256, at most 16. The target is
  capped at ±64 cp.
- **Reading.** Main search and quiescence both add the entry to the net's evaluation before any
  pruning, stand-pat or `improving` reads it.
- **The table.** The transposition table keeps the raw evaluation, since the correction goes on
  learning.
- **Which nodes train.** Only finished nodes out of check whose best move is quiet (or that have
  none), with the score outside the mate and tablebase bands. A fail-high trains only if it is
  above the corrected evaluation, a fail-low only if below: anything else says nothing about the
  direction of the error.
- **Lifetime.** It lasts until `ucinewgame`, like history.

D-27's "no lazy evaluation" is untouched. The net is still evaluated in full, and the correction
is search state learned from search results, not a cached or partial evaluation.

`search`'s twofold test now runs with selectivity off at depth 6. Within the pruned search, the
correction learns that the line's draws sit far from its raw evaluations, which moves the
pruning along the line, and the test is about repetition, not pruning. WAC holds at 251/300.

**Amended 2026-11-30: S3 and S4 together move zugzwang.004 past its budget.** Each patch alone
solves it within 25M nodes. Merged, continuation history (S3) and pawn correction history (S4)
switch it to Qxh4 at 28.6M nodes (depth 32), and it holds through 146M. Both passed their gain
SPRTs at STC and LTC, so as with S7.2 the smoke budget moves rather than either patch: 25M →
35M.

**Amended 2026-11-30: a singular search that fails high above beta cuts the node (S6a,
multicut).** The singular search was asked one question: did any other move reach the singular
beta? A fail-high was discarded. It now also answers a second. When its score reaches the
node's own beta, a move other than the table move fails high even at `(depth − 1) / 2`, and the
table move is presumably at least as good. The node then returns that score at once:
- **Non-PV nodes only.** A PV node must return a principal variation, and the cut has none.
- **No store.** The cut goes back through no store, as null move's does (INVARIANT 13). The
  score came from a reduced search of the node without its best move, so it is no bound the
  table should keep.
- **Outside the mate and tablebase bands.** A mate found by the reduced search proves nothing
  about the node.

The extension itself is unchanged: +1 when the singular search fails low, nothing otherwise. WAC
solves 247/300 at 200k nodes, and the null-move suite still solves.

**Amended 2026-11-30: double extensions (S6b).** A table move whose singular search fails far
below the singular beta is not just better than the rest but much better. At a non-PV node it is
now searched two plies deeper instead of one:
- **How far.** More than `SeDoubleMargin` (20 cp) below the singular beta.
- **How often.** At most `SeDoubleLimit` (6) double extensions on one path from the root. The
  count is path state on the searcher. Each node sets its child's count before searching a
  move, the null move included, so it always describes the path being searched.
- **Not at PV nodes**, whose extensions stay at one ply.
- The `ply < 2 × root depth` guard still bounds every extended line.

WAC solves 247/300 at 200k nodes, and the null-move suite still solves.

**Amended 2026-11-30: singular extensions from depth 6 (S6d).** `SeMinDepth` goes from 8 to 6,
with `SeDepthMargin` unchanged at 3, so the table entry must be at least 3 deep. It is a
hand-picked value, judged by its own SPRT, not left to SPSA. `docs/sprt.md` says to keep depth
thresholds out of the next tune, since probabilistic rounding turns each perturbation into a
whole ply. It stacks on S6b: S6c, the negative extension, failed its STC and was dropped. WAC
solves 253/300 at 200k nodes, and the null-move suite still solves.

**Amended 2026-12-03: late moves are reduced more at expected cut nodes (search block patch 4).**
`negamax` is told whether its node is expected to fail high:
- **The rules.** A later move's first search is a cut node. A first move's child is one when its
  parent is neither a PV nor a cut node. The full-depth re-search after a reduced scout fails high
  expects the opposite of its node. The PVS re-search, the null move and its verification are never
  cut nodes, and a singular search inherits its node's expectation. On `bench`, expected cut nodes
  fail high 88% of the time, and expected all nodes 21%.
- **The reduction.** At an expected cut node, a late quiet move is searched `LmrCutNode` (2) plies
  shallower than the table says, within the same clamp. At 1, nodes on 1,000 real-game positions
  didn't fall (−0.3% ± 1.8%); at 2 they fell 2.2% ± 1.8%.

It passed STC (+5.4 ± 4.3, test 98) and LTC (+4.6 ± 3.7, test 99). WAC solves 258/300 at 200k
nodes. zugzwang.004 now needs 73.8M nodes, up from 28.6M, so its budget became 93M (D-42).

**Amended 2026-12-03: pruning reads whether the position is improving (search block patch 8).**
Each thread keeps its path's corrected static evaluations, with a mark for nodes in check.
- **The flag.** A node is *improving* when its static evaluation beats the same side's last one out
  of check: two plies up, or four if that node was in check. Unknown counts as not improving.
- **Reverse futility.** An improving node drops `RfpImproving` (1) ply of its margin, and always
  keeps one. A margin of zero hid a rook-ladder mate in 3 from the search's mate test.
- **Late move pruning.** A node that isn't improving keeps `LmpNotImproving` (67) percent of its
  move count.
- **Both or neither.** Alone, each failed its SPRT on 2026-11-30 (tests 37 and 46). Together they
  passed on the reverse futility half (tests 39 and 44), but never against `main`.

Nodes on 1,000 real-game positions at depth 11 fall 17.5% ± 2.2%. WAC solves 255/300 at 200k nodes,
and the null-move suite still solves.

## Rejected

- **Building selectivity alongside the baseline search** — faster to a strong-looking engine, and it
  makes every subsequent measurement meaningless, because there is no unpruned reference point to
  regress against.
- **Adding several techniques per SPRT** — cheaper in machine time, and it makes an Elo loss
  unattributable.

## Constrains

How much of the engine's strength is verifiable at all. D-41's harness must exist before the first
selectivity patch, which is why it sits earlier in the build order.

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

Perft is the first thing written after the board, **before any search**. Expose it as
**`go perft <depth>`** with divide — D-35's one sanctioned protocol extension, emitting no
`bestmove` (INVARIANT 32) — plus a thin **`examples/perft.rs`** CLI over the same library function.
`examples/` rather than a second package or a `src/` binary: INVARIANT 3's `std::io` grep is scoped
to `src/`, so a dev binary there needs no exemption, and D-5 warrants a package only for
dependencies the engine must not link, which perft has none of.

Keep a slow non-bulk unhashed run as the authoritative correctness mode, and **run it on D-7's
`RayWalk` backend** so no magic table participates in it. Enable D-10's `debug_assert!` recomputes
of every incremental field in these builds. A differential fuzzer compares
random legal playouts against D-7's permanently-kept classical ray-walk generator; python-chess
through the corpus tooling is the second opinion.

**Two differentials are required, not suggested**, and both gate the search rather than only perft:

1. **Legality (D-12).** *(Amended 2026-11-26: this now runs over D-43's position corpus, and
   `legal_destinations` is no longer required. See the amendment below. The rest of this item
   describes the `derived.db` version.)* Pseudo-legal generation with a lazy filter means perft applies the *same*
   filter the search applies — a bug in that filter agrees with itself and perft passes.
      `derived.db`'s `movegen` blob holds, per FEN, **one 512-byte array of 64 legal-move bitboards
   indexed by from-square**, merged across **both** colours — each occupied square's entry generated
   with the turn set to that piece's own colour. It is produced by **python-chess**, an independent
   implementation, and never exposed to Voyager's filter; a depth-1 differential against it is the
   independent legality check. (Corrected on both counts: the previous wording invited reading it as
   128 bitboards, and credited Stockfish, which produces `derived.db`'s `eval` table but not this
   one.)

   Voyager produces the non-mover's half through **`movegen::legal_destinations(&Position, Color)`**,
   which clones the position, sets the side to move and **clears the en-passant square**. Three
   things the corpus imposes on the match: the non-mover contributes **no** en-passant captures (in
   the flipped copy the EP square sits on the wrong rank, so python-chess emits none); castling
   appears as king-to-G1/C1, matching D-13; and the flipped clone can leave the *other* king
   capturable, which is harmless under pseudo-legal generation but is a state the search never
   produces — so any position-sanity `debug_assert!` must tolerate it.
2. **Evasions (D-20).** For every in-check position, evasions filtered by `is_legal` must be
   **set-equal** — not count-equal — to full generation filtered by `is_legal`.

**The gating is tiered.** Per push: the standard suite to depth 5, plus both differentials over a
fixed sample. Nightly or on demand: depth 6 and beyond, the full 200,000-position differentials, and
the slow non-bulk unhashed ray-walk-backed run.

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
- **A magic-backed authoritative run** — faster, and it lets a magic-table bug be self-consistent
  across every mode perft has.

## Why this was reopened

INDEX requires a stated reason to revisit a settled decision, "in practice an SPRT result (D-41) or a
profile (D-44), not an argument." Neither applies to either change here, and both are deliberate
bends of that rule, recorded so it is not quietly weakened — the allowance D-5 took for itself.

- **The entry point** was described as a `perft` binary, which D-5 contradicts ("the in-engine
  `perft` command … lives in `crates/voyager`"). One of the two had to give; the resolution keeps
  D-5's package rule intact and adds the CLI where it costs nothing.
- **The ray-walk-backed authoritative run** is new work this record did not previously require. It
  became available rather than merely desirable when D-7 was clarified to make the *generator*
  generic over its attack backend, and it closes a gap this record already worries about in a
  neighbouring form: perft can be self-consistent and still wrong. It is a strengthening of the gate,
  which is the direction this record errs in by design.

## Amendment 2026-11-26: the differentials after `derived.db`

`derived.db` was deleted (D-43, amended 2026-11-26). D-43 now names its replacement, the
**position corpus**: one row per position, carrying the exact set of legal moves python-chess gives
for the side to move. Rows come from real games and from random legal games. Both differentials
keep their substance — required, not suggested, and gating the search — and change shape:

1. **Legality.** Each row's set must equal Voyager's `generate` plus `is_legal` for that FEN, with
   no move missing and none extra. Only the side to move is checked, so
   **`movegen::legal_destinations` is no longer required**. Its only job was to produce the
   non-mover's half of the old colour-merged blob, through a colour-flipped clone in which the other
   king could be capturable: a state the search never produces, which every position-sanity check
   had to tolerate. The coverage that half added is bought back with rows, at no cost in oddity.
2. **Evasions.** Unchanged: set equality between evasions filtered by `is_legal` and full generation
   filtered by `is_legal`. Positions come from the corpus's in-check rows (at least 10% of rows by
   construction), and from the in-check positions the in-crate random-game fuzz reaches. It needs no
   oracle, because it compares Voyager with itself.

**Where it runs:** `crates/voyager/tests/position_corpus.rs`, an integration test reading a plain
text file, with no package. With no SQLite there is nothing the engine must not link, so D-5's rule
gives the harness no package, and D-5 is amended to drop `crates/voyager-perft`.

**The tiers keep their shape:**
- **Per push:** the committed 10,000-row sample runs in every `cargo test`, taking seconds.
- **Nightly:** the full 200,000-row corpus, rebuilt by `../training/position_corpus` and passed in
  through `VOYAGER_POSITION_CORPUS`.

Stated reason: the deletion D-43 records. Nothing about what these gates prove, or whether they
run, changes.

## Amendment 2026-11-27: where the tiers run

**The implementation (S1.12) fixes what the record left open.** The tiers themselves are
unchanged. Both run on GitHub Actions: per push in `ci.yml`, nightly in `nightly.yml`.
- **Per push** adds the lib's two ignored tests, the suite to depth 5 and the D1–D5 random-game
  fuzz, under `[profile.perft]`. Plain `cargo test` already ran T0 and both differentials over the
  committed sample.
- **Depth 6** means every suite case that has a depth-6 count, in bulk mode on the magics. That is
  six of the seven: `underpromo` stops at 5.
- **The authoritative run stays at depths 1–5.** At its 0.7 Mnps, depth 6 would take hours, and
  depth 6 is already covered in bulk mode. D-40 lists depth 6 and the authoritative run as separate
  nightly items, so this narrows neither.
- **The full corpus reaches the runner as a release asset**, gzipped and pinned by sha256 in the
  workflow, because it is built from local data and is too large to commit. Refreshing it is a new
  release plus a one-line change, made in the open.
- **A scheduled nightly is skipped when `main` hasn't moved since the last green one.** The runs are
  deterministic, so rerunning unchanged code checks nothing new. A failed nightly doesn't count, so
  a red `main` is rechecked every night.

Stated reason: S1.12 is the item this record's tiering assigns. Nothing about what the gates
prove changes.

## Constrains

Whether anything downstream can be trusted.

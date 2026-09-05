---
id: D-7
title: Sliding-piece attack generation
group: B
group_name: Board representation
hard_to_reverse: true
status: settled
decided: 2026-09-04
ratifies_existing_code: false
one_line: Classical ray-walk kept permanently as a perft oracle; fancy magic bitboards shipped; PEXT never default
depends_on:
  - D-2
  - D-6
  - D-8
constrains:
  - D-40
refs:
  - Magic_Bitboards.md
  - Best_Magics_so_far.md
  - Looking_for_Magics.md
  - Kindergarten_Bitboards.md
  - Hyperbola_Quintessence.md
  - Classical_Approach.md
  - Kogge-Stone_Algorithm.md
  - Space-Time_Tradeoff.md
---

## Decision

A **classical ray-walk** first, kept permanently as a perft oracle; **fancy magic bitboards** as the
shipped path; `PEXT` behind a compile-time feature that is never the default (see INVARIANTS). Magic
constants are **checked in as literals**, and the attack tables are built from them by `const fn` at
compile time (see CONSTANTS for the table size). An offline developer binary searches for magics; a
test re-verifies every checked-in constant against the ray-walk.

That searcher is **`crates/voyager/examples/magic_search.rs`**, not a package and not a `src/`
binary. It is the same placement D-40's perft CLI takes and for the same two reasons: D-5 warrants a
package only for dependencies the engine must not link, and this tool has none, while `examples/`
sits outside INVARIANT 3's `src/` grep so a tool that prints to stdout needs no exemption. Its PRNG
is a hand-rolled xorshift with a fixed seed rather than a `rand` dependency — the seed is what makes
the search itself rerunnable, which is the property that lets a reviewer regenerate the checked-in
literals instead of trusting them, and D-11 already establishes the fixed-seed pattern.

The two backends sit behind a **statically dispatched** `SlidingAttacks` trait, implemented by two
zero-sized types (`RayWalk`, `Magic`), and **the generator is generic over it**. The shipped path is
a `type Gen = Magic` alias, so no type parameter reaches search code and no call is dynamically
dispatched — this is monomorphization, not indirection. Amended: an earlier wording said only
"behind the same trait", which left both the dispatch and the depth of the genericity open.

## Why

- Magics are one multiply, one shift, and one load — the fastest common choice — and the ray-walk is
  trivially correct, so keeping both hands D-40 a differential oracle for free rather than as extra
  work.
- Making the **generator** generic rather than only the attack functions turns the oracle from an
  attack-function checker into a whole-generator checker: a magic-table bug can no longer be
  self-consistent, because D-40 can run its authoritative perft with no magic table participating.
  This is the counterpart to the problem D-12 creates and this record explicitly does _not_ solve —
  the ray-walk "validates attack generation, not legality" — so the two gates cover different
  failures and neither substitutes for the other.
- `PEXT` cannot be the default even though D-2's `x86-64-v3` baseline makes `_pext_u64`
  unconditionally available: it is microcoded and slow on AMD Zen 1–2, which are themselves v3
  parts, and the Zen 3 development machine would hide that regression.
- Searching for magics is too slow for const evaluation and must never happen at startup, so the
  constants are literals. Deriving the tables from them is cheap, deterministic const work, keeping
  the derived data out of both the repository and a build script.

## Rejected

- **`PEXT` as the shipped path** — fast on Intel and Zen 3+, microcoded on Zen 1–2.
- **Black-magic fixed-shift variants** — ≈692 KiB against ≈840 KiB; a memory optimization to measure
  later, not a starting point.
- **Kindergarten / hyperbola quintessence** — far smaller tables and better cache behavior for a few
  more operations per query; the right answer if the attack tables turn out to be the cache problem,
  which is a D-44 question.
- **Kogge-Stone fills** — branchless and computes many sliders at once, but suited to whole-board
  eval patterns rather than per-piece movegen.
- **Ray-walk as the shipped generator** — far too slow; retained as the oracle instead.
- **`build.rs` generation** — a build-time step in every dependent crate and slower cold builds, for
  no reproducibility gain over const evaluation.
- **Startup magic search** — non-deterministic startup cost and a moving `bench` baseline.
- **A `voyager-magics` package for the searcher** — the reflex under a workspace layout, and D-5's
  rule refuses it: the tool links nothing the engine must not, so it earns no package.
- **The searcher as a second `src/` binary** — would put a stdout-writing tool inside the tree
  INVARIANT 3 greps, buying an exemption for nothing `examples/` does not already give.
- **A `rand` dev-dependency for the search** — one line shorter than a hand-rolled xorshift, and it
  gives up a reproducible search unless the seed is pinned anyway.
- **The trait at the attack-function level only** — `RayWalk` and `Magic` implement it, the
  differential compares `rook_attacks` and `bishop_attacks` outputs, and the generator stays
  concrete. Cheaper, and no type parameter anywhere; rejected because it leaves the magic-backed
  generator checkable only through whichever attack calls it happens to make, which is exactly the
  self-consistency D-40 exists to break.
- **`dyn SlidingAttacks` at the call site** — a virtual call in the movegen inner loop, for a choice
  that is fixed at compile time.

## Why this was reopened

INDEX requires a stated reason to revisit a settled decision, "in practice an SPRT result (D-41) or a
profile (D-44), not an argument." Neither applies, and this is a deliberate bend of that rule,
recorded so it is not quietly weakened — the same allowance D-5 took for itself.

The reason is that the original wording was **ambiguous rather than wrong**: "behind the same trait"
does not say whether dispatch is static or dynamic, nor whether the trait reaches the generator or
stops at the attack functions. Both readings had to be resolved before S1.4 could be written, and the
resolution **widens** the only gate Stage 1 has rather than narrowing it. Nothing about the shipped
path changes: it is still fancy magics, still not `PEXT`, still one multiply, shift and load.

## Constrains

Movegen inner loops, attack-table memory footprint and cache profile, whether the optional `v4`
build can differ from the v3 baseline, and D-40's differential perft.

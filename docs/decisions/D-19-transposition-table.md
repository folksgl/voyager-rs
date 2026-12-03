---
id: D-19
title: Transposition table design
group: D
group_name: Search architecture
hard_to_reverse: true
status: settled
decided: 2026-09-04
departs_from_recommendation: true
ratifies_existing_code: false
amends:
- D-2
one_line: 16-byte entries, 4 per 64-byte bucket, lockless XOR implemented in safe Rust
depends_on:
- D-11
- D-12
- D-13
- D-16
- D-17
- D-26
- D-28
constrains:
- D-24
- D-22
- D-26
- D-14
- D-2
- D-39
obligations:
- movegen::is_pseudo_legal(&Position, Move)
refs:
- Transposition_Table.md
- Shared_Hash_Table.md
- Hash_Table.md
- Hash_Move.md
- Enhanced_Transposition_Cutoff.md
- Exact_Score.md
---

## Decision

16-byte entries in 4-entry buckets aligned to a 64-byte cache line (see CONSTANTS). Each entry is
`[AtomicU64; 2]`. One word is `data` — D-13's 16-bit packed move, a 16-bit score, a 16-bit static
evaluation, an 8-bit depth, and a packed generation-plus-bound byte, exactly 64 bits. The other is
`key ^ data`, carrying the **full** 64-bit key; it is the entry's verification word, and there is no
separate key-signature field, because there is no room for one and no need. Replacement within a
bucket scores by `depth + 2 * (age match)`. Mate scores are adjusted by ply on **both** store and
probe. The static eval is stored, not recomputed.

**The lockless-XOR scheme is implemented in safe Rust**, with `Relaxed` load and store on both words:
a torn read fails verification instead of returning a corrupt move. The bucket carries its own
alignment — `#[repr(align(64))] struct Bucket([AtomicU64; 8])`, which a bare `Vec<AtomicU64>` cannot
guarantee — and the table is an `Arc<Vec<Bucket>>`. It is the only *search data* shared between
threads (D-24); D-37's `AtomicBool` stop flag is control rather than data.

A probe requires a validator, **`movegen::is_pseudo_legal(&Position, Move)`** (built in S4.1)
— a free function in `movegen`, not a method on `Position`, because `Move` is a `movegen` type and a
`board` method taking one would invert D-5's one-way layering — applied
to every TT move before it is played, followed by the normal `is_legal` test (see INVARIANTS).

## Departure

Safe Rust departs from the recommendation, and the recommendation was inherited framing: lockless XOR
was listed as one of D-2's named unsafe-allowlist sites, which is correct for the C++ engines the
technique comes from — C++ has no cheap way to express "racy read, verified afterwards" without
undefined behaviour. Rust does. Two `AtomicU64` with `Relaxed` ordering give the same guarantee with
*defined* semantics, and on x86-64 a relaxed 64-bit atomic load or store lowers to a plain `mov`.
The unsafe version buys no performance and costs an allowlist entry plus a permanent audit surface.
**Accepted cost:** `AtomicU64` is not `Copy`, so the table cannot be a `[Entry; N]` and clearing on
`ucinewgame` is a loop of relaxed stores rather than a `memset` — and a large `Hash` allocation
zero-writes its pages on the way in, which is wanted anyway. This amends D-2's expected allowlist.

## Amendment

**Amended 2026-11-27: the bucket index is multiply-high.** The record says the table is indexed
by the key's low bits. That works only for a power-of-two bucket count, so a `Hash` value that
isn't a power of two (48 MiB, say) would quietly round down and waste up to half its memory.
The bucket for a key is instead the high half of `key × bucket_count`: one 64×64→128-bit
multiply and a shift, exact for any count. Nothing else changes. The full key is still folded
into the verification word. The aliasing argument below still holds, because thousands of keys
still share every bucket; they now share their high bits rather than their low ones.

The implementation (S4.4) also fixes what the record left open; the numbers are in CONSTANTS:
- the packed byte is a 6-bit generation and a 2-bit bound, where bound code 0 marks an empty
  slot, so a zeroed table holds nothing;
- depth is stored with an offset of 1, so quiescence can store depths 0 and −1;
- a store for a key already in the bucket overwrites that slot and keeps the stored move when
  the new result has none. A depth-guarded overwrite would be a later, SPRT-tested change
  (D-22), not a v1 choice;
- `hashfull` samples the first 1000 entries.

**Amended 2026-12-02: huge pages and a prefetch.** The buckets live in
`voyager_sys::CacheLines` rather than a `Vec<Bucket>`. They are the same 64-byte lines of
`AtomicU64`, zeroed:
- on Linux, on an anonymous mapping aligned to 2 MiB and advised `MADV_HUGEPAGE`, so the table
  needs one TLB entry per 2 MiB rather than one per 4 KiB page;
- elsewhere, an ordinary allocation aligned to a line.

Every page is still written as the table is built. The search prefetches the child's bucket right
after `make_move`, and after the null move, so the load overlaps the accumulator update and the
child's probe finds the line in cache. Entries, replacement, verification and the store site are
unchanged, and so is `bench`.

The reason is a profile. At `bench`'s 16 MiB, which fits in the development machine's 32 MiB L3,
the probe was 27% of search cycles: the L3 latency plus a TLB miss on most probes. Measured on
D-44's protocol against the parent commit:
- 1.213× at 16 MiB, 9 of 9 ABBA pairs faster, cycles −20%;
- of that, the prefetch alone gave 1.162×, and huge pages 1.070× on top of it;
- 1.224× at 256 MiB (`voyager bench 256`), 7 of 7 pairs. Part of that is the clear: `bench`
  clears the table before each of its 50 positions, and a flat line of eight words clears in
  fewer instructions than the old nested entries did.

The leaf crate is D-2's first allowlist member (INVARIANT 1).

**Amended 2026-12-03: the depth-guarded overwrite was tried and dropped** (search block patch 2). A
store for a key already in its bucket kept the old result when that result was from the same search
and more than a margin of plies deeper. It never reached an SPRT, because a local sweep gave it no
reason to:
- **The sweep.** 1,000 real-game positions at depth 11 and 16 MiB, the table cleared before each,
  margins 0–8 and 12 against the rule switched off.
- **The result.** Margins 1 to 4 searched 1.4–4.1% more nodes. The best, 5, searched 0.1% fewer,
  ± 0.9%. Applied to the main search's results alone, or to quiescence's alone, it was neutral or
  worse at every margin tried.
- **What it can't show.** The table never filled, and node counts aren't Elo.

A same-key store still always overwrites. The code is on the branch `p2-tt-depth-guard`.

## Why

- Verification is not optional: D-11 fixes the key at 64 bits and the table is indexed by its low
  bits, so unrelated positions land in the same bucket constantly. Folding the whole key into the
  entry catches that aliasing and a torn read at once, in one word and one comparison — a narrower
  signature would catch the aliasing and not the tearing, and would not fit besides.
- Storing the static eval is forced rather than chosen: D-22's reverse futility and several other
  heuristics read it at every node, and recomputing an evaluation to make a pruning decision defeats
  the pruning.
- Aging keeps a depth-preferred table from ossifying over a long game; `depth + 2 * (age match)` is
  the standard compromise that prefers deep entries without letting stale ones become permanent.
- **The `is_pseudo_legal` obligation is D-12's bill arriving.** Full-key verification makes a wrong
  hit rare rather than impossible: two positions that genuinely share a 64-bit key are
  indistinguishable to the table, and across billions of probes that stops being hypothetical. Under
  fully legal generation the search would catch it for free by checking membership in the generated
  list; under D-12 the search plays the TT move *before* generating anything, so it needs an explicit
  validator on the critical path of the very first search node.

## Rejected

- **A 16-bit key signature instead of the XOR word** — Stockfish's shape; cannot coexist with the XOR
  scheme here, since the payload fills `data` exactly and a signature narrow enough to fit would not
  catch a torn read.
- **Unsafe lockless XOR via `UnsafeCell` and raw pointers** — what C++ engines do; identical machine
  code, one more allowlist crate.
- **A plain non-atomic array for a single-threaded v1** — the simplest possible v1; makes Lazy SMP a
  change to the TT's type and every call site rather than to how threads are spawned, exactly the
  retrofit D-24 exists to prevent.
- **Always-replace** — trivial, discards depth that many threads paid for under D-24.
- **Two-tier (one depth-preferred plus one always-replace)** — reasonable, but a 4-entry bucket with
  an age-and-depth score subsumes it with one policy instead of two.
- **10-byte packed entries (Stockfish's shape)** — more entries per megabyte, at the cost of
  unaligned access and packing games that fight the atomic representation this decision depends on.

## Constrains

D-24's threading model, every D-22 heuristic that reads `staticEval`, `hashfull` reporting, D-26's
mate-score arithmetic and its exclusion of D-33's tablebase band from ply adjustment, D-2's expected
unsafe allowlist (amended above), and D-14's picker, whose first stage is the TT move gated by
`is_pseudo_legal`.

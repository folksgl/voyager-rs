# Stage 1 implementation recommendations

Design guidance for S1.1–S1.12, written before any of it was implemented. The **[done]** markers
were rechecked against the code on 2026-11-27, with S1.1–S1.11 complete. S1.12 (CI tiering) is
deferred. Each entry states the
recommendation, the Stage 1 item it serves, and the later-stage decision that shapes it — so a
reader can check the reasoning against source material rather than taking it on trust.

**This is not a decision record.** The 45 settled decisions live in `docs/decisions/`, and where
this file and a record disagree, the record wins. What is here is the layer below them: how to
express a settled decision in Rust so that the failure it exists to prevent becomes a compile error
rather than a silent bug.

**2026-11-26: superseded on three points by amended records.** `derived.db` was deleted, and D-43
now names a generated position corpus in its place. D-40 dropped `movegen::legal_destinations`,
which existed only to fill the old colour-merged blob. D-5 dropped `crates/voyager-perft`, whose only
warrant was `rusqlite`. Entries below that plan any of the three (1.9, 2.7 and the package note) are
history on those points. The legality differential is `crates/voyager/tests/position_corpus.rs`.

## How to read the status markers

| Marker        | Meaning                                                                                                                     |
| ------------- | --------------------------------------------------------------------------------------------------------------------------- |
| **[settled]** | Now recorded in `docs/decisions/`. Not a suggestion — implement it as written, and change the record first if you disagree. |
| **[done]**    | Already implemented.                                                                                                        |
| **[rec]**     | A recommendation with no record behind it. Judgement call; deviate with a reason.                                           |

Ten contradictions in the source material were resolved before this list was finalized (commit
"Resolve ten contradictions in the Stage 1 design record"). Two recommendations in the original
draft were **overridden** by those resolutions and are listed at the end under
[Superseded](#superseded-do-not-resurrect) — read that section, because both are the kind of idea
that looks obviously correct on rediscovery.

---

## 1. Domain modeling

### 1.1 Keep `Move(u16)` as storage; add a `MoveFlag` enum for dispatch only — [done]

**Stage 1:** S1.3 (`Move(u16)`, flag layout, `Move::NONE`).
**Future:** D-19 budgets 16 bits for the TT best-move field; D-21 notes killer and countermove
tables make "doubling the element size … real memory."

D-13 fixes the representation; this concerns the accessors. Expose `flag() -> MoveFlag`, a
`#[repr(u8)]` enum over the sixteen flag codes, so make/unmake dispatches through an exhaustive
`match`. Keep `is_capture()` and `is_promotion()` as the single-bit tests D-13 asks for — "D-21
evaluates them on every move it scores."

_Tradeoff:_ bare bit tests everywhere are simpler, and move a missed en-passant or castling arm from
a compile error to a perft mismatch at depth 4. Take the enum; the bit tests remain for the hot
predicates.

### 1.2 Give `Move` a total, panic-free decode path — [done]

**Stage 1:** S1.3.
**Constraint:** CLAUDE.md — "No `unwrap` outside `#[cfg(test)]`"; INVARIANT 1 — `forbid(unsafe_code)`.

`Square::new(u8) -> Option<Self>` is the right public API, but `Move::from()` and `Move::to()` decode
a 6-bit field that is total by construction, and there is no `unsafe` escape hatch to assert it. Add:

```rust
pub(crate) const fn Square::from_u6(bits: u8) -> Square   // masks with & 63
```

Total, no panic, no `unwrap`. Without it, S1.3 and S1.7 fill with `.expect()` or with
`Square::ALL[usize::from(i)]` indexing — which `position.rs` already does four times, and which
panics on a bug rather than containing it.

### 1.3 make/unmake is a linear `Undo` token — [done]

**Record:** D-9 (amended), D-10. **Stage 1:** S1.7.
**Future:** D-24 — "each thread needs its own `Position` **and** its own `StateInfo` stack";
INVARIANT 20 — no allocation in search.

```rust
fn make_move(&mut self, m: Move) -> Undo;          // #[must_use]
fn unmake_move(&mut self, m: Move, undo: Undo);
```

`Undo` carries castling rights, the en-passant square, the halfmove clock, the three Zobrist keys and
the captured piece. It derives **neither `Clone` nor `Copy`**, which is the point: unmaking twice
with the same token, or dropping an undo record without applying it, become unrepresentable rather
than merely wrong. D-9 already observes that "the inverse bugs make/unmake invites are silent."

Two consequences to hold onto:

- The recursion's own stack frame is the stack. Do not add a `Vec<StateInfo>` to `Position`.
- D-23's repetition key stack (S4.8) is a **separate** structure in `ThreadData`, and necessarily so
  — undo tokens stop at the search root, and repetition must see moves played before the search
  began. D-23 and D-24 were corrected to say this.

This paragraph originally said `Undo` would carry D-25's per-ply NNUE accumulator. It will not.
D-9's amendment explains why: `Undo` is pinned at 32 bytes or less, an accumulator is about a
kilobyte, and updating it needs the net's weights, which `movegen` cannot reach. The accumulator
stack lives in `ThreadData` (INVARIANT 25), and `Undo` never carries evaluation state.

### 1.4 Check and pin masks are a node-local `CheckInfo` value — [done]

**Record:** D-9 (amended), D-10. **Stage 1:** S1.8.

```rust
struct CheckInfo { checkers: Bitboard, pinned: Bitboard, /* pin rays */ }

fn CheckInfo::compute(&Position, Color) -> CheckInfo;
fn generate(&Position, &CheckInfo, &mut MoveList);        // evasions iff checkers nonempty
fn is_legal(&Position, &CheckInfo, Move) -> bool;
```

They are recomputed per node (D-10) and are **not** in the undo record — recomputed state has no
inverse to apply. Two things this buys, both worth preserving if the signatures get refactored:

- `is_legal` cannot be called without the masks it reads, so D-12's "the cheap legality test reads
  exactly the masks constrained generation would have read" is enforced by the signature.
- INVARIANT 12's evasion set-equality obligation gets **one** dispatch site. Keep the raw
  `generate_evasions` and `generate_all` reachable (`pub(crate)`, re-exported for the harness) —
  otherwise S1.11's differential cannot be written from outside the crate at all.

### 1.5 Three distinct key newtypes, not three `u64`s — [done]

**Stage 1:** S1.2 (main, pawn and material keys).
**Future:** D-19 indexes the TT by the main key; D-27's pawn hash (S5.5) by the pawn key, where
INVARIANT 25 makes a mix-up produce "wrong evaluations only where the key collides with a different
piece placement."

`Key(u64)`, `PawnKey(u64)`, `MaterialKey(u64)`. Zero runtime cost, and it makes the S4.4/S5.5 mix-up
a compile error — at the point where D-11 has already accepted the cost of carrying a key nothing
yet reads, "so that make/unmake is not reopened twice."

### 1.6 Move `CastlingRights` to its own module and add the 64-entry update mask — [done]

**Stage 1:** S1.7 (castling rights are irreversible state).
**Future:** D-13 encodes castling king-to-G1/C1; D-3 excluded Chess960, so the home squares are
constants.

make/unmake wants `rights &= CASTLING_MASK[from] & CASTLING_MASK[to]` — the standard table that
handles king moves, rook moves **and rook captures** in one AND, and the classic source of a missed
case when written as branches. Build it with `const fn` and test it against a runtime re-derivation
(see 3.3).

Note D-5's file tree is explicitly **illustrative**, so `board/castling.rs` is a suggestion rather
than a mandate — but the mask table wants a home and `position.rs` is already 377 lines.

### 1.7 Named square constants and `Square::flip_rank()` — [done]

**Stage 1:** S1.1 (`Position::startpos`), S1.5, S1.7.
**Future:** S5.2 / D-28 — `mirror()` "must also swap castling rights between sides and flip the en
passant square"; INVARIANT 26.

`Square::ALL[usize::from(4)]` for e1 is unreviewable in exactly the way D-8 says a bare `<<8` is:
"a raw `<<8` is unreviewable, `north(bb)` is not." Add `Square::A1 … H8` and
`const fn flip_rank(self) -> Square` (`self.0 ^ 56`).

`flip_rank` earns its place three times over — colour-mirrored tables, D-28's mirror, and pawn
direction handling. Free at S1.1; a retrofit across call sites at S5.2.

### 1.8 `Bitboard` iterates; its field is private — [done]

**Stage 1:** S1.1 (`pop_lsb` and iteration).
**Constraint:** INVARIANT 7, INVARIANT 8.

The field is now private behind `bits()` / `from_bits()`, with a CI grep for bare direction shifts
covering the multi-square offsets (6, 7, 8, 9, 10, 15, 17). The ±1 east/west shifts cannot be matched
without unacceptable false positives and stay review-enforced — that gap is real, know about it.

S1.1 added `impl Iterator for Bitboard` with `Item = Square` (pop-lsb-as-next), so
`for sq in position.pieces(us, Knight)` works and the accumulator stays in a register. `pop_lsb`
remains the explicit primitive underneath, and `board::position::first_square` is gone.

### 1.9 Generation reads `side_to_move()`; the corpus differential flips a clone — [settled]

**Record:** D-40 (amended). **Stage 1:** S1.8, S1.11.

Do **not** thread a `Color` parameter through the generator. The differential's need for the
non-mover's move sets is served entirely by one function:

```rust
pub fn legal_destinations(&Position, Color) -> [Bitboard; 64]
```

which clones the position, sets the side to move, and **clears the en-passant square**. The cost
lands in the test path, where a clone per corpus row is irrelevant, instead of in the hottest
signature in the engine.

Three matching rules the corpus imposes, all recorded in D-40 and D-43:

- The non-mover contributes **no** en-passant captures — in python-chess's flipped copy the EP square
  sits on the wrong rank, so it emits none.
- Castling appears as king-to-G1/C1, matching D-13.
- The flipped clone can leave the _other_ king capturable. Harmless under pseudo-legal generation,
  but it is a state the search never produces, so any position-sanity `debug_assert!` must tolerate
  it (see 3.2).

### 1.10 `MoveList` holds moves only in Stage 1 — [done]

**Stage 1:** S1.8 ("fixed per-ply arrays", D-15).
**Future:** D-15's parallel `[i32; 256]` score array; D-14's byte-identical picker.

D-15 puts the score array "inside the move picker", which does not exist until S4.9. Stage 1 wants
`{ moves: [Move; 256], len: usize }` — 512 B per ply rather than 1,536 B, which matters for S1.10's
deep non-bulk mode before any `ThreadData` exists to hold it. Add the scores when S4.7 needs them.

Give it `as_slice()`: INVARIANT 12's set comparison becomes a two-line test with one.

### 1.11 Do not reach for typestate on `Position` — [rec]

A `Position<InCheck>` / `Position<Quiet>` parameter is the tempting Rust flourish and it is wrong
here: make/unmake mutates one `Position` in place (D-9), so the state parameter would have to change
on every ply, on a value D-24 also shares by `&mut` down a recursion. `CheckInfo` as a passed value
(1.4) buys the same guarantee without touching `Position`'s type.

Reserve linear typing for `Undo`, where the value genuinely is consumed exactly once.

---

## 2. Module and crate boundaries

### 2.1 Dev binaries go in `examples/` — [done]

**Record:** D-5, D-7, D-40, CLAUDE.md. **Stage 1:** S1.6 (magic searcher), S1.10 (perft CLI).

`crates/voyager/examples/magic_search.rs` and `crates/voyager/examples/perft.rs`. Not packages —
D-5 warrants one only for "dependencies the engine must not link", and neither tool has any. Not
`src/` binaries — `examples/` sits outside INVARIANT 3's `std::io` grep, so a tool whose job is
writing to stdout needs no exemption.

The magic searcher's PRNG is a **hand-rolled fixed-seed xorshift**, not a `rand` dependency. The seed
is what makes the search rerunnable, which is the property that lets a reviewer regenerate the
checked-in literals rather than trust them.

`crates/voyager-perft` (S1.11) was once the one warranted package in Stage 1, for `rusqlite`. It was
dropped with `derived.db` (D-5, amended 2026-11-26). Two more examples followed in stage 3: D-44's
`timing.rs` and D-41's `sprt.rs`.

### 2.2 `Move` in `movegen`; position-aware parsing in `uci` — [done]

**Record:** D-38 (amended), D-19, INVARIANT 15. **Stage 1:** S1.3.

- `movegen::moves` — `Move`, `MoveFlag`, `Move::NONE`, and `Display`/`FromStr` for the **pure
  spelling** (`e2e4`, `e7e8q`), which is unambiguous from the 16 bits alone under D-13.
- `uci::command` — **position-aware** resolution: `e1g1` → castling flag, `e5d6` → en-passant flag.
  It sits beside its only caller (S2.1). As built, it is `uci::resolve`, which matches the token
  against the generated legal moves (D-38).
- `notation` — FEN and EPD only. This is what keeps it a leaf codec over `board` per INVARIANT 3.

The layering consequence, which is the actual reason for the split: `Move` is a `movegen` type, so
`Position::is_pseudo_legal(Move)` would make `board` depend on `movegen`. It is
**`movegen::is_pseudo_legal(&Position, Move)`**, a free function. INVARIANT 15, D-19, BUILD_ORDER's
obligations list and S4.1 were all corrected to this spelling.

### 2.3 `is_legal` lives in `movegen/legality.rs` — [done]

**Record:** D-5's tree, C2 resolution. **Stage 1:** S1.8. **Future:** S4.1.

`is_legal` and `is_pseudo_legal` are the two halves of INVARIANT 15 and belong in one file with one
test module. D-12's departure makes this the most correctness-critical code in the engine — "perft
applies the _same_ filter the search applies, so a filter bug agrees with itself and perft still
passes." One file, one differential, one place to look. No performance cost: intra-crate calls
inline unconditionally (INVARIANT 4).

### 2.4 Confine the `pext` cfg to `movegen::magic` — [done]

**Constraint:** INVARIANT 2; CLAUDE.md — "features are declared once … There is no feature chain to
forward."

`movegen::magic` exposes `pub(crate) fn rook_attacks(Square, Bitboard)` and `bishop_attacks(…)`.
Both `#[cfg]` arms live inside that module; no `#[cfg]` appears in `generate`, `evasions` or
`legality`. That is what makes INVARIANT 2's "needs a magic-bitboard comparison before it ships" a
one-module diff rather than a crate-wide audit.

### 2.5 The generator is generic over the attack backend — [done]

**Record:** D-7 (amended), D-40 (amended). **Stage 1:** S1.4, S1.6, S1.10.

A `SlidingAttacks` trait, **statically dispatched**, implemented by two zero-sized types (`RayWalk`,
`Magic`). The generator is generic over it; the shipped path is a `type Gen = Magic` alias, so no
type parameter reaches search code and no call is virtual.

The payoff is D-40's authoritative run: slow, non-bulk, unhashed **and ray-walk-backed**, so no magic
table participates in it. That turns D-7's permanently-kept oracle from an attack-function checker
into a whole-generator checker — a magic-table bug can no longer be self-consistent. Note this does
_not_ address D-12's legality problem; the two gates cover different failures and neither substitutes
for the other.

Keep the type parameter out of `search`. If it starts leaking upward, the alias is being bypassed.

### 2.6 perft: `go perft <depth>` plus a CLI over one library function — [done]

**Record:** D-35 (amended), D-40 (amended), INVARIANT 32. **Stage 1:** S1.10.

`go perft <depth>` is D-35's **one** sanctioned protocol extension, and it emits **no `bestmove`** —
INVARIANT 32 carries an explicit carve-out for it, because it otherwise requires exactly one
`bestmove` after every `go`. `examples/perft.rs` wraps the same library function for CI ergonomics.

Put the library function at crate level (`src/perft.rs`), not inside `movegen/`: it is a driver over
movegen and the structural sibling of D-39's `bench` (S4.10), which D-5's tree places the same way.

**As built (S1.10), this placement was not followed:** perft lives in `movegen/perft.rs`, beside
the generator it checks, and is re-exported from `movegen`. The `bench` list is the crate-level
`src/bench.rs`.

### 2.7 The public surface `voyager-perft` needs — [rec, partly settled]

**Constraint:** INVARIANT 8 — "the public surface is the read accessors, so nothing outside the
crate can desynchronize the redundant representation."

`voyager-perft` is the engine's first external consumer and will pull on the API. Design S1.8 to
this list rather than discovering it at S1.11:

- `notation::fen::parse` — exists;
- `perft(&mut Position, depth) -> u64` and a divide variant;
- `movegen::legal_destinations(&Position, Color) -> [Bitboard; 64]` — **[settled]**, now a
  carried-forward obligation in BUILD_ORDER;
- `generate_evasions` / `generate_all` reachable for INVARIANT 12's set-equality check.

All read-only or move-consuming. No mutator escapes.

### 2.8 Deliberately not built in Stage 1 — [rec]

No `Board` or `MoveGenerator` trait abstraction (D-5's rejected list; nothing consumes it). No picker
— D-14: "Staged from the start … builds the stateful stage machine before perft can validate
anything it produces." No score array, no `ThreadData`, no packed `[u8; 64]` mailbox (D-6, parked on
D-44).

D-25's accumulator stack needs nothing from Stage 1: it lives in `ThreadData` (S5.4), not in
`Undo` (see 1.3).

---

## 3. Rust idioms and best practices

### 3.1 Movegen is infallible; the codec is the only fallible Stage 1 surface — [rec]

**Constraint:** CLAUDE.md — "`thiserror` enums in the library, `anyhow` only in `src/main.rs`."

`generate`, `is_legal`, `make_move`, `attacks` and `perft` return values, never `Result`. The single
new error type in Stage 1 is `MoveParseError` for 2.2's codec, modelled on the existing
`notation::fen::error` module.

Resist making `make_move` fallible on an illegal move: under D-12 the caller has already filtered,
and a `Result` there puts a branch in the hottest loop in the engine to express a caller bug. A
`debug_assert!` is the right instrument.

### 3.2 One `assert_consistent()`, not scattered `debug_assert!`s — [done]

**Constraint:** INVARIANT 8 — "Every incrementally maintained field carries a `debug_assert!` that
recomputes it from scratch, enabled in perft and test builds."
**Future:** D-10's PST accumulator and D-25's NNUE accumulator land in the same place later.

```rust
#[cfg(debug_assertions)]
fn Position::assert_consistent(&self)   // bitboards vs mailbox, 3 keys, material counts
```

Called at the tail of `make_move` and `unmake_move`. One function to extend when a new incremental
field arrives, and one thing for S1.10's authoritative mode to enable. Scattered asserts drift out of
sync with the field list.

**It must not assert that the position is reachable or sane.** Per 1.9, `legal_destinations` builds
a flipped clone in which the non-moving king can be capturable, and that clone is generated from.

### 3.3 Every `const fn` table gets a runtime re-derivation test — [rec]

**Stage 1:** S1.6 states this for magics; S1.2's Zobrist tables and S1.4's leaper tables have the
same shape.
**Constraint:** D-7, D-11 — no build script, no checked-in derived data.

Generalize the S1.6 pattern: a `const fn` builder and an independent runtime builder, compared in a
test. `const fn` bodies cannot use iterators and come out as index-`while` loops — as
`position.rs`'s `king_attack_table()` already is — which makes them different enough from the runtime
version that the comparison is meaningful rather than tautological.

### 3.4 Static-assert the CONSTANTS.md layout numbers — [done]

```rust
const _: () = assert!(size_of::<Move>() == 2);
const _: () = assert!(size_of::<Option<Piece>>() == 2);
const _: () = assert!(size_of::<[Option<Piece>; 64]>() == 128);
```

CONSTANTS.md's "2 bytes | Mailbox element, `Option<Piece>` via a `PieceKind` niche — 128 B, two cache
lines" is prose that nothing checks. Three lines make it a build failure if `Piece` ever grows a
field — the failure that would silently double the mailbox to four cache lines. The same pattern
serves `Bucket` at S4.4 (16-byte entries, 64-byte buckets).

### 3.5 Do not sprinkle `#[inline]` — [rec]

**Constraint:** INVARIANT 4 — LTO "is **not** what makes the engine's hot calls inline — under D-5
those are intra-crate and inline unconditionally"; D-44 owns every speed question.

Hints buy nothing the intra-crate inliner does not already do, and `#[inline(always)]` on a large
generator function can hurt. Ship Stage 1 with none, and add them only where a profile says so.

### 3.6 Out-parameters for move lists; one `&mut Position` down the recursion — [rec]

**Constraint:** D-15 — no allocation in search; D-9 — a single mutated `Position`.

`fn generate(&Position, &CheckInfo, list: &mut MoveList)` rather than returning by value. Perft's
recursion then holds one `&mut Position` and one `MoveList` per frame, which is exactly D-15's
per-ply model.

Keep `Position: Clone` — S5.2's `mirror()`, the test harness, D-24's per-thread copies and now 1.9's
`legal_destinations` all need it. But no clone should appear inside `movegen` or `search`: a stray
`.clone()` in the hot path is invisible in review and catastrophic in a profile. Worth a CI grep in
the style of the two that already exist.

### 3.7 Doc examples are external consumers — do not widen visibility for them — [rec]

**Constraint:** CLAUDE.md — doctests compile as `voyager::…`; `missing_docs = "warn"`.

Movegen internals are `pub(crate)`: they need doc comments but cannot carry a runnable doctest. Write
runnable examples only for the 2.7 surface and use `#[cfg(test)]` module tests for everything else.

The failure to avoid is marking `generate` `pub` so its doctest compiles — that is INVARIANT 8's
encapsulation traded away for a documentation example.

### 3.8 Iterate `PieceKind::ALL`, not `from_index(i).unwrap()` — [rec]

The existing `index()` / `from_index()` pairs are correct and tested. Table loops in S1.2 and S1.4
will be tempted into `from_index(i).unwrap()`. `PieceKind::ALL` and `Color::ALL` iteration is the
same code shape with no `unwrap`, and needs no `#[cfg(test)]` carve-out from CLAUDE.md's rule.

---

## Superseded — do not resurrect

Both of these appeared in the original review and were **overridden** by the decisions that followed.
They are recorded here because each looks obviously correct on rediscovery, and re-adopting either
silently would undo a deliberate call.

### Parameterizing the generator by `Color`

The original recommendation was to have every generation function take an explicit `Color` rather
than reading `side_to_move()`, so the S1.11 differential could ask for the non-mover's moves
directly.

**Rejected** in favour of 1.9's flipped clone. The differential is a test obligation, and threading a
colour parameter through `generate`, `is_legal` and `CheckInfo` makes every search call site pass
`pos.side_to_move()` forever, and doubles the ways a caller can get it wrong by pairing the wrong
`CheckInfo` with a colour. The cost belongs in the test path. See D-40's amended first differential.

### Putting the position-aware move codec in `notation`

The original recommendation split the codec with pure spelling in `movegen::moves` and position-aware
resolution in `notation::algebraic`.

**Rejected**: it requires `notation` to depend on `movegen`, which costs an amendment to INVARIANT
3's layering rule — the one structural rule D-5 was reopened to establish. Position-aware resolution
went to `uci::command` instead, beside its only caller, and `notation` stays a leaf over `board`
handling FEN and EPD only. See 2.2 and D-38.

---

## Two things worth knowing that are not recommendations

**The legality oracle is python-chess, not Stockfish.** `build_derived.py`'s `static_rows` is
"everything derivable without the engine"; Stockfish produces `derived.db`'s `eval` table only. D-12
and D-40 said otherwise and were corrected. This makes the oracle _more_ independent than the records
claimed, which is the direction that helps.

**Two blocker edges were missing from BUILD_STATUS and are now present.** S1.7 depends on S1.1,
because INVARIANT 9 gates the en-passant Zobrist key on a pseudo-legal EP capture existing, and that
test needs pawn shifts. S2.1 depends on S1.8, because `position … moves` resolves tokens by
generation (D-38, amended). `status.py --check` validates that a _done_ item's blockers are done, so
it structurally cannot catch a _missing_ edge — if you find another, fix the table rather than
working around it.

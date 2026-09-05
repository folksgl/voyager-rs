---
id: D-38
title: Notation and position I/O surface
group: G
group_name: Interface, I/O, and observability
hard_to_reverse: false
status: settled
decided: 2026-09-04
ratifies_existing_code: true
one_line: Read and write FEN, read EPD, emit UCI long algebraic coordinate moves only
depends_on:
- D-3
- D-23
- D-35
constrains:
- D-42
refs:
- Forsyth-Edwards_Notation.md
- Extended_Position_Description.md
- Algebraic_Chess_Notation.md
- Portable_Game_Notation.md
---

## Decision

Read and write **FEN**; read **EPD** with operations for D-42's suite runner; emit **UCI long
algebraic coordinate moves** only. This ratifies `notation::fen`, which already does FEN and EPD through
a hand-written DFA. Per D-3 the castling field is the standard `KQkq` form — no X-FEN, no
Shredder-FEN — and castling moves emit `e1g1` / `e1c1`, never the `e1h1` king-takes-rook form. SAN is
a debug convenience and never appears on the protocol path (see INVARIANTS).

**Incoming move tokens are resolved by generation.** Each token on `position … moves` is matched
against the position's generated moves on from-square, to-square and promotion piece; a token that
matches nothing is rejected and reported as `info string`, never reconstructed from board rules and
played anyway.

**Where the two halves live.** `Move` and its *pure spelling* codec — `Display` and `FromStr` over
D-13's 16 bits, which are unambiguous on their own — are `movegen::moves`. *Position-aware*
resolution is `uci::command`, beside its only caller. `notation` handles FEN and EPD only, which is
what keeps it a leaf codec over `board` (INVARIANT 3) rather than a consumer of `movegen`.

## Why

- FEN is mandatory, EPD is what test suites are distributed in, and coordinate notation is what UCI
  requires.
- SAN is the only one with a real pull toward the protocol path — far more readable in a log — and it
  is also ambiguous to generate without full move-generation context, which makes it a source of bugs
  in exactly the code that reports what the engine did.
- The castling emission rule is worth stating explicitly because both forms appear in the wild and
  GUIs disagree about which they accept.
- Resolving incoming tokens by generation rather than from board rules means the castling and
  en-passant flags come out of the generator, so there is no second implementation of those rules to
  keep in sync with it. A divergence between two such implementations is exactly the class D-12
  already makes hard to catch, and it would corrupt the position silently — the harness at D-41
  would then measure a corrupt game with nothing reported. The cost is nil: this runs once per GUI
  message, not per node.

## Rejected

- **PGN reading** — needed only if the engine ever consumes games, which it does not.
- **SAN on the protocol path** — readable, ambiguous, and not what UCI asks for.
- **X-FEN or Shredder-FEN castling** — required for Chess960, which D-3 excluded.

## Constrains

D-42's tooling and GUI compatibility.

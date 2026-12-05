# Forsyth–Edwards Notation (FEN) — Specification

Source: https://en.wikipedia.org/wiki/Forsyth%E2%80%93Edwards_Notation
(adapted from Wikipedia, licensed [CC BY-SA 4.0](https://creativecommons.org/licenses/by-sa/4.0/);
this document is under the same licence)

This document is written as an implementable specification: every rule below is
stated so that a validator can decide it from the input string alone, or from the
board obtained by parsing the input string.

---

## 1. Overview

A **FEN record** is a single line of ASCII text that describes one chess position
completely enough to restart a game from it. It is a snapshot: it carries no move
history, so it cannot express threefold repetition or draw offers (see §8).

A FEN record contains exactly **six fields**, separated by a single ASCII space
(`0x20`), in this fixed order:

| # | Field | Example |
|---|-------------------------|-----------|
| 1 | Piece placement data | `rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR` |
| 2 | Active color | `w` |
| 3 | Castling availability | `KQkq` |
| 4 | En passant target square| `-` |
| 5 | Halfmove clock | `0` |
| 6 | Fullmove number | `1` |

Starting position:

```
rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1
```

**Character set.** The record uses only these ASCII characters:
`pnbrqkPNBRQK`, `12345678`, `/`, `-`, `w`, `b`, decimal digits `0`–`9`, and the
space separator. Any other byte (including tabs, CR, LF, or non-ASCII) makes the
record invalid.

---

## 2. Field 1 — Piece placement data

Describes the board contents, **rank 8 first, down to rank 1**; within each rank,
**file a first, through file h**.

Rules:

1. The field consists of exactly **8 rank descriptions** separated by exactly
   **7 forward slashes** (`/`). Empty rank descriptions are invalid (no `//`,
   no leading or trailing `/`).
2. Each rank description is a non-empty sequence of:
   - **Piece letters** — one square each:
     | Piece  | White | Black |
     |--------|-------|-------|
     | Pawn   | `P`   | `p`   |
     | Knight | `N`   | `n`   |
     | Bishop | `B`   | `b`   |
     | Rook   | `R`   | `r`   |
     | Queen  | `Q`   | `q`   |
     | King   | `K`   | `k`   |
     (Uppercase = White, lowercase = Black.)
   - **Digits `1`–`8`** — that many consecutive empty squares. `0` is never valid
     here, and `9` or higher cannot appear as a single digit.
3. The squares described by each rank must total **exactly 8**: the sum of all
   digits plus the count of piece letters in that rank equals 8. Fewer or more is
   invalid.
4. **Two digits must not be adjacent.** Empty runs are maximal, so `44` and `26`
   are invalid where `8` is the only correct encoding of an empty rank.

---

## 3. Field 2 — Active color

Exactly one character: `w` (White to move) or `b` (Black to move). Uppercase
`W`/`B` is invalid.

---

## 4. Field 3 — Castling availability

Indicates which castlings remain *potentially* legal, ignoring whether the move is
playable right now (pieces in between, king in check, etc.).

1. Either the single character `-` (no side may castle), **or** a non-empty
   subset of `KQkq`.
2. The letters must appear in the canonical order **`K`, `Q`, `k`, `q`** and each
   at most once. `Qk`, `Kq`, `KQkq` are valid; `qK`, `KK`, `kKQq` are not.
3. Meaning: `K` White kingside, `Q` White queenside, `k` Black kingside,
   `q` Black queenside.
4. Maximum length is 4 characters.

---

## 5. Field 4 — En passant target square

The square a pawn **passed over** on the immediately preceding move (not the
pawn's own square, and not the capturing pawn's square).

1. Either `-`, **or** a two-character square in algebraic notation: a file letter
   `a`–`h` followed by a rank digit.
2. The rank digit is fully determined by the active color (field 2):
   - active color `w` → the last move was Black's double pawn push → rank must be **`6`**.
   - active color `b` → the last move was White's double pawn push → rank must be **`3`**.
   Any other rank digit is invalid.
3. **Two conventions exist**; a validator should pick one and document it:
   - *Classic (original FEN):* the square is recorded after **every** double pawn
     push, regardless of whether any enemy pawn can actually capture en passant.
   - *Updated/strict:* the square is recorded **only** when an en passant capture
     is actually available to the side to move.
   A permissive validator accepts both; a strict validator additionally applies
   rule S6 in §9.

---

## 6. Field 5 — Halfmove clock

The number of halfmoves (plies) since the last capture or pawn advance, used for
the fifty-move rule.

1. A sequence of one or more decimal digits (`0`–`9`), value ≥ 0.
2. No sign, no `+`/`-`, no decimal point, no whitespace.
3. Leading zeros (`00`, `007`) are non-canonical; a strict validator rejects any
   leading zero unless the field is exactly `0`.
4. Recommended semantic bound: the value should not exceed a plausible maximum;
   values > 150 are practically impossible under the fifty-move rule and may be
   rejected in strict mode.

---

## 7. Field 6 — Fullmove number

The number of the full move. It starts at **1** and is incremented after Black's
move.

1. A sequence of one or more decimal digits with value **≥ 1**. `0` is invalid.
2. No sign, no leading zeros in strict mode.

---

## 8. Scope notes and variants (out of scope for core validation)

- **EPD (Extended Position Description)** — a related format used to record extra
  information FEN cannot express (threefold repetition state, draw offers,
  operations/annotations). A 4-field, EPD-style truncation (placement, color,
  castling, en passant, with the two clock fields omitted) is common in the wild.
  It is **not** valid FEN; accept it only behind an explicit "allow truncated"
  option, defaulting the halfmove clock to `0` and the fullmove number to `1`.
- **Shredder-FEN** — for Chess960; replaces field 3 with the file letters of the
  rooks' starting files (e.g. `AHah` in place of `KQkq`), resolving ambiguity when
  both rooks sit on the same side of the king.
- **X-FEN** — an alternative Chess960 encoding with better backward compatibility
  than Shredder-FEN, at the cost of extra complexity.

A standard-chess validator implementing §§2–7 must **reject** Shredder-FEN and
X-FEN castling fields, since they use characters outside `KQkq-`.

---

## 9. Validation algorithm

Given an input string `S`:

### Stage A — Syntactic rules (required)

- **A1.** `S` contains only permitted ASCII characters (§1); no leading or trailing
  whitespace; no embedded CR/LF/TAB.
- **A2.** Splitting `S` on the single space character yields exactly **6** non-empty
  fields. Runs of consecutive spaces (which would produce empty fields) are invalid.
- **A3.** Field 1 satisfies §2 rules 1–4.
- **A4.** Field 2 satisfies §3.
- **A5.** Field 3 satisfies §4.
- **A6.** Field 4 satisfies §5 rules 1–2 (rank digit cross-checked against field 2).
- **A7.** Field 5 satisfies §6.
- **A8.** Field 6 satisfies §7.

If all of A1–A8 hold, `S` is **well-formed FEN**.

### Stage B — Semantic / position-legality rules (recommended; strict mode)

Applied to the board obtained by parsing field 1. These are decidable from the
parsed position and are what separates a well-formed record from a reachable
chess position.

- **S1.** Exactly one `K` and exactly one `k` on the board.
- **S2.** No pawn (`P` or `p`) on rank 1 or rank 8.
- **S3.** At most 8 pawns per side; at most 16 pieces per side total.
- **S4.** The side **not** to move must not be in check (otherwise the previous
  move was illegal). Equivalently: the side to move may not be able to capture the
  enemy king.
- **S5.** Castling rights must be consistent with the board:
  - `K` requires a white king on `e1` and a white rook on `h1`;
  - `Q` requires a white king on `e1` and a white rook on `a1`;
  - `k` requires a black king on `e8` and a black rook on `h8`;
  - `q` requires a black king on `e8` and a black rook on `a8`.
- **S6.** If field 4 is not `-`, the en passant square must be consistent:
  - the target square itself is empty;
  - the square the pushing pawn started from (same file, rank 7 when the target
    rank is 6; same file, rank 2 when the target rank is 3) is empty;
  - the square directly "in front" of it (same file, rank 5 when target rank is 6;
    rank 4 when target rank is 3) holds an enemy pawn of the side that just moved
    (a black pawn when the target rank is 6, a white pawn when it is 3).
  - *Strict-convention only:* additionally require that at least one friendly pawn
    of the side to move stands on a square adjacent (by file) to that enemy pawn,
    on the same rank, so the capture is actually available.
- **S7.** If the halfmove clock is non-zero, the en passant field must be `-`
  (an en passant target implies the previous move was a pawn advance, which resets
  the clock to 0).
- **S8.** *Advisory:* fewer kings-adjacent-to-kings — the two kings must not stand
  on adjacent squares.

Failing a Stage B rule means the string is well-formed but does not describe a
legal chess position; implementations should report which rule failed.

---

## 10. Grammar (ABNF-style)

```abnf
fen              = placement SP active-color SP castling SP en-passant SP
                   halfmove SP fullmove

placement        = rank 7( "/" rank )          ; each rank must total 8 squares
rank             = 1*8( piece / digit )        ; no two adjacent digits
piece            = "P" / "N" / "B" / "R" / "Q" / "K"
                 / "p" / "n" / "b" / "r" / "q" / "k"
digit            = "1" / "2" / "3" / "4" / "5" / "6" / "7" / "8"

active-color     = "w" / "b"

castling         = "-" / castling-rights
castling-rights  = [ "K" ] [ "Q" ] [ "k" ] [ "q" ]   ; at least one present

en-passant       = "-" / ( file ep-rank )
file             = "a" / "b" / "c" / "d" / "e" / "f" / "g" / "h"
ep-rank          = "3" / "6"                    ; "6" iff active-color = "w"
                                                ; "3" iff active-color = "b"

halfmove         = 1*DIGIT                      ; >= 0, no leading zeros
fullmove         = 1*DIGIT                      ; >= 1, no leading zeros

SP               = %x20                         ; exactly one space
```

Constraints that ABNF cannot express and that the validator must enforce
separately: the per-rank square total of 8, the "no two adjacent digits" rule, the
castling-letter ordering/uniqueness, the en-passant rank/active-color agreement,
and all of Stage B.

---

## 11. Examples

### Valid

| FEN | Notes |
|---|---|
| `rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1` | Starting position |
| `rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq e3 0 1` | After `1. e4` — en passant target `e3`, Black to move |
| `rnbqkbnr/pp1ppppp/8/2p5/4P3/8/PPPP1PPP/RNBQKBNR w KQkq c6 0 2` | After `1. e4 c5` — target `c6`, White to move, fullmove now 2 |
| `rnbqkbnr/pp1ppppp/8/2p5/4P3/5N2/PPPP1PPP/RNBQKB1R b KQkq - 1 2` | After `2. Nf3` — halfmove clock 1, no en passant |
| `8/8/8/4k3/8/8/4K3/8 w - - 0 1` | Bare kings; no castling rights |

### Invalid

| FEN | Violates |
|---|---|
| `rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq -` | A2 — only 4 fields |
| `rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBN w KQkq - 0 1` | A3/§2.3 — last rank sums to 7 |
| `rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNRR w KQkq - 0 1` | A3/§2.3 — last rank sums to 9 |
| `rnbqkbnr/pppppppp/44/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1` | A3/§2.4 — adjacent digits |
| `rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP w KQkq - 0 1` | A3/§2.1 — only 7 ranks |
| `rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR x KQkq - 0 1` | A4 — active color not `w`/`b` |
| `rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkqK - 0 1` | A5/§4.2 — repeated right |
| `rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w qkQK - 0 1` | A5/§4.2 — wrong order |
| `rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq e6 0 1` | A6/§5.2 — rank 6 with Black to move |
| `rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq j3 0 1` | A6/§5.1 — file out of range |
| `rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - -1 1` | A7/§6.2 — negative halfmove clock |
| `rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 0` | A8/§7.1 — fullmove number below 1 |
| `rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQ1BNR w KQkq - 0 1` | S1 — no white king |
| `Pnbqkbnr/pppppppp/8/8/8/8/1PPPPPPP/RNBQKBNR w KQkq - 0 1` | S2 — white pawn on rank 8 |
| `rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq e3 5 3` | S7 — en passant target with non-zero halfmove clock |
| `8/8/8/4k3/8/8/4K3/8 w KQkq - 0 1` | S5 — castling rights without king/rook on home squares |

---

## 12. Implementation notes

- Validate in the order A1 → A8 → S1 → S8 and report the **first** failing rule;
  this makes error messages actionable and keeps the parser cheap for the common
  rejection cases.
- Parse field 1 into a 64-entry board array as part of A3; Stage B then costs
  almost nothing beyond an attack test for S4.
- Expose the strictness knobs explicitly: leading zeros (§6.3, §7.2), the
  en-passant convention (§5.3 / S6), the truncated 4-field form (§8), and whether
  Stage B runs at all.

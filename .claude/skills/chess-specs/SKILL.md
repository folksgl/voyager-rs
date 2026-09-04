---
name: chess-specs
description: Points at the vendored FEN and UCI specifications in docs/ and says which one settles which question. Use before writing or reviewing any FEN parsing, UCI command or response handling, castling-rights, en passant, move-clock, or protocol-token code — the specs are the authority, not recall.
---

# Vendored chess specifications

Two specs are vendored at the repository root. They are the authority for this project;
protocol and notation details recalled from memory are frequently subtly wrong, and the
failure mode is a GUI that silently rejects the engine.

Read the relevant file before writing or reviewing the code, not after.

## `docs/uci.md` — Universal Chess Interface

Settles: exact token spelling; which responses `uci` requires and in what order; the
`position [startpos | fen <fen>] moves ...` grammar; `go` parameter names and units
(`wtime`/`btime`/`movestogo`/`depth`/`nodes`/`movetime`/`infinite`); `info` field names and
which are mandatory; `bestmove [ponder]` form; `setoption` and the `option` declaration
syntax; long-algebraic move encoding, including castling as a king move (`e1g1`) and
promotion suffixes (`e7e8q`); and the rule that unknown input is ignored rather than an
error.

## `docs/fen.md` — Forsyth-Edwards Notation

Settles: the six fields and their order; rank order (8 to 1) and the run-length digits;
active-color token; castling-rights spelling and the `-` placeholder; the en passant target
square — the square *behind* the pawn that just moved two, written whether or not a capture
is actually available; halfmove clock reset conditions; and fullmove counter increment.

## How to use them

Quote the specific line when a decision turns on it, in the code comment or the test name.
Where the spec is ambiguous or silent — it is, in places — say so explicitly and record the
choice made, rather than presenting the guess as specified.

---
id: D-35
title: Protocol
group: G
group_name: Interface, I/O, and observability
hard_to_reverse: false
status: settled
decided: 2026-09-04
ratifies_existing_code: true
one_line: UCI only, minimum surface first, ratifying the existing `uci` codec
depends_on:
- D-41
constrains:
- D-36
- D-37
- D-38
- D-39
- D-41
refs:
- UCI.md
- Chess_Engine_Communication_Protocol.md
- Protocols.md
- Sequential_Probability_Ratio_Test.md
---

## Decision

**UCI only**, ratifying what the `uci` module already is. The minimum surface comes first — `uci`,
`isready`, `ucinewgame`, `position startpos [moves …]`, `position fen <fen> [moves …]`,
`go wtime … btime … winc … binc …`, `quit` — then `stop`, `ponderhit`, and `setoption` immediately
after.

**One extension is sanctioned, and only one: `go perft <depth>`** (D-40). It is not a search: it
emits no `bestmove`, which is the explicit carve-out in INVARIANT 32, and no GUI ever sends it.
Anything else outside the UCI command set is not accepted.

## Why

- UCI is what every GUI and every SPRT harness speaks — cutechess-cli, fast-chess, and OpenBench all
  require it and none require anything else.
- The minimum set is small enough that a testable engine is reachable early, which matters because
  D-41's harness cannot run against anything less and every later decision is measured through it.

## Rejected

- **CECP / XBoard** — still used by some GUIs and for variant play, and it puts more game state in
  the engine for no testing benefit.
- **Both, auto-detected from the first input line** — extra surface area, two state machines, and no
  harness that needs the second one.
- **A bare `perft <depth>` top-level command** — invents a command rather than extending one, and a
  GUI sends neither, so the extension surface is the same size for strictly less protocol fit.
- **A second binary for perft instead of a command** — D-5's package rule does not warrant a package
  for a tool with no foreign dependencies, and D-40 wants perft reachable from the running engine.

## Why this was reopened

INDEX requires a stated reason to revisit a settled decision, "in practice an SPRT result (D-41) or a
profile (D-44), not an argument." Neither applies, and this is a deliberate bend of that rule,
recorded so it is not quietly weakened — the allowance D-5 took for itself.

The reason is that **"UCI only" as written left D-40 nowhere to land.** D-40 requires perft to be
reachable from the running engine, and this record's surface has no room for it, so the conflict had
to be resolved in one direction or the other. Sanctioning exactly one extension, on an existing
command, is the narrowest resolution available: the alternative readings either invent a top-level
command or push perft into a second binary that D-5 forbids.

## Amendment 2026-12-01: `genfens` is a process argument, not a command

OpenBench's DATAGEN client runs the engine as `voyager "genfens N seed S book None" quit`
(`Client/genfens.py` at `8b53673`) and reads `info string genfens <FEN>` lines from it (D-39's
2026-12-01 amendment, D-29's self-play data). Like `voyager bench`, that is a separate invocation
that never reads stdin. The UCI surface is unchanged: no command is added, `go perft` remains the
only extension, and a `genfens` line sent over UCI is ignored like any unknown line.

## Constrains

How soon the engine can be tested at all, and everything else in this group.

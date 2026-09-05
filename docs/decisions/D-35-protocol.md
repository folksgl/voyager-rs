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

## Constrains

How soon the engine can be tested at all, and everything else in this group.

---
id: D-42
title: Test suites as secondary signals
group: H
group_name: Testing and development process
hard_to_reverse: false
status: settled
decided: 2026-09-04
ratifies_existing_code: false
one_line: WAC and null-move positions as CI smoke tests, Silent but Deadly for Texel; no suite overrides an SPRT
depends_on:
- D-20
- D-22
- D-38
- D-41
constrains:
- D-29
refs:
- Test-Positions.md
- Win_at_Chess.md
- Strategic_Test_Suite.md
- Silent_but_Deadly.md
- Bratko-Kopec_Test.md
- Eigenmann_Rapid_Engine_Test.md
- Null_Move_Test-Positions.md
- Lasker-Reichhelm_Position.md
---

## Decision

Win at Chess and the null-move test positions run as fast smoke tests in CI; Silent but Deadly
supplies quiet positions for D-29's Texel tuning. **No suite result may override an SPRT verdict.**

## Why

- Suites detect regressions fast and cheaply — a WAC pass rate that falls off a cliff finds a broken
  search in seconds, where an SPRT would take hours.
- What they do not do is measure playing strength, and the failure mode is well-documented:
  suite-chasing quietly replaces real testing, because the feedback is immediate and the number
  moves. Writing the subordination rule down is the whole decision.
- The null-move positions earn their place specifically as the zugzwang check on D-22's null-move
  guard — a class of bug that costs games and that no general suite isolates.
- Silent but Deadly is the quiet-position source for Texel, and D-29 cannot run its first pass until
  D-20's quiescence search exists; the alternative to a pre-quiet suite is running each position
  through qsearch and tuning the leaf.

## Rejected

- **Suites as a primary strength metric** — immediate feedback, no statistical validity.
- **A larger CI suite set (STS, Bratko-Kopec, ERET, Nolot)** — broader coverage at the cost of CI
  time, and they are available on demand without being gates.

## Constrains

Little, provided the subordination rule is written down — which is why it is.

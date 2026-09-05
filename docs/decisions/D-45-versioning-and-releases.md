---
id: D-45
title: Versioning, releases, and rating lists
group: H
group_name: Testing and development process
hard_to_reverse: false
status: settled
decided: 2026-09-04
ratifies_existing_code: false
one_line: Release when accumulated SPRT gain exceeds ~30 Elo; ship per-arch binaries plus source; submit to CCRL/CEGT
depends_on:
- D-2
- D-4
- D-32
- D-34
- D-39
- D-41
constrains:
- D-33
- D-4
refs:
- Playing_Strength.md
- Engine_Testing.md
- Match_Statistics.md
---

## Decision

Semantic-ish versioning with a release cut whenever accumulated SPRT gain over the last release
exceeds roughly 30 Elo. Ship per-architecture binaries — the `v3` baseline and an optional `v4`, per
D-2 — plus source. Submit to CCRL/CEGT once past a first stable release.

## Why

- Releasing on every SPRT-passing patch produces version noise that means nothing to anyone outside
  the project; ~30 Elo is a gap a human opponent would notice and a rating list can resolve.
- External rating matters more than it appears to: self-play Elo systematically overstates gains
  against other opponents, so an external list is the only measurement in the project not biased by
  Voyager playing itself.
- **This entry is what makes Voyager a distributed work**, which gives D-4's license its teeth and
  made D-33's tablebase choice a real constraint rather than a preference. A GPL-3.0 dependency would
  force these released binaries to GPL-3.0 — and since rating-list submission requires distributable
  binaries, there is no configuration in which Voyager avoids the question by not shipping.
- Rating lists also require stable, reproducible, book-free binaries — which D-32, D-34 and D-39
  already guarantee, for their own reasons.

## Rejected

- **A version per merged patch** — perfect traceability, meaningless externally.
- **Periodic time-based releases** — predictable, and decoupled from whether anything improved.
- **Source-only distribution** — no per-arch build matrix to maintain, and it excludes Voyager from
  external rating entirely.
- **Never submitting for external rating** — avoids the comparison, and leaves progress measured only
  against Voyager's own past.

## Constrains

Whether progress is measured against Voyager's own past only.

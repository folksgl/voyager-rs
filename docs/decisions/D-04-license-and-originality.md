---
id: D-4
title: License and originality policy
group: A
group_name: Project frame
hard_to_reverse: false
status: settled
decided: 2026-09-04
amended_by:
- D-25
ratifies_existing_code: true
one_line: MIT (dual MIT OR Apache-2.0 until 1.2.0), with a written read-and-reimplement rule
depends_on:
- D-45
constrains:
- D-25
- D-29
- D-45
- D-33
- D-43
refs:
- Getting_Started.md
---

## Decision

**MIT** (amended 2026-12-08; it was MIT OR Apache-2.0 until then), plus a written
originality rule:

- Algorithms and ideas may be read from any engine and **reimplemented** from the wiki description
  or from first principles.
- **Never copied:** source code, magic tables, tuned parameter sets, opening books, and neural nets.
- The provenance of any net, book, or tuned parameter set that ships is recorded in-repo. For the
  net (amended 2026-10-02 by D-25), a provenance file is committed beside the net file. It names the
  source project and commit, the training data's origin, the net's license, and the file's hash.
  The inference crate it ships with must be licensed compatibly with MIT.
- The vendored Stockfish binary under `test-chess-positions/stockfish/` is **GPLv3** and is a
  **test fixture only** — never linked into Voyager, never bundled with a release (see INVARIANTS).

**Amended 2026-12-08: MIT only.** The author chose a single licence over the dual one, so
`Cargo.toml` says `license = "MIT"`, the repository holds one `LICENSE` file, and release archives
ship it in place of `LICENSE-MIT` and `LICENSE-APACHE`. Releases up to 1.2.0 stay available under
MIT OR Apache-2.0, as they were published. The embedded net and `voyager-nnue` are MIT OR Apache-2.0
(`PROVENANCE.json`), which is compatible: Voyager uses them under MIT. The reasoning below is
unchanged, since MIT is as permissive as the dual licence.

## Why

- Permissive licensing keeps the engine usable by anyone, but it is only honest if no GPL-derived
  artifact ever enters the tree.
- The community treats clones as a serious offense; "read and reimplement" is the line that keeps
  the distinction clear and checkable.

## Rejected

- **GPLv3** — Stockfish-compatible, and the only license under which a Stockfish-derived NNUE
  trainer output could be used; rejected because permissive licensing keeps the engine usable by
  anyone.
- **Never-read** — needlessly strict; the wiki exists to be read.
- **Free copying** — produces a clone, which the community treats as a serious offense.

## Constrains

Stockfish-lineage NNUE nets and trainer outputs are **not** usable (D-25, D-29). Voyager's net comes
from its author's own separate net project, under the provenance rule above. Determines what may be distributed at
all (D-45).

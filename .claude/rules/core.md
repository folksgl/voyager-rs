---
paths:
  - "crates/core/**/*.rs"
---

# voyager-core

- **No dependencies. Ever.** Not on other `voyager-*` crates, not on third-party crates.
  This is the single constraint that keeps the workspace dep graph acyclic; if a type here
  seems to need `thiserror` or a sibling crate, the type belongs in the sibling instead.
- This is the vocabulary crate: `Color`, `Piece`, `Square`, and the other small types every
  other crate speaks in. New shared types land here rather than becoming a cross-crate dep.
- Types should be `Copy` where the representation allows, and derive the full obvious set
  (`Debug, Clone, Copy, PartialEq, Eq, Hash`) so downstream crates aren't blocked by a
  missing impl.
- `missing_docs` is a workspace lint: every public item, enum variant, and struct field
  needs a doc comment.
- Errors here are `thiserror` enums. No `anyhow` — that is `crates/engine` only.

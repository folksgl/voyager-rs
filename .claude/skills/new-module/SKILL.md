---
name: new-module
description: Add a module to crates/voyager to project convention — the layering check, mod declaration, module doc, and the README row. Also decides the rarer case where a new workspace *package* is warranted instead. Use when adding a module or a package to this workspace.
disable-model-invocation: true
---

# Add a module (or, rarely, a package)

## 0. Module or package?

Almost always a module. D-5 settled that the engine is one crate: board state, move
generation, evaluation and search are one optimization domain, and a crate boundary between
them would force `Position`'s mutators public and make LTO load-bearing for inlining.

A new **package** under `crates/` is warranted by exactly one thing: **it needs dependencies
the engine must not link.** Today nothing does. The one once planned, `crates/voyager-tuner`
(D-29's SPSA driver), was dropped: SPSA runs on OpenBench, with `tools/openbench-aws/ob tune` (D-5,
amended 2026-11-28).

D-40's differential harness was once planned as a second (`crates/voyager-perft`, for `rusqlite`).
It was dropped with `derived.db`: it now reads a plain-text corpus from an integration test in
`crates/voyager` (D-5, amended 2026-11-26).

"It feels like its own thing" is not a reason. "It would be nice to test in isolation" is not
one either — a `#[cfg(test)] mod tests` inside the module can reach private state that an
external crate never could. If you are about to create a package, say which dependency the
engine must not link, and if you cannot name one, make it a module.

The rest of this skill is the module path. For a package, follow `crates/voyager/Cargo.toml`
as the template (inherit every field with `x.workspace = true`, `[lints] workspace = true`),
add it to `[workspace.dependencies]` with both `path` and `version`, and give it
`voyager.workspace = true`.

## 1. Check the layering first

Modules layer one way and acyclically (INVARIANT 3):

```
board <- movegen <- eval <- search <- control
notation, uci      (codecs; uci::resolve reads movegen, per D-38)
main.rs -> control
```

Before writing anything, state which existing modules the new one will use and confirm none
of them would need to reach back into it. If a shared type is the reason two modules want
each other, that type goes in `board` — which depends on nothing above it. Nothing in the
library may reach into `src/main.rs`.

## 2. Declare it

Add `pub mod <name>;` to `crates/voyager/src/lib.rs`, in the layering order the list above
uses, and create either `src/<name>.rs` or `src/<name>/mod.rs`. Prefer a directory once the
module has more than one file.

Use `pub(crate)` by default and `pub` only for what a tool package or an integration test
genuinely needs. This is the whole point of the single-crate layout — see `Position`, whose
public surface is its read accessors and nothing else.

## 3. Module doc

Start with a `//!` doc — `missing_docs` is a workspace warn-level lint and the module root
counts. Say what the module owns and what it deliberately does not, and where it sits in the
layering, in the style of `src/board/mod.rs` or `src/uci/mod.rs`. If a vendored spec governs
it, name the file (`docs/fen.md`, `docs/uci.md`). If a decision record governs it, cite the
D-number.

## 4. Features

Do **not** add a Cargo feature for a new module. `pext` and `tune` are declared once in
`crates/voyager/Cargo.toml` and used as `#[cfg(feature = ...)]` anywhere in the crate; that
is the whole benefit of one package. A new feature needs a decision record.

## 5. README.md and rules

Add a row to the module map table in `README.md`, and update the ASCII layering diagram if
the shape changed. If the module has binding rules or a governing spec, add a
`.claude/rules/<name>.md` with a `paths:` glob of `crates/voyager/src/<name>/**/*.rs` — the
glob is what loads it, so get it right or the file is dead weight.

## 6. Verify

```sh
cargo check -p voyager --all-features
cargo doc --no-deps -p voyager   # read the new module's public surface; demote what leaks
```

---
name: new-crate
description: Scaffold a new voyager-* library crate in the workspace to project convention — manifest with inherited workspace fields, lib.rs with crate docs, root [workspace.dependencies] entry, and the README crate-map row. Use when adding a crate to this workspace.
disable-model-invocation: true
---

# Add a workspace crate

Scaffold `crates/<name>` as `voyager-<name>`. Takes the short name (`movegen`, `eval`),
not the `voyager-` prefixed one.

## 1. Check the dep graph first

The workspace graph is acyclic by construction and must stay that way:

```
core <- bitboard <- fen
  ^
  \--- uci
engine -> { core, bitboard, fen, uci }
```

Before writing anything, state which existing crates the new one will depend on and confirm
none of them would need to depend back on it. If a shared type is the reason two crates want
each other, that type goes in `voyager-core` instead — `voyager-core` itself takes no
dependencies at all. Nothing may depend on `crates/engine`.

## 2. `crates/<name>/Cargo.toml`

Every field except `name`, `description`, and `[dependencies]` is inherited:

```toml
[package]
name = "voyager-<name>"
description = "<one line, ends with a period>"
version.workspace = true
edition.workspace = true
rust-version.workspace = true
license.workspace = true
repository.workspace = true
authors.workspace = true

[lints]
workspace = true

[dependencies]
voyager-core.workspace = true
thiserror.workspace = true
```

Drop `[dependencies]` entirely if there are none. Never spell out a version, edition, or
lint config here.

## 3. `crates/<name>/src/lib.rs`

Start with a `//!` module doc — `missing_docs` is a workspace warn-level lint, and the crate
root counts. Say what the crate owns and what it deliberately does not, in the style of
`crates/uci/src/lib.rs`. If a vendored spec governs it, name the file (`docs/fen.md`).

## 4. Root `Cargo.toml`

Add to `[workspace.dependencies]`, keeping the existing dependency-order grouping:

```toml
voyager-<name> = { path = "crates/<name>", version = "0.1.0" }
```

Both `path` and `version` — `path` alone breaks `cargo publish`. `members = ["crates/*"]`
already picks the directory up, so there is no members list to edit.

## 5. README.md

Add a row to the crate map table and, if the new crate changes the shape of the graph,
update the ASCII diagram below it.

## 6. Verify

```sh
cargo metadata --no-deps --format-version 1 | grep voyager-<name>
```

Then let the hooks run the fmt/clippy/test loop — don't invoke it by hand.

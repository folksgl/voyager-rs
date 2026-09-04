# Voyager

A UCI chess engine: a Cargo workspace of `voyager-*` libraries plus the `voyager` binary.
See README.md for the crate map.

## Invariants

- The dep graph is acyclic and one-way: `voyager-core` has **no dependencies**, and nothing
  depends on `crates/engine`. New shared types go in `core`, not into cross-crate deps.
- `crates/engine` is the only crate that owns I/O.

Per-crate rules — what each crate may and may not do, and which vendored spec governs it —
live in `.claude/rules/` and load when you open a file in that crate.

## Conventions

- Version, edition, deps, and lints are inherited from the root manifest: new crates use `x.workspace = true` and `[lints] workspace = true`. Add internal crates to `[workspace.dependencies]` with both `path` and `version` so publishing works.
- `unsafe_code = "forbid"`, `missing_docs = "warn"`, `clippy::pedantic = "warn"` are workspace-wide — every public item needs a doc comment.
- Errors: `thiserror` enums in libraries, `anyhow` only in `crates/engine`. No `unwrap` outside `#[cfg(test)]`.
- Specs are vendored in `docs/fen.md` and `docs/uci.md` — consult them rather than recalling the protocol.

## Verify

```sh
cargo fmt --all && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace
printf 'uci\nisready\nquit\n' | cargo run -q -p voyager   # end-to-end protocol check
```

Hooks in `.claude/settings.json` run this automatically: package-scoped
`cargo clippy` after each batch of edits, and the full sequence above as a `Stop` gate.
Don't invoke them by hand — you'd pay for the same run twice.

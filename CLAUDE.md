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
cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace
printf 'uci\nisready\nquit\n' | cargo run -q -p voyager   # end-to-end protocol check
```

Hooks in `.claude/settings.json` run this automatically: package-scoped `cargo clippy`
after each batch of edits, the full sequence above as a `Stop` gate, and a re-injection
of the invariants above after a compaction. Don't invoke them by hand — you'd pay for
the same run twice. The hooks build under `CARGO_TARGET_DIR=target/claude`, so a manual
`cargo` command uses a different target dir and will recompile from scratch.

## Benchmarks

```sh
cargo bench -p voyager-fen           # criterion; `--` args go to the criterion harness
```

A new bench target needs `harness = false` in its `[[bench]]` section, or criterion's
CLI args collide with libtest's.

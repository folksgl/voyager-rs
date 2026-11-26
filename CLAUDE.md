# Voyager

A UCI chess engine: **one crate**, `crates/voyager`, with a lib target and the `voyager` bin
target. See README.md for the module map.

## Invariants

- Modules layer one way and acyclically: `board` depends on nothing above it, `movegen` on
  `board`, `eval` on both, `search` on all three, and `control` (game state, options, the search
  lifecycle) on everything. `notation` and `uci` are codecs. `uci::resolve` reads `movegen`
  (D-38).
- Unbuilt pieces are inert stubs with their final signatures, marked `STUB(Sx.y)` with the
  item that replaces them. `grep -rn 'STUB(S' crates/voyager/src` lists them. Replace the
  body and keep the signature.
- `src/main.rs` is the **only** place that owns I/O. `std::io` appears nowhere else under
  `src/`; CI greps for it.
- `Position`'s bitboards and mailbox are private to `board::position`. Construction and
  mutation (`empty`, `put`, the setters, the legality checks) are `pub(crate)` — the public API
  is the read accessors. This is what the single-crate layout buys; don't give it back.
- A new **package** is warranted only by dependencies the engine must not link — that means
  D-40's SQLite perft harness and D-29's tuner, and nothing else. A developer tool that links
  nothing forbidden is an **example** (`crates/voyager/examples/`, outside the `src/` I/O grep):
  D-40's perft CLI and D-7's magic searcher. A new **module** is the answer to everything else.

Per-module rules — what each may and may not do, and which vendored spec governs it — live in
`.claude/rules/` and load when you open a file in that module. The `paths:` glob is what loads
them and fails **silently** when files move — after any rename, check every glob still matches.

The 45 settled design decisions live in `docs/decisions/`: `INDEX.md` names them, `INVARIANTS.md`
lists the rules code must obey, `CONSTANTS.md` the fixed numbers, `BUILD_ORDER.md` why the stages
come in the order they do, and `BUILD_STATUS.md` where the work has actually got to — ask it with
`python3 docs/decisions/status.py --ready` rather than reading prose. One record per decision holds the reasoning and the alternatives that lost. A decision there is
settled — reopening one needs a stated reason (an SPRT result or a profile) and an amendment to its
record in the same change. `INDEX.md` is generated: after editing any record run
`python3 docs/decisions/build_index.py` (`--check` validates frontmatter, cross-references, and wiki
refs without writing).

The parent `chess/` is not a git repo — nothing there is recoverable, so move rather than delete.
Its other git repos are `nnue/` (the net and the `voyager-nnue` crate) and `papers/nnue-pytorch/`.
The position databases the decision records cite (`derived.db`, `chess_analysis.db`) no longer
exist; see D-43's amendment before relying on them.

## Conventions

- Version, edition, deps, and lints are inherited from the root manifest: a new tool package uses `x.workspace = true` and `[lints] workspace = true`, and goes in `[workspace.dependencies]` with both `path` and `version` so publishing works.
- Cargo features (`pext`, `tune`) are declared once, in `crates/voyager/Cargo.toml`, and used as `#[cfg(feature = ...)]`. There is no feature chain to forward.
- `unsafe_code = "forbid"`, `missing_docs = "warn"`, `clippy::pedantic = "warn"` are workspace-wide — every public item needs a doc comment.
- Errors: `thiserror` enums in the library, `anyhow` only in `src/main.rs`. No `unwrap` outside `#[cfg(test)]`.
- Specs are vendored in `docs/fen.md` and `docs/uci.md` — consult them rather than recalling the protocol.
- Chess Programming Wiki pages (a curated subset) are in `../reference/`. The `chess-wiki` skill indexes them; consult it rather than recalling engine techniques.
- Doc examples compile as an **external** consumer: write `voyager::notation::fen::parse`, never `crate::`. Ordinary code in the same file uses `crate::`/`super::`.

## Verify

```sh
cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace
printf 'uci\nisready\nquit\n' | cargo run -q -p voyager   # end-to-end protocol check
```

Hooks in `.claude/settings.json` run this automatically: `cargo clippy -p voyager`
after each batch of edits, the full sequence above as a `Stop` gate, and a re-injection
of the invariants above after a compaction. Don't invoke them by hand — you'd pay for
the same run twice. The hooks build under `CARGO_TARGET_DIR=target/claude`, so a manual
`cargo` command uses a different target dir and will recompile from scratch. That path is
**relative** — always run `cargo` from the repo root, or it writes a stray `target/` into
whatever directory you're in.

```sh
cargo doc --no-deps -p voyager   # rustdoc warnings; audit the public surface
```

Not run by the hooks, and it catches what they can't: broken or redundant intra-doc links,
and anything that leaked into the public API (read `board/struct.Position.html` — it should
list read accessors only).

## Benchmarks

```sh
cargo bench -p voyager               # criterion; `--` args go to the criterion harness
```

A new bench target needs `harness = false` in its `[[bench]]` section, or criterion's
CLI args collide with libtest's.

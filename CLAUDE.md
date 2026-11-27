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
  D-29's tuner, and nothing else (D-40's SQLite perft harness was dropped with `derived.db`; D-5,
  amended 2026-11-26). A developer tool that links
  nothing forbidden is an **example** (`crates/voyager/examples/`, outside the `src/` I/O grep):
  D-40's perft CLI, D-7's magic searcher, D-44's timing harness and D-41's SPRT driver. A new
  **module** is the answer to everything else.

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
exist. D-43's amendment names their replacement, the **position corpus**: real-game and
random-playout positions with python-chess's legal moves, built by `../training/position_corpus`.
Its 10,000-row sample is `crates/voyager/tests/data/position-corpus.tsv`, checked by
`tests/position_corpus.rs`. Rebuild it rather than editing it.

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

- To check a `go` by hand, build first and pipe into `target/release/voyager`, with a `sleep` before `quit`. Through `cargo run`, the build uses up the sleep, and the buffered `quit` stops the search after depth 1.
- A fresh build floods test output with `magic.rs` "constant evaluation is taking a long time" warnings. Read the results with `| grep -E "^test |panicked|test result"`.

Hooks in `.claude/settings.json` run most of this automatically: `cargo fmt --all` then
`cargo clippy -p voyager --all-targets -- -D warnings` (filtered to one line per diagnostic)
after each batch of edits that touches a `.rs` file under
`crates/voyager`, the fmt/clippy/test line above as a `Stop` gate, and a re-injection of
the invariants above after a compaction. The protocol check is not hooked; run it after
changing `main.rs`, `control` or `uci`. Don't invoke them by hand — you'd pay for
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
`main` never runs. `[lib]` and `[[bin]]` set `bench = false`, so `-- --save-baseline X`
reaches criterion and isn't rejected by libtest's argument parser as "Unrecognized option".
Keep it that way. Record each baseline in `docs/benchmarks.md`.

Criterion gotchas (verified against the criterion 0.8.2 source and cargo 1.100; the
`CRITERION_HOME` lookup and the baseline flags are unchanged since 0.5.1):

- **Compare two revisions with a worktree.** Never stash, and never check out over the working tree:
  ```sh
  git worktree add --detach .worktrees/bench-old <rev>    # copy the bench in if it differs at <rev>
  (export CRITERION_HOME="$PWD/target/criterion"; cd .worktrees/bench-old &&
     cargo bench -p voyager --bench <name> -- --save-baseline old)
  git worktree remove --force .worktrees/bench-old
  cargo bench -p voyager --bench <name> -- --baseline old
  ```
  `CRITERION_HOME` puts the old run's results where the comparing run looks: `target/criterion`,
  or `$CARGO_TARGET_DIR/criterion` if that is set. The build dirs stay separate. **Never share
  `CARGO_TARGET_DIR` between the two checkouts.** Cargo names artifacts relative to the
  workspace root and checks freshness by mtime, so the main tree reuses the worktree's old
  binary and the "after" run silently re-measures the old code. (Observed: a 56× regression
  reported as no change.) `git stash` is no safer. If cargo regenerates an untracked file,
  `stash pop` fails half-applied and leaves the stash entry behind.
- **"Performance has improved/regressed" means the two samples differ, not that the change
  caused it.** The verdict needs p < 0.05 and the whole change CI beyond the noise threshold.
  That threshold defaults to ±1%, not the 2% the book claims. On this WSL machine, identical
  code moves 5–35%, and 40–80% under load.
- **Run an A/A comparison before believing a delta.** That is `--baseline old` against unchanged
  code. Look for a pattern that matches the change, such as unrelated benchmarks staying put.
  Criterion deltas are evidence, not speedup claims; those still go through `timing.rs`.
- **`--quick` is for smoke checks only.** Its p-values are meaningless: a 5,600% change came
  back p = 0.10. `--test` runs each benchmark once without measuring. Use full runs for anything
  you report.
- **Where the numbers come from.** Each benchmark's numbers are in
  `target/criterion/<id>/{new,<baseline>,change}/estimates.json`, in nanoseconds. The printed
  `time:` is `slope`, or `mean` when there is no slope; `change:` uses `mean`. `change/` holds
  only the most recent comparison, and `cargo clean` deletes every baseline.

Two examples answer the questions criterion can't. `examples/timing.rs` is D-44's wall-clock
protocol: median of repeated runs, node count checked first, A/B in ABBA order. Any change
claimed as a speedup goes through it. `examples/sprt.rs` drives fastchess with D-41's
settings fixed, and every functional patch needs a pass; results go in `docs/sprt.md`. Both
are documented in README.md.

`target/release/voyager bench` is D-39's functional signature: one `Nodes searched` total over
the committed positions at `bench::DEPTH`. A functional commit puts its new count in the
message as `Bench: <N>` and adds a row to `docs/benchmarks.md`. A speedup leaves it unchanged.

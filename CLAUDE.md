# Voyager

A UCI chess engine: **one crate**, `crates/voyager`, with a lib target and the `voyager` bin
target. Its only `unsafe` code is the leaf package `crates/voyager-sys` (INVARIANT 1). See
README.md for the module map. Version 1.0.0 is released (`CHANGELOG.md`); work now goes through
SPRTs, new nets and releases rather than a build plan.

## Invariants

- Modules layer one way and acyclically: `board` depends on nothing above it, `movegen` on
  `board`, `eval` on both, `search` on all three, and `control` (game state, options, the search
  lifecycle) on everything. `notation` and `uci` are codecs. `uci::resolve` reads `movegen`
  (D-38).
- `src/main.rs` is the **only** place that owns I/O. `std::io` appears nowhere else under
  `src/`; CI greps for it.
- `Position`'s bitboards and mailbox are private to `board::position`. Construction and
  mutation (`empty`, `put`, the setters, the legality checks) are `pub(crate)` — the public API
  is the read accessors. This is what the single-crate layout buys; don't give it back.
- A new **package** is warranted only by dependencies the engine must not link (D-5), or by
  `unsafe` that a profile demands, which goes in a leaf like `crates/voyager-sys` (INVARIANT 1). A
  developer tool that links nothing forbidden is an **example** (`crates/voyager/examples/`,
  outside the `src/` I/O grep): perft, the magic searcher, the timing harness, the SPRT driver
  and the KPK generator. A new **module** is the answer to everything else.

Per-module rules — what each may and may not do, and which vendored spec governs it — live in
`.claude/rules/` and load when you open a file in that module. The `paths:` glob is what loads
them and fails **silently** when files move — after any rename, check every glob still matches.

The 45 settled design decisions live in `docs/decisions/`: `INDEX.md` names them, `INVARIANTS.md`
lists the rules code must obey, `CONSTANTS.md` the fixed numbers. One record per decision holds
the reasoning, the alternatives that lost, and dated amendments. A decision there is settled —
reopening one needs a stated reason (an SPRT result or a profile) and an amendment to its record
in the same change. `INDEX.md` is generated: after editing any record run
`python3 docs/decisions/build_index.py` (`--check` validates frontmatter, cross-references and
wiki refs without writing; CI runs it). Records name the build items (`S6.4`, …) that
implemented them; those are history, and git log has the details.

The parent `chess/` is not a git repo — nothing there is recoverable, so move rather than delete.
`../CLAUDE.md` describes its other projects.
The **position corpus** (D-43): real-game and random-playout positions with python-chess's legal
moves, built by `../training/position_corpus`. Its 10,000-row sample is
`crates/voyager/tests/data/position-corpus.tsv`, checked by `tests/position_corpus.rs`. Rebuild
it rather than editing it. (Older records cite `derived.db` and `chess_analysis.db`; both are
gone, and the corpus replaced them.)

## Conventions

- Version, edition, deps, and lints are inherited from the root manifest (`x.workspace = true`, `[lints] workspace = true`).
- Cargo features (`pext`, `tune`, `stats`) are declared once, in `crates/voyager/Cargo.toml`, and used as `#[cfg(feature = ...)]`. There is no feature chain to forward.
- `unsafe_code = "forbid"`, `missing_docs = "warn"`, `clippy::pedantic = "warn"` are workspace-wide — every public item needs a doc comment. `crates/voyager-sys` restates them with `unsafe_code = "deny"` and item-scoped allows, each block under a `// SAFETY:` comment.
- Errors: `thiserror` enums in the library, `anyhow` only in `src/main.rs`. No `unwrap` outside `#[cfg(test)]`.
- Several Claude sessions can share this repo. Work in a worktree under `.worktrees/`. Don't force-push, or
  move a branch that another worktree has checked out.
- Specs are vendored in `docs/fen.md` and `docs/uci.md` — consult them rather than recalling the protocol.
- Chess Programming Wiki pages (a curated subset) are in `../reference/`. The `chess-wiki` skill indexes them; consult it rather than recalling engine techniques. The decision records' `refs:` cite the full wiki, and most of those pages aren't in the subset (D-42's `Win_at_Chess.md`, for one). Fetch those from chessprogramming.org.
- Doc examples compile as an **external** consumer: write `voyager::notation::fen::parse`, never `crate::`. Ordinary code in the same file uses `crate::`/`super::`.

## Verify

```sh
cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace
printf 'uci\nisready\nquit\n' | cargo run -q -p voyager   # end-to-end protocol check
```

- To check a `go` by hand, build first and pipe into `target/release/voyager`, with a `sleep` before `quit`. Through `cargo run`, the build uses up the sleep, and the buffered `quit` stops the search after depth 1.
- A fresh build floods test output with `magic.rs` "constant evaluation is taking a long time" warnings. Read the results with `| grep -E "^test |panicked|test result"`.
- Tests that judge search results (`tests/smoke_suites.rs`, D-42) are `#[ignore]`d and run in `--release`. Under debug assertions, the `perft` profile included, the search is about 6× slower: `cargo test --release -p voyager --test smoke_suites -- --ignored --nocapture`. `tests/common/san.rs` writes SAN for EPD `bm`/`am` checks; reuse it for any new suite.

Hooks in `.claude/settings.json` run most of this automatically: `cargo fmt --all` then
`cargo clippy -p voyager --all-targets -- -D warnings` (filtered to one line per diagnostic)
after each batch of edits that touches a `.rs` file under
`crates/voyager`, the fmt/clippy/test line above as a `Stop` gate (skipped when no build input
changed since its last green run; the stamp is `target/claude/.verify-green`), and a re-injection of
the invariants above after a compaction. The protocol check is not hooked; run it after
changing `main.rs`, `control` or `uci`. Don't invoke them by hand — you'd pay for
the same run twice. The hooks build under `CARGO_TARGET_DIR=target/claude`. In the main
checkout, prefix manual `cargo` commands with the same variable to reuse that build; without it
they recompile from scratch. That path is **relative** — always run `cargo` from the repo root,
or it writes a stray `target/` into whatever directory you're in.

CI runs clippy and the tests with `--all-features`, and the hooks don't. After touching
`#[cfg(feature = ...)]` code (`pext` in `movegen/attacks.rs` and `movegen/magic.rs`), run
`cargo clippy --workspace --all-targets --all-features -- -D warnings` by hand.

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

Before comparing two revisions or reporting a criterion delta, read "Criterion gotchas" in
`docs/benchmarks.md`. Compare in a worktree (never stash, and **never share `CARGO_TARGET_DIR`
between the two checkouts**, or the "after" run silently re-measures the old binary). Run an
A/A comparison first, and don't trust a p-value from `--quick`.

`examples/timing.rs` is D-44's wall-clock protocol: median of repeated runs, node count checked
first, A/B in ABBA order. Any change claimed as a speedup goes through it. It refuses to start
above 0.5 load. Wait for the load in a background Bash call (`until awk '{exit !($1 < 0.4)}'
/proc/loadavg; do sleep 5; done; <timing command>`), not a foreground sleep.

`tools/speed/ab.sh BASE NEW [RUNS]` wraps it for a speedup: the load wait, timing.rs over a
**fresh copy** of each binary per run (`tools/speed/fresh.sh`; where the page cache placed a
binary moved `bench` by up to 30% between identical files), then `perf stat` instruction and
cycle counts. Give it binaries copied out of the build directory, never a path a build will
overwrite, and build nothing while it runs. Results go in `docs/benchmarks.md`'s Speedups table.
A/Bs compare two plain `cargo build --release` binaries. `make` builds the profile-guided binary
that OpenBench tests and the releases ship (`tools/release/pgo.py`, D-2), with the same `bench`.

Every functional patch needs a passing SPRT (INVARIANT 36); results go in `docs/sprt.md`.
**Never run an SPRT on this machine** (`examples/sprt.rs`, the local fastchess driver, is for
harness checks only). Run it on the self-hosted OpenBench: push the branch, then
`tools/openbench-aws/ob test --dev BRANCH --preset nonreg|default` (see its README.md). SPSA (D-29) runs there too, with `ob tune --dev BRANCH` on a branch whose
Makefile sets `FEATURES ?= tune`. Creating billable AWS resources still needs the user's go-ahead.

`target/release/voyager bench` is D-39's functional signature: one `Nodes searched` total over
the committed positions at `bench::DEPTH`. **Every** commit message ends with `Bench: <N>`,
docs and tooling commits too: `ob test` reads the branch head's line and refuses a head without
one. A functional commit also adds a row to `docs/benchmarks.md`. A speedup leaves it unchanged.

## Releases

`docs/releasing.md` is D-45's procedure. A pushed `vX.Y.Z` tag runs `release.yml`, which builds
profile-guided Linux and Windows v3/v4 binaries plus a vendored source tarball, bench-checks them
against the tag's `Bench:` line, and creates a **draft** release. Publishing it is the user's
call, and so is pushing the tag. After a change to the release machinery, run the dry run
(`gh workflow run release.yml --ref BRANCH`), which builds and checks everything without creating
a release. `tools/release/notices.py --check` is INVARIANT 6's licence gate: a new
dependency with an unlisted licence fails CI, and adding an id to its allowlist is a licensing
decision, not a fix.

# Releasing Voyager

D-45 governs releases. A release is cut when it means something to someone outside the project,
built by CI from a tag, and checked before anyone can download it.

## When to cut one

When the gain tests that passed since the last release add up to more than about **30 Elo**
(D-45). Read them off `docs/sprt.md`'s results table, from the row after the last
`Released as` marker:
- count the gain SPRTs (gain bounds, verdict H1: `[0, 20]` until 2026-11-29, `[0, 10]` since) at
  Threads=1;
- leave out the non-regression tests, the failed tests, and SMP tests that measure Threads=4
  against Threads=1;
- self-play gains overstate gains against other engines and don't add up exactly. "About 30" is
  the threshold, not a calculation to argue over.

A release also needs a reason in its own right whenever a new net ships, because a net is
functional (INVARIANT 36) and users will ask which one they have.

## Steps

1. **Version.** Set `version` in the root `Cargo.toml`'s `[workspace.package]`. Run
   `cargo check` so `Cargo.lock` follows, and add a `## X.Y.Z - YYYY-MM-DD` section at the top of
   `CHANGELOG.md`.
   - A major bump marks a protocol or option change a user's setup notices.
   - A minor bump marks a strength release.
   - A patch bump marks a fix with no strength claim.
2. **Commit** on a branch, ending in `Bench: <N>` as always. The version string isn't part of
   bench, so N is unchanged and no SPRT is needed. Merge into `main` and push.
3. **Dry run** (optional, recommended after any change to the release machinery):
   `gh workflow run release.yml`. It builds and checks everything and uploads the files as the
   `release-dry-run` artifact without creating a release.
4. **Tag and push:** `git tag -a vX.Y.Z -m "Voyager X.Y.Z"` on that commit, then
   `git push origin vX.Y.Z`. `.github/workflows/release.yml` builds the release and creates it
   as a **draft**.
5. **Review the draft:** its assets, `SHA256SUMS`, and the notes' table of what was checked.
   Publishing it is a person's decision, never the workflow's.
6. **Mark it** in `docs/sprt.md`: a `Released as X.Y.Z after test N` line under the results
   table, which restarts the count for the next release.

## What the workflow checks

**Builds:** four binaries, `{linux, windows} × {x86-64-v3, x86-64-v4}`.
- `--release --locked`, no Cargo features, `RUSTFLAGS=-C target-cpu=x86-64-<cpu>`, and an
  explicit `--target`, so build scripts and proc-macros stay host code that any runner can load.
- The tune build never ships (INVARIANT 31), and PEXT isn't a release build (D-2, D-7).
- **Profile-guided** (D-2), through `tools/release/pgo.py`, as OpenBench builds through the
  Makefile. An instrumented build runs `bench`, and the shipped binary is built from that
  profile. The profile changes speed, never the node count, so the bench check below still holds.
  The script adds rustup's `llvm-tools` component for `llvm-profdata`. A v4 build on a runner
  without AVX-512 is profiled on a v3 build, which can't profile the AVX-512 code.

**Each binary**, wherever the runner's CPU can execute it:
- **bench:** `voyager bench` must print the node count in the tagged commit's `Bench:` line.
  That makes every runnable binary the same engine as the one the SPRTs tested (D-39).
- **UCI options:** `uci` must answer `uciok` and list no `type spin` option beyond Hash, Threads
  and Move Overhead.

**v4 binaries:** a v4 binary runs only on a Linux runner with AVX-512. There it also passes
voyager-nnue's test vectors under v4. Otherwise it is recorded as "not run", and the notes say
so; it's never claimed as checked.

**The source tarball** is built and verified like this:
- `git archive` of the tag, plus `cargo vendor` of every dependency. That includes
  voyager-nnue's crate, so it builds without access to the private nnue repo.
- It's unpacked into a fresh directory, built with `cargo build --release --offline`, and benched.
- It is the only source download that builds: GitHub's automatic source zip lacks voyager-nnue.

**Licences:** `tools/release/notices.py` gates every package in `Cargo.lock` against a
permissive-licence allowlist (INVARIANT 6; `ci.yml` runs the same gate on every push).
- It writes `THIRD-PARTY-NOTICES.txt` for the binary's dependencies.
- It adds the Pyrrhic and Fathom copyright lines that pyrrhic-rs's own LICENSE leaves out.

**What each archive holds:** the binary, `LICENSE-MIT`, `LICENSE-APACHE`, the notices, the
net's `PROVENANCE.json` and a short `README.txt` covering which binary to pick and the options.

Every step runs locally too: `python3 tools/release/package.py --help`.

## Not yet

- **Rating lists.** CCRL and CEGT submission is deferred. They need a public download, so they
  wait on the next item.
- **Public releases.** Both repos are private, so a release is visible only to collaborators.
  Making it public is a separate decision. It means making voyager-rs public, or at least the
  release assets, and it publishes voyager-nnue's crate source through the source tarball.

---
id: D-2
title: Language, toolchain, unsafe policy, and CPU baseline
group: A
group_name: Project frame
hard_to_reverse: true
status: settled
decided: 2026-09-04
amended_by:
- D-25
- D-19
departs_from_recommendation: true
ratifies_existing_code: true
one_line: Rust stable edition 2024, confined unsafe behind an allowlist, x86-64-v3 baseline with optional v4
depends_on:
- D-19
- D-25
constrains:
- D-7
- D-8
- D-25
- D-45
refs:
- Rust.md
- SIMD_and_SWAR_Techniques.md
- Optimization.md
- Avoiding_Branches.md
- BitScan.md
---

## Decision

- **Rust**, `stable` toolchain, edition 2024, `rust-version = "1.99"` (raised from 1.85 on
  2026-10-02 to the then-current stable; the toolchain file already tracks `stable`).
- **Confined unsafe** — the workspace lint stays `unsafe_code = "forbid"`; a named allowlist of
  crates opts out and sets `deny` locally, every block carrying a `// SAFETY:` comment
  (see INVARIANTS).
- **CPU baseline `x86-64-v3`** — AVX2, BMI1/BMI2, FMA, MOVBE on top of v2's `popcnt` (`lzcnt`,
  `tzcnt` come with BMI1). Optional `v4` (AVX-512) release build on top. **No runtime dispatch in
  v1** and **no `v2` build** — pre-Haswell Intel and pre-Excavator AMD are unsupported.

## Departure

Departs from the originally recommended `v2` baseline, to put AVX2 in the baseline for D-25's NNUE
inference without a second code path.

**Amended 2026-09-04 by D-19.** The policy is unchanged; the expected allowlist membership narrows.
D-19 implements the lockless-XOR TT in safe Rust, so the TT is **not** an allowlist site. Expected
membership is now attack-table indexing (and only as a D-44 speedup, not by necessity) and D-25's
SIMD inference — which means the workspace may reach a playing engine with zero `unsafe` in it.

**Amended 2026-10-02 by D-25.** SIMD inference leaves the allowlist too: it lives in the separate
net project's inference crate, which Voyager links as a dependency and which carries its own
`unsafe` outside this workspace's lint table. Attack-table indexing is the only remaining expected
member. The AVX2 baseline keeps its reason: the inference crate is compiled for `x86-64-v3` with
the rest of the engine.

**Amended 2026-12-02: the allowlist's first member.** `crates/voyager-sys` opts out of the workspace
lint table for the transposition table's two memory primitives:
- a cache prefetch. `_mm_prefetch` is safe in itself, but as a `#[target_feature]` function it
  still needs an `unsafe` call.
- a zeroed array of cache lines on memory Linux can back with transparent huge pages (`mmap`,
  `madvise`).

The reason is a profile. At `bench`'s 16 MiB the table probe was 27% of search cycles, nearly all
of it waiting on the load. The change measured 1.213× faster on D-44's protocol (9 of 9 ABBA pairs,
cycles −20%), with `bench` unchanged (D-19's amendment). Attack-table indexing is still not a member.

**Amended 2026-12-02: the shipped binaries are profile-guided.** OpenBench's build (the Makefile,
D-41) and the release builds (release.yml, D-45) go through `tools/release/pgo.py`:
- An instrumented build (`-Cprofile-generate`) runs `bench`. The engine is then built again with
  the same flags from that profile (`-Cprofile-use`), merged by the toolchain's own
  `llvm-profdata` (rustup's `llvm-tools` component, which the script adds when it's missing).
- `bench` is fixed-depth and single-threaded, so the profile is the same on every machine, and so
  is the binary built from it with the same toolchain.
- The profile moves code layout, inlining and branch weights, never results: `bench` prints the
  same count as a plain build, and the release check and OpenBench's both still compare it.
- A v4 build where the runner can't execute AVX-512 is profiled on a v3 build; code the two
  compile differently gets no profile there.

The reason is a measurement. On top of D-25's fixed-count update kernel, the profile-guided build
is 1.038× faster on D-44's protocol (9 of 9 pairs), with 6.5% fewer instructions and 2% fewer
cycles, although branch misses rise 22%. Before that kernel, the same build measured −15% cycles.
Most of PGO's gain then was in the update loop, and the kernel now specializes that directly. A plain `cargo build --release` stays the development build, and speedups
are timed plain against plain (D-44) unless a row says otherwise, so a change's own effect isn't
mixed with how the profile shifts around it. `lto = "thin"` stays (INVARIANT 4): fat LTO,
tried the same day, ran 0.4% fewer instructions with no cycle change above the noise.

## Why

- Rust gives memory safety by default everywhere that is not a hot path, and the hot paths are few
  and identifiable in advance.
- Forbidding unsafe everywhere would foreclose SIMD NNUE inference; a blanket allowance gives up the
  property that makes Rust worth choosing. An allowlist keeps the audit surface small and namable.
- `x86-64-v3` is a 2013+ Intel / 2015+ AMD requirement — a safe floor for any machine that would run
  a competitive engine. Per-arch builds avoid runtime dispatch's indirect-call cost.
- **A v3 baseline does not make `PEXT` the default.** `PEXT` is microcoded and slow on Zen 1–2,
  which are themselves v3 parts; the development machine is a Zen 3 (Ryzen 5 5600X) where `PEXT` is
  fast — exactly the configuration that would hide a Zen 1–2 regression (bears on D-7).

## Rejected

- **C/C++** — the community default with the most reference code and tooling, and the most
  copy-paste risk against D-4.
- **Unsafe forbidden everywhere** — 100% safe Rust; forecloses SIMD NNUE inference (per D-19 it
  would not have foreclosed the lock-free TT).
- **Deferring the unsafe question to the first profile** — risks re-auditing hot code after it is
  written.
- **Baseline `v1` or `v2`** — more portable, no AVX2 in the baseline.
- **Runtime dispatch from one binary** — avoids shipping several artifacts, at the cost of indirect
  calls in hot paths.

## Constrains

Everything; reversal is a rewrite.

## Follow-ups

- The workspace `forbid` cannot be relaxed by an inner attribute — `forbid` outranks any local
  `allow`/`deny`. The first crate needing unsafe must opt out of `[lints] workspace = true` and
  declare its own lint table, when that crate is created and not before.
- Document the `v3`/`v4` `RUSTFLAGS` (or release profiles) when the first release is cut (D-45).
  **Done by S8.1 (2026-11-29).**
  - `v3` stays in `.cargo/config.toml`.
  - `v4` is `RUSTFLAGS="-C target-cpu=x86-64-v4"`, which replaces it, with an explicit
    `--target`. Without it, `RUSTFLAGS` also compiles build scripts and proc-macros for v4, and
    on a CPU without AVX-512 rustc dies of an illegal instruction loading them. The first dry run
    found this on a Windows runner. `docs/development.md`'s "Building" shows both.
  - `.github/workflows/release.yml` builds each with an explicit `RUSTFLAGS`.
  - PEXT is not a release build.

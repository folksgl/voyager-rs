# Voyager benchmark record

The durable log of every performance number the project has measured. Criterion's own
baselines live under `target/` and are gitignored, so they are machine-local and vanish on
a `cargo clean`; this file is what survives, and it is what makes a Stage 4 regression
traceable to a Stage 1 number.

D-44 owns the discipline this implements. It fixes `bench` node count as the engine's
functional signature and median wall-clock of the same `bench` as the speed metric — but
`bench` is a search at fixed depth and does not exist until S4.10. Until then the numbers
here are **development baselines**, not D-44 signatures: they localize a regression to a
module, and nothing in the invariants hangs off them yet. When S4.10 lands, D-44's rules
take over and this file gains the `bench` rows.

## Running them

```sh
cargo bench -p voyager                             # all bench targets
cargo bench -p voyager -- --save-baseline S1.4     # record at checkpoint completion
cargo bench -p voyager -- --baseline S1.4          # compare current work against it
cargo bench -p voyager --bench attacks             # one target
```

A new bench target needs `harness = false` in its `[[bench]]` section. The `lib` and `bin`
targets carry `bench = false` for the mirror-image reason: their libtest harness parses
argv before criterion's does, and swallowed `--save-baseline` until C0 turned it off.

Baseline names are checkpoint IDs (`C0`, `S1.4`, `S1.6`, …), so `--baseline S1.4` reads as
"against the ray-walk oracle" rather than against a date.

## Measurement setup

Every number below was taken on this machine unless a row says otherwise. Changing any of
it invalidates cross-row comparison, so it is recorded rather than assumed.

|            |                                                             |
| ---------- | ----------------------------------------------------------- |
| CPU        | AMD Ryzen 5 5600X, 6 cores / 12 threads (Zen 3)             |
| Host       | WSL2 on Windows, `6.6.87.2-microsoft-standard-WSL2`         |
| Toolchain  | `rustc 1.98.1 (48a229cea 2026-09-01)`, stable, edition 2024 |
| Target CPU | `x86-64-v3`, pinned in `.cargo/config.toml` (D-2)           |
| Profile    | `[profile.bench]` — `lto = "thin"`, `codegen-units = 1`     |
| Harness    | criterion 0.5, 100 samples, median reported                 |

**This is a Zen 3 part, which is the exact hazard D-7 names for PEXT:** `_pext_u64` is a
single fast instruction here and microcoded on Zen 1–2, so a PEXT measurement taken on this
machine cannot clear INVARIANT 2 on its own. Recorded here so the number is never read as
one that did.

### Noise floor

**Two consecutive runs with no code change between them moved `serialize/to_string` by
9.0%** (criterion reported "Performance has improved", p = 0.00). `parse/fen` moved 0.02%
in the same pair. WSL2 under a hypervisor with an unpinned CPU governor is not the "idle
machine, pinned governor" D-44 asks for, and the short-duration benches feel it most.

**S1.5 found the floor is worse than that, and asymmetric.** Five consecutive `parse/fen`
runs on identical code gave 839, **1070**, 854, 840 and 846 ns: four within 2% of each other
and one isolated **+27%** outlier. The distribution has a tight mode with an occasional long
tail upward — which is what a hypervisor scheduling hiccup looks like, and not something a
larger sample count inside one criterion run can average away, since criterion's own
confidence interval for the bad run was itself tight (1.066–1.075 µs).

The practical rule that follows: **a single run is never evidence for a gate.** Take the
median of at least three, and treat one high outlier among them as the hypervisor rather
than as a regression. Any gate this project sets — S1.5's ≤ 15%, S1.10's ≥ 5 Mnps floor —
would be tripped by that one bad run in isolation.

Consequences, applied to every target in the Stage 1 plan:

- Treat a swing under **±10%** on a sub-microsecond bench as noise unless it reproduces
  across three runs, and a single high outlier of up to ~30% as noise too.
- Stage 1's performance gates are deliberately set as **ratios and multiples** (magic ≥ 3×
  ray-walk, evasions ≥ 2× generate-and-filter) rather than absolute deltas, because a ratio
  measured within one run is immune to this drift.
- The one absolute-delta gate in the plan — S1.5's "FEN parse regresses by ≤ 15%" — sat
  close enough to the floor that it took five runs to settle. It passed at +3.1%.

**S1.6 found the limit of the "ratios are immune to drift" rule.** They are not, when the two
sides of the ratio are bound by different resources. The ray walk is compute-bound and the
magic lookup is memory-bound on an 800 KiB table, so a co-resident process with a large hash
table — a Stockfish run sharing the machine, in this case — slows the magic path far more
than the ray walk and moves the *ratio*, not just both numbers. The same code measured 2.02x,
2.73x and 2.95x on the same afternoon, entirely as a function of what else was running.
`uptime` before a run is now part of the protocol, not a courtesy.

## Results

Throughput is criterion's own. "Median" is the middle estimate of criterion's confidence
interval. The `parse`/`serialize` rows are over the 8-record corpus in
`benches/fen_parse.rs`; the `attacks` rows are over the 64 squares × 64 occupancies sweep in
`benches/attacks.rs`, so one "element" is one attack set computed.

| Checkpoint | Bench                    | Metric             | Median   | Throughput    | Notes                                                                     |
| ---------- | ------------------------ | ------------------ | -------- | ------------- | ------------------------------------------------------------------------- |
| C0         | `parse/fen`              | time / 8 records   | 820.3 ns | 519.7 MiB/s   | Baseline. First run under `target-cpu=x86-64-v3`.                         |
| C0         | `serialize/to_string`    | time / 8 records   | 389.2 ns | 1.070 GiB/s   | Baseline. Re-run 9% faster with no change — see noise floor.              |
| S1.4       | `attacks/rook_raywalk`   | time / 4,096 calls | 20.09 µs | 203.9 Melem/s | Ray-walk oracle. **S1.6 must reach ≥ 611.6 Melem/s.**                     |
| S1.4       | `attacks/bishop_raywalk` | time / 4,096 calls | 18.50 µs | 221.4 Melem/s | Ray-walk oracle. **S1.6 must reach ≥ 664.1 Melem/s.**                     |
| S1.5       | `parse/fen`              | time / 8 records   | 845.9 ns | 505.6 MiB/s   | **+3.1% vs C0** with FEN rule S4 running. Gate was ≤ 15%. Median of five. |
| S1.6       | `attacks/rook_raywalk`   | time / 4,096 calls | 20.28 µs | 202.0 Melem/s | Re-measured alongside the magics. Within 1% of S1.4.                      |
| S1.6       | `attacks/bishop_raywalk` | time / 4,096 calls | 21.02 µs | 194.8 Melem/s | **+13.6% vs S1.4** with no change to `attacks.rs` — see below.            |
| S1.6       | `attacks/rook_magic`     | time / 4,096 calls | 7.061 µs | 580.1 Melem/s | **2.95× ray-walk. Gate ≥ 3× missed; deferred to S1.10.** Median of three runs. |
| S1.6       | `attacks/bishop_magic`   | time / 4,096 calls | 6.170 µs | 663.8 Melem/s | **3.28× ray-walk.** Gate met. Median of three runs.                       |
| S1.7       | `make_unmake/game_replay` | time / 33 pairs   | 1.269 µs | 26.02 Mpair/s | Release. Opera Game replayed and unwound. Baseline, no gate.              |
| S1.7       | `make_unmake/move_types` | time / 16 pairs    | 566.0 ns | 28.27 Mpair/s | Release. All sixteen move shapes, one each. Baseline, no gate.            |
| S1.7       | `make_unmake/game_replay` | time / 33 pairs   | 16.22 µs | 2.035 Mpair/s | **Optimized, `debug_assertions` on** — `assert_consistent` costs 12.8×.  |
| S1.7       | `make_unmake/move_types` | time / 16 pairs    | 7.308 µs | 2.189 Mpair/s | Optimized, assertions on. 12.9× the release figure.                       |
| S1.7       | `make_unmake/game_replay` | time / 33 pairs   | 1.057 ms | 31.21 Kpair/s | **Dev profile** (unoptimized, assertions on) — 834× release. See below.  |

The bishop is faster than the rook by ~8%, which is the expected shape rather than a
surprise: a bishop's four rays are shorter on average than a rook's, so the walk terminates
sooner. If S1.6's magics do _not_ show the same ordering that is worth a look, since a magic
lookup's cost should not depend on ray length at all.

S1.5's result is much better than the checkpoint expected, and the reason is worth writing
down because it does not generalize. S4 is a full attack test on every record parsed, and on
a ~100 ns-per-record parser that looked likely to cost far more than 3%. It does not, for two
compounding reasons: `is_attacked_by` tries the three table lookups before either slider
walk, and a _dense_ board — which is what a FEN corpus mostly holds — makes every ray
terminate after one step. The ray walk is at its fastest exactly where S4 asks the question.
Expect a different picture at S1.10, where perft asks it on thinning endgame boards, and
where the `Gen` alias will by then point at magics anyway.

### S1.6: the rook misses the 3× gate, and the bishop says why

Three runs on an otherwise-idle machine, per-run ratios (a ratio is only meaningful inside
one run):

| Run    | rook ray-walk | rook magic | ratio | bishop ray-walk | bishop magic | ratio |
| ------ | ------------- | ---------- | ----- | --------------- | ------------ | ----- |
| 1      | 20.280 µs     | 6.876 µs   | 2.95× | 21.023 µs       | 6.578 µs     | 3.20× |
| 2      | 22.641 µs     | 7.415 µs   | 3.05× | 21.584 µs       | 6.170 µs     | 3.50× |
| 3      | 19.850 µs     | 7.061 µs   | 2.81× | 20.102 µs       | 6.135 µs     | 3.28× |
| median |               |            | 2.95× |                 |              | 3.28× |

The plan's reason for setting the gate at 3× was "below 3× the tables are not paying for
their 840 KiB and **something is wrong with the indexing**." The bishop is the control that
rules that reading out. It runs the *same* code — same `MagicEntry` layout, same `slot`, same
two bounds checks — over a **42 KiB** table instead of an **800 KiB** one, and it clears the
gate at 3.28×. The indexing is not what is costing the rook its 0.05×; the rook table's cache
footprint is. A rook lookup is ~7 cycles at 4 GHz, which is a multiply, a shift and a load
that misses L2.

Two things were tried and both are in the shipped code. Folding the mask, multiplier, block
offset and shift into one 32-byte `MagicEntry` — one cache line per square instead of three
separate arrays plus a `popcnt` recomputed per call — moved the rook from **2.73× to 2.95×**
and the bishop from **3.05× to 3.28×**. Nothing further was found that does not require
`unsafe` (the two bounds checks) and INVARIANT 1 puts that behind a separate crate.

**What the sweep is and is not representative of.** `benches/attacks.rs` queries 64 raw
xorshift words, ~32 bits each. Scattered that way they give an average rook ray of **5.97
squares** before it hits something. Measured against real boards, that is at the dense end:

| Occupancy                | pieces | avg rook ray |
| ------------------------ | ------ | ------------ |
| bench sweep              | 32.4   | 5.97         |
| Kiwipete                 | 32     | 5.94         |
| a typical middlegame     | 30     | 6.34         |
| startpos                 | 32     | 8.62         |
| a pawn endgame           | 14     | 9.06         |
| rook-and-king endgame    | 4      | 12.78        |

A magic lookup costs the same whatever the ray length; a ray walk costs more the longer the
ray. So the sweep measures the ray walk near its best case, and 2.95× is a **lower bound** on
the ratio a real perft distribution would show — not an unrepresentative one. Kiwipete, the
position perft leans on hardest, sits exactly on the sweep's value. S1.10's whole-generator
gate (magic ≥ 2.5× ray-walk on perft) is the measurement that answers this on real boards.

The `bishop_raywalk` row moved +13.6% from S1.4 with no change to `attacks.rs`. The likely
cause is code layout — `magic.rs` added ~840 KiB of rodata and a second `SlidingAttacks` impl
to the same object — and it is not worth chasing, but it is recorded rather than smoothed
over, because it is the ray-walk half of every ratio above and it moved in the direction that
*flatters* the magics.

#### Resolution: the gate is deferred to S1.10, not waived

The miss was reported and the call taken deliberately: **S1.6 is accepted at 2.95× and the
verdict moves to S1.10's whole-generator gate (magic ≥ 2.5× ray-walk on perft).** The
reasoning, recorded so a later reader does not have to reconstruct it:

- The 3× number was set to catch *broken indexing*. The bishop control shows the indexing is
  sound, so the gate no longer measures what it was written to measure.
- The attack-level sweep is a synthetic occupancy distribution. S1.10 measures the same
  question on real boards, through the real generator, which is the number that actually
  governs whether the 840 KiB is earning its place.
- The one remaining lever — dropping the two bounds checks — needs `unsafe`, and INVARIANT 1
  puts that behind a separate crate that opts out of `[lints] workspace = true`. That is a
  package plus a decision record plus the INVARIANT 2 comparison, not a Stage 1 checkpoint.

This is a deferral, not a waiver. If S1.10 comes in under 2.5×, the magics are back on trial
and this row is the evidence trail.

Criterion baseline saved as `S1.6`. Compare against it with
`cargo bench -p voyager --bench attacks -- --baseline S1.6`.

Criterion baseline saved as `S1.4`. Compare against it with
`cargo bench -p voyager --bench attacks -- --baseline S1.4`.

### S1.7: what `assert_consistent` costs, and what that means for S1.8

Three builds of the same two benches, because the difference between them is the whole point
of measuring here rather than only at S1.10:

| Build                                      | `game_replay` | pairs/s   | vs release |
| ------------------------------------------ | ------------- | --------- | ---------- |
| `[profile.bench]`, assertions off           | 1.269 µs      | 26.02 M   | 1×         |
| `-C debug-assertions=yes`, same optimization | 16.22 µs      | 2.035 M   | **12.8×**  |
| `--profile dev`, unoptimized + assertions   | 1.057 ms      | 31.21 K   | **834×**   |

Both slow builds are legitimate configurations the project actually runs, and the two numbers
answer two different questions.

**The middle row is D-40's authoritative-mode budget.** S1.10's slow perft runs optimized with
`debug_assertions` on, which is what INVARIANT 8 asks for, and it will therefore run at roughly
a thirteenth of bulk speed. That is a cost worth paying for a nightly gate and not one worth
paying per push, which is exactly the tiering D-40 already argues for — this is the first
measurement that puts a number on it.

**The bottom row is a warning about S1.8.** The plan has `cargo test` running the six standard
positions to depth 4, and the default test profile is the 31.2 K pairs/s one. Kiwipete alone at
depth 4 is 4,085,603 nodes, so that single position is on the order of two minutes of
make/unmake before generation is counted at all. Left as it is, the per-push suite would spend
most of its time in the dev profile's un-inlined `Position` accessors rather than in anything
under test. The obvious remedies — a `#[cfg(not(debug_assertions))]` depth ladder, an
`#[ignore]`d deep tier, or `[profile.test] opt-level = 2` — are S1.8's call and are recorded
here rather than decided now.

For scale, the same effect is already visible in the S1.7 suite: the 10,000-playout round-trip
test walks 200,000 make/unmake pairs and takes 7.2 s of `cargo test`'s 7.7 s total.

### Pending targets

Recorded here when the checkpoint that owns them lands.

| Checkpoint | Bench                             | Gate                                                                                                   |
| ---------- | --------------------------------- | ------------------------------------------------------------------------------------------------------ |
| S1.8       | `movegen/{generate,legal_filter}` | Baseline. S4.9's picker must later leave this byte-identical (INVARIANT 11).                           |
| S1.9       | `movegen/evasions`                | **≥ 2× generate-and-filter**, D-20's stated justification for a third generation path.                 |
| S1.10      | `perft/startpos_d5_bulk_magic`    | Absolute NPS baseline; **floor ≥ 5 Mnps**; **magic ≥ 2.5× ray-walk** — also carries S1.6's deferred verdict. |
| S1.11      | differentials                     | Sampled tier **≤ 3 min** wall-clock.                                                                   |
| S1.12      | CI tiers                          | Per-push tier **≤ 10 min** — D-40's whole tiering argument rests on this.                              |

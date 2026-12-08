---
id: D-36
title: UCI option surface
group: G
group_name: Interface, I/O, and observability
hard_to_reverse: false
status: settled
decided: 2026-09-04
amended_by:
- D-25
- D-46
ratifies_existing_code: false
one_line: Hash, Threads, Move Overhead, Ponder in v1, plus a tune-only parameter registry compiled out of releases
depends_on:
- D-3
- D-22
- D-24
- D-29
- D-35
constrains:
- D-29
refs:
- UCI.md
- SPSA.md
---

## Decision

v1 exposes `Hash`, `Threads` (capped at 1 until D-24's Lazy SMP shipped, amended below), `Move Overhead`, and `Ponder`
(defaults and ranges in CONSTANTS). `MultiPV` and `SyzygyPath` appear when those features land.
`UCI_Chess960` never appears, per D-3. **There is no `EvalFile` option** (amended 2026-10-02 by
D-25): the net is embedded, and a runtime-loaded net would make `bench` depend on a file outside the
binary.

A small parameter registry — name, default, min, max, live value — declares the tunable options and
is compiled out of release builds behind a `tune` feature. Per D-29 it holds **search parameters
only**: the evaluation is the embedded net, outside the feature, outside SPSA, and inside the
`bench` signature. Per D-22, every selectivity feature ships with a registered parameter,
so each margin is SPSA-ready the day it passes its SPRT.

One constraint the options never stated: **`tune` options must not appear in a release build's `uci`
output** (see INVARIANTS) — two builds that advertise different option sets are two different engines
to a harness, and `bench` comparability depends on there being one release surface.

## Amendment

**Amended 2026-11-28: a selectivity feature with nothing to tune registers nothing, and the
registry lands with null-move pruning (S6.2).** Mate-distance pruning, the first of D-22's eight,
has no margin, depth threshold or other parameter: its bounds are the mate scores themselves. A
0/1 switch would satisfy "every selectivity feature ships with a registered parameter" to the
letter and give SPSA nothing to search over. So the rule reads "every margin and threshold a
selectivity feature introduces is registered". The registry (S6.9) is built with the first feature
that has one, null move (its reduction and minimum depth), instead of with S6.1.

**Amended 2026-11-28: `Threads` goes up to 1024 (S7.1).** D-24's Lazy SMP has shipped, so the cap
is lifted, and the option surface is otherwise unchanged, as this record intended. The upper bound
is a choice, not a measurement: it matches Stockfish's, and each thread's `ThreadData` is under a
megabyte.

**Amended 2026-11-29: `SyzygyPath` appears (S7.4).** A `string` option, default empty
(`<empty>` on the wire), naming the Syzygy directories as a `:`-separated list (`;` on Windows since S8.1, D-33). Setting it stops
any running search, closes the tables that were open and opens the new ones, answering with an
`info string` that names the largest piece count found or why none was. Release builds list it,
as they do the four fixed options: it doesn't change the engine a harness sees, because no table
is open until it's set, and `bench` never sets it.

**Amended 2026-12-06: `UCI_LimitStrength` and `UCI_Elo` appear (D-46).** The predefined pair
(`docs/uci.md` §8): a `check`, default `false`, and a `spin` over the fitted table's range,
853 to 2629, default 1500 (Lichess's starting rating). With the check on, every `go` plays at
that Lichess Rapid rating. Both take effect at the next search. Release builds list them, like
`SyzygyPath`: off by default, they don't change the engine a harness sees, and `bench` never sets
them. A limited search uses a table of its own, of the size its levels were fitted at
(`strength::HASH_MB`), so `Hash` doesn't move the calibration and the main table isn't wiped
every move. Its game seed advances at `ucinewgame`, so games vary and a fresh process replays them.

**Amended 2026-12-08: `UCI_Elo` spans 800 to 2347.** The range is still the table's
(`strength::ELO_MIN` and `ELO_MAX`), and D-46's calibration v2 relabelled the table from anchor
games. The default stays 1500.

## Why

- Deciding the registry now means new pruning margins are automatically tunable rather than hardcoded
  and dug out by hand later — and "later" means after they have been tuned by hand once, badly.
- `Threads` was declared from the start, capped at 1 until Lazy SMP, so the option surface didn't
  change when SMP arrived; only the cap did.

## Rejected

- **Hardcoded parameters, exposed when SPSA needs them** — less machinery now, and it guarantees a
  mechanical pass over every margin later.
- **Exposing eval weights too** — symmetric and wrong: the net is trained offline in its own
  project, against an objective SPSA does not have.
- **`EvalFile`** — the conventional NNUE option, and it makes the binary's evaluation depend on a
  file the `bench` signature cannot see.
- **The registry compiled into release builds** — one binary instead of two, at the cost of an option
  surface that varies with a feature flag.

## Constrains

How painful SPSA tuning is, and whether the harness can vary parameters per test.

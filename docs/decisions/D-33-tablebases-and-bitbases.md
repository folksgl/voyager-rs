---
id: D-33
title: Endgame tablebases and bitbases
group: F
group_name: Time management and external knowledge
hard_to_reverse: false
status: settled
decided: 2026-09-04
ratifies_existing_code: false
one_line: Self-generated KPK bitbase in v1; Syzygy later via pyrrhic-rs (MIT), WDL in search and DTZ at the root
depends_on:
- D-4
- D-7
- D-10
- D-11
- D-26
- D-30
- D-45
constrains:
- D-26
- D-39
refs:
- Endgame_Tablebases.md
- Syzygy_Bases.md
- Endgame_Bitbases.md
- KPK.md
- KRK.md
- KBNK_Endgame.md
---

## Decision

A **self-generated KPK bitbase in v1**: the generator is committed alongside its output, with a test
that regenerates and compares — the same pattern D-7 chose for magic tables. **Syzygy comes later**,
as a self-contained probing module behind a `SyzygyPath` UCI option, using **`pyrrhic-rs`** (MIT,
pure Rust). WDL probing inside the search, DTZ at the root.

D-26 has already reserved the score band (see CONSTANTS), **exempt from D-19's mate-score ply
adjustment**. Probe gating reads D-10's incremental material counts, so it costs nothing per node.
The KPK table changes `bench`, so it enters through D-41's SPRT, not D-44's timing.

## Why

- KPK is small, self-contained, needs no external files, and removes an entire class of endgame
  blunder that no amount of search depth reliably fixes. Generating it rather than transcribing one
  is what D-4 requires, and committing the generator beside its output makes the table auditable
  rather than a magic blob.
- **The licensing analysis is part of this decision, because it nearly went the other way.**
  `shakmaty-syzygy` is the mature, popular, pure-Rust prober and is `GPL-3.0-or-later`. Rust
  statically links, which is unambiguously linking, so distributing a binary depending on it would
  require that binary to be GPL-3.0 — undoing D-4 deliberately. The obligation attaches to
  **distribution**, which D-45 guarantees Voyager performs.
- **Attribution does not discharge it.** MIT, BSD and Apache-2.0 are permissive: their price *is*
  attribution. GPL-3.0 is copyleft: its price is that the combined work carries the same license. An
  accurate NOTICE file leaves the release out of compliance, because attribution was never the
  obligation.
- Two structures would preserve permissive releases and are recorded as considered rather than
  unknown. A **separate process** — a GPL prober in its own binary talking over a pipe is
  aggregation, not derivation; legally sound and useless here, because it puts IPC on every probe
  inside the search. An **optional non-default Cargo feature** — official builds never enable it, and
  a user who enables it builds for themselves, which is not distribution; legitimate, and unnecessary
  once a permissive alternative exists. Separately: Voyager's own *source* can stay MIT/Apache
  regardless; what cannot happen is a *distributed binary* combining it with GPL code under anything
  but GPL-3.0.
- `pyrrhic-rs` is MIT and pure Rust, so it clears D-4 and needs no FFI — which also means no second
  unsafe-allowlist crate beside D-25's inference. It is a young, small crate porting the Pyrrhic C
  library, so **its upstream provenance chain is verified at adoption rather than assumed.**

## Rejected

- **No tablebase knowledge at all** — nothing to audit and nothing to install, at the cost of the
  largest endgame gain available.
- **`shakmaty-syzygy`** — mature and popular, and `GPL-3.0-or-later`, disqualifying for a distributed
  permissive binary.
- **A C prober through FFI (Fathom)** — proven code, at the cost of a build dependency, `unsafe`, and
  a second allowlist crate.
- **Writing Voyager's own prober from the format documentation** — permissive by construction and
  squarely inside D-4's read-and-reimplement line, rejected as a multi-week project competing with
  search and evaluation work to reimplement what an MIT crate already provides.
- **Custom KRK/KBNK recognizers** — largely subsumed once Syzygy lands.

## Constrains

D-26's constant layout (already reserved), root move filtering, and `tbhits` reporting.

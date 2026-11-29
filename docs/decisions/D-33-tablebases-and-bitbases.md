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

## Amendment

**Amended 2026-11-29: the KPK bitbase cuts draws only (S7.3).** `search::kpk` holds the bitbase:
one bit per position, 24 KiB, set when the pawn's side wins. `examples/kpk_gen.rs` writes it, and
the engine embeds it as `kpk.bin`. A drawn KPK node below the root returns `draw_score` at once,
in negamax and in quiescence. A won one is searched as before, with no score in the tablebase
band:
- **Why no TB-band win.** Nothing scores the position after promotion (KQK, KRK) in that band.
  A KPK win scored there would outrank the net's eval of the queen it promotes to, and the
  engine would refuse to promote. Syzygy, which covers the promoted endings too, is what
  makes the band usable. It stays reserved for that, so INVARIANT 16 has nothing new to cover.
- **The generator.** Retrograde analysis to a fixed point. Promoting to a queen that the
  defending king can't take wins outright. Where a queen would stalemate, a rook mates, so the
  rule needs no underpromotion. Taking an undefended pawn draws, stalemate draws, and the
  rest follows from the children's values.
- **Verification.**
  - A unit test regenerates the table and compares it byte for byte.
  - A T1 test checks every entry against the engine's own move generator, so the generator's
    small move rules are not checked against themselves.
  - 2,005 random and hand-picked positions agreed with Stockfish 19 at depth 22 (655 draws,
    1,350 wins, no disagreement). That was a one-off comparison, with nothing taken from
    Stockfish (D-4).
- **The cost.** A popcount of the occupancy at every node, and one table bit at a KPK node. The
  `bench` count moved 0.14%, since KPK nodes are rare there. The patch was judged by a
  non-regression SPRT rather than a gain test, and passed it (OpenBench test 17, 788 games,
  +11.0 ± 13.4 Elo).

**Amended 2026-11-29: Syzygy through `pyrrhic-rs` 0.2.0 (S7.4).** `search::syzygy` wraps the
crate, exactly pinned. Voyager's use of it:
- **The option.** `SyzygyPath` (D-36) opens the tables. Control owns them, and every search
  thread borrows them through `Shared`, like the table.
- **WDL in the search.** It's probed in negamax below the root, outside singular searches and
  quiescence. The gate: at most as many pieces as the tables cover, no castling rights, and a
  halfmove clock of 0, the only clock at which WDL is exact under the fifty-move rule.
  - A win or loss scores `±(TB_WIN − ply)` in D-26's band. A cursed win or blessed loss is a
    draw through `draw_score`.
  - The result is stored at the single store site six plies deeper than the node, because it
    is exact at any depth.
  - The KPK bitbase stays, and is probed first, because it's cheaper.
- **DTZ at the root.** When the tables cover the root and `searchmoves` is empty, the root's
  best move by distance to zeroing is played without a search: one `info`, then the usual
  ponder/infinite wait. It converts, and the fifty-move rule can't intervene. Such a root
  starts no helper threads, because the DTZ probe needs the crate's handle unshared.
- **Bench.** Unaffected: it never opens tables. With `SyzygyPath` empty the engine searches
  exactly as before, so the patch was judged by a non-regression SPRT, and passed it
  (OpenBench test 18, 2,244 games, −0.5 ± 8.3 Elo).

**What adoption found**, the provenance check this record asked for:
- **License.** MIT (2024). The crate is transliterated from Pyrrhic (MIT, Andrew Grant), which
  descends from Fathom (MIT, basil, with modifications by Jon Dart). The chain is permissive, so
  INVARIANT 6 holds. It adds `libc` and `memmap2`.
- **It isn't safe Rust inside.** It's a c2rust transliteration: about 67 `unsafe` sites and
  `static mut` globals, behind a safe `TableBases` wrapper. Like `voyager-nnue`, it's a
  dependency outside the workspace's lint table, which D-2's amendment allows. The record's
  "pure Rust" was true; its suggestion that this meant no audit surface was not.
- **One instance per process.** A second open fails until the first closes, and the root
  (DTZ) probe refuses once the crate's handle is cloned. So `Syzygy` isn't `Clone`, and threads
  share it by reference.
- **A defect in 0.2.0.** Its `test_tb` reports a missing file as −1, which `init_tb` reads as
  present. So every table name up to seven pieces registers, `max_pieces` is always 7, and a
  wrong path opens without complaint. `Syzygy::open` works around it: it probes one
  capture-free position per piece count and takes the largest that answers. Probing a missing
  table fails once, and the crate then remembers it as missing. A wrong path is reported as
  having no tables. Worth reporting upstream; the workaround stays correct after a fix.
- **Two more, found in review.**
  - An empty path segment (a trailing `:`) makes its path splitter read past its buffer.
  - An empty path leaves its one-instance flag set for good.

  `open` drops empty segments and refuses an empty path before the crate sees either.
- **A fourth, found by S8.1's Windows build (2026-11-29).** The crate splits its path on `:` on
  every platform, so a Windows directory with a drive letter (`C:\syzygy`) can't reach it.
  - On Windows, `SyzygyPath` separates directories with `;` instead (`syzygy::PATH_SEPARATOR`),
    the convention other engines use there.
  - A directory that still contains a `:` is refused with an error saying to leave out the drive
    letter. `\syzygy` on the engine's drive, or a path relative to its working directory, works.
  - Linux is unchanged. No search code changed, so there was no SPRT; the path handling is
    tested on both separators on every platform. A
  truncated or corrupt table file can still panic a probe inside the crate. Control's panic path
  still sends one `bestmove`, but a panic while the crate's mutex is held poisons it for every
  later probe. Only tables checked against their published checksums should be used.
- **Verification.**
  - WDL agrees with the KPK bitbase on every legal KPK position with a halfmove clock of 0.
    Two independent implementations, so each checks the other.
  - A KBNvK start converts to mate within the fifty moves against the tables' best defence.
  - These tests read the tables from `VOYAGER_SYZYGY`, the 3-4-5-man set (290 files, checked
    against lichess's sha256 list), and skip without it.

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

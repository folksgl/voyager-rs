#!/usr/bin/env bash
# SessionStart(compact): re-state the invariants compaction tends to drop.
cat >/dev/null
cd "${CLAUDE_PROJECT_DIR:-.}" || exit 0
cat <<'TXT'
voyager-rs invariants (from CLAUDE.md, re-injected after compaction):
- The engine is ONE crate, crates/voyager (lib + bin). Modules layer one way:
  board <- movegen <- eval <- search <- control; notation and uci are codecs (D-5).
- Unbuilt pieces are inert STUB(Sx.y) seams with final signatures: `grep -rn "STUB(S" crates/voyager/src`.
- src/main.rs is the ONLY place that owns I/O. std::io appears nowhere else in src/.
- Position's bitboards and mailbox are private to board::position; empty/put/setters/
  legality checks are pub(crate). The public API is the read accessors — don't widen it.
- A new PACKAGE needs deps the engine must not link (only D-29's tuner, not yet built).
  Dev tools are examples/ (perft, magic_search, timing, sprt). A new MODULE is the answer
  to everything else.
- uci is a codec (Command: FromStr, Response: Display, plus D-38 resolve) — no I/O, no state.
- control owns game state and the search lifecycle; exactly one bestmove per go (INVARIANT 32).
- No unwrap outside #[cfg(test)]; thiserror in the lib, anyhow only in src/main.rs.
- Hooks run clippy and the full verify loop automatically — don't run them by hand.
- Start a build item with `python3 docs/decisions/status.py --next [ID]` (row, decisions, invariants).
- Per-module detail is in .claude/rules/*.md (loads on reading a file in that module);
  docs/uci.md and docs/fen.md are the spec authority — read them, don't recall.
TXT
echo "Recent commits:"
git log --oneline -5
exit 0

#!/usr/bin/env bash
# SessionStart(compact): re-state the invariants compaction tends to drop.
cat >/dev/null
cd "${CLAUDE_PROJECT_DIR:-.}" || exit 0
cat <<'TXT'
voyager-rs invariants (from CLAUDE.md, re-injected after compaction):
- The engine is ONE crate, crates/voyager (lib + bin). Modules layer one way:
  board <- movegen <- eval <- search; notation and uci are leaf codecs (D-5).
- src/main.rs is the ONLY place that owns I/O. std::io appears nowhere else in src/.
- Position's bitboards and mailbox are private to board::position; empty/put/setters/
  check_legality are pub(crate). The public API is the read accessors — don't widen it.
- A new PACKAGE needs deps the engine must not link (D-40 perft harness, D-29 tuner).
  A new MODULE is the answer to everything else.
- uci is a codec only (Command: FromStr, Response: Display) — no I/O, no search.
- No unwrap outside #[cfg(test)]; thiserror in the lib, anyhow only in src/main.rs.
- Hooks run clippy and the full verify loop automatically — don't run them by hand.
- Per-module detail is in .claude/rules/*.md (loads on reading a file in that module);
  docs/uci.md and docs/fen.md are the spec authority — read them, don't recall.
TXT
echo "Recent commits:"
git log --oneline -5
exit 0

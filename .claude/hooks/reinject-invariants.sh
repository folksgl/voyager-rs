#!/usr/bin/env bash
# SessionStart(compact): re-state the invariants compaction tends to drop.
cat >/dev/null
cd "${CLAUDE_PROJECT_DIR:-.}" || exit 0
cat <<'TXT'
voyager-rs invariants (from CLAUDE.md, re-injected after compaction):
- voyager-core has NO dependencies; shared types go there, not into cross-crate deps.
- voyager-uci is a codec only (Command: FromStr, Response: Display) — no I/O, no search.
- Nothing depends on crates/engine. Search stays there until it warrants voyager-search.
- No unwrap outside #[cfg(test)]; thiserror in libs, anyhow only in crates/engine.
- Hooks run clippy and the full verify loop automatically — don't run them by hand.
- Per-crate detail is in .claude/rules/*.md (loads on reading a file in that crate);
  docs/uci.md and docs/fen.md are the spec authority — read them, don't recall.
TXT
echo "Recent commits:"
git log --oneline -5
exit 0

---
name: uci-session
description: Drive the voyager binary through a scripted UCI session and check the responses against the protocol — beyond the uci/isready/quit smoke test. Use to confirm protocol behavior end-to-end after changing the engine loop or the UCI codec.
disable-model-invocation: true
---

# UCI conformance session

`cargo test` covers the codec in isolation. This checks the thing the codec cannot see: that
the binary reads a real pipe, answers in the right order, and exits.

## Run it

```sh
printf 'uci\nisready\nucinewgame\nnosuchcommand\ndebug on\nnosuchcommand\nposition startpos moves e2e4\ngo depth 4\nisready\nquit\n' |
  cargo run -q -p voyager
```

Feed the whole script through one pipe — the engine must handle commands arriving faster
than it answers, which is how a GUI actually drives it.

## What must hold

- `uci` produces `id name ...`, `id author ...`, then `uciok`, in that order. The name line
  carries the crate version.
- `isready` produces exactly one `readyok`, every time it is sent, including after other
  commands.
- Unrecognized input is ignored and the session continues. It must never panic, abort, or
  stop answering. A line with no command keyword produces nothing, unless `debug on` is in
  effect, when it produces `info string unknown command: ...`. A recognized command with
  bad arguments always produces `info string bad arguments for ...`.
- `ucinewgame`, `debug` and a `stop` with no search running produce no output and no error.
- `go` produces at least one `info` line, then exactly one `bestmove <move>`, and the move is
  legal in the position that was set. `isready` is answered at once, so its `readyok` may
  arrive before the search's lines.
- `quit` ends the process with exit status 0, promptly, without waiting on more input.
- Nothing is buffered past its command: each response is flushed before the next line is
  read. A missing flush shows up as output arriving only at exit, which this pipe would
  still pass — to check it specifically, send `uci` alone with the pipe held open.

## Extending it

Every command in `docs/uci.md` is implemented. Add lines for what the change touched:
`setoption name Hash value 64`, `go wtime ... btime ...`, `go infinite` followed by `stop`,
`go ponder` followed by `ponderhit`, or `go perft 4`, which prints divide and a total and
emits no `bestmove` (D-35). Until the root search lands (S4.5), `go` answers with the first
legal root move, so assert legality, not quality.

`docs/uci.md` is the authority for token spelling and required ordering — consult it rather
than recalling the protocol.

## Report

Say which commands were exercised, which assertions held, and which were skipped. If something failed, quote the actual transcript line next to the
expected one.

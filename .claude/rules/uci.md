---
paths:
  - "crates/uci/**/*.rs"
---

# voyager-uci

- **Codec only.** The public surface is `Command: FromStr` and `Response: Display`, nothing
  more. No `std::io`, no event loop, no search state, no engine identity — the binary in
  `crates/engine` owns all of that and passes strings in and out.
- Consult `docs/uci.md` for exact token spelling, argument order, and which responses are
  required rather than recalling the protocol from memory. Token text is not negotiable;
  a GUI parses it literally.
- Unknown input is not fatal: the protocol requires the engine ignore what it doesn't
  understand, so parse failures return `UciParseError` for the caller to report as
  `info string ...` — they never panic and never abort the loop.
- Parse errors are `UciParseError` (`thiserror`). Use `BadArguments` when the command was
  recognized but its arguments were malformed, `Unknown` only when the head token isn't a
  command at all.
- Every `Command` variant needs round-trip coverage: a parse test for the accepted spelling
  and one for the malformed form. Every `Response` variant needs a `Display` test asserting
  the exact wire line.

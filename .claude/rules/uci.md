---
paths:
  - "crates/voyager/src/uci/**/*.rs"
---

# uci (src/uci/)

- **Codec only, both directions.** The public surface is `Command: FromStr + Display`,
  `Response: Display + FromStr` and the plain data types they carry (`Go`, `Register`, `Info`,
  `OptionDecl`, ...), plus one position-aware function:
  `resolve`, which D-38 places here. It matches a move token against `movegen::generate` +
  `is_legal`, and it never rebuilds a move from board rules. No `std::io`, no event loop, no
  search state, no engine identity. `control` owns the state and `src/main.rs` owns the I/O.
- Parsing follows `docs/uci.md` §2.5. Leading unknown tokens are skipped up to the first
  command keyword (rule 13). Trailing tokens after an argument-free command are ignored
  (rule 16). An unknown token inside an argument list is `BadArguments` (rule 14).
- Consult `docs/uci.md` for exact token spelling, argument order, and which responses are
  required rather than recalling the protocol from memory. Token text is not negotiable;
  a GUI parses it literally.
- Unknown input is not fatal: the protocol requires the engine ignore what it doesn't
  understand, so parse failures return `UciParseError` — they never panic and never abort the
  loop. `control` reports `BadArguments` as `info string ...` and ignores `Unknown` (rule 13)
  unless `debug` is on.
- Raw tails (`info string`, a `string` option's default, §2.3) are cut from the original line
  through `lex`'s token offsets, never rejoined from tokens.
- Parse errors are `UciParseError` (`thiserror`). Use `BadArguments` when the command was
  recognized but its arguments were malformed, `Unknown` only when the head token isn't a
  command at all.
- Every `Command` and `Response` variant needs round-trip coverage (`to_string().parse()`
  gives the value back), a parse test for the accepted spelling and one for the malformed form.
  Every `Response` variant also needs a `Display` test asserting the exact wire line.

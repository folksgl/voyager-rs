---
paths:
  - "crates/engine/**/*.rs"
---

# voyager (crates/engine)

- The only crate that owns I/O. stdin/stdout, the UCI event loop, and process lifetime live
  here; parsing and rendering stay in `voyager-uci`.
- The only crate allowed `anyhow`. Libraries return `thiserror` enums; this binary is where
  they get flattened into `Result<()>`.
- **Nothing depends on this crate.** If something here looks reusable, it belongs in a
  library crate — move it rather than adding a dep edge inward.
- Search stays here until it is large enough to warrant its own `voyager-search` crate. That
  extraction is a deliberate decision, not something to do incrementally.
- Flush stdout after each command's output; a GUI reading a pipe will otherwise hang waiting
  on a response the engine has already written.
- Keep the loop free of panics: a parse error is reported as `info string {error}` and the
  loop continues. No `unwrap` outside `#[cfg(test)]`.

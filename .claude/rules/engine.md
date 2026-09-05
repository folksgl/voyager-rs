---
paths:
  - "crates/voyager/src/main.rs"
---

# The `voyager` binary target (src/main.rs)

- The only place in the workspace that owns I/O. stdin/stdout, the UCI event loop, and process
  lifetime live here; parsing and rendering stay in the `uci` module. `std::io` must not appear
  anywhere else under `src/` — CI greps for it (INVARIANT 3).
- The only place allowed `anyhow`. The library returns `thiserror` enums; this binary is where
  they get flattened into `Result<()>`.
- **Nothing can depend on this target.** If something here looks reusable, it belongs in a
  library module — move it rather than reaching for it from the lib.
- Keep it thin: this is wiring, not logic. Search lives in the `search` module (D-5).
- Flush stdout after each command's output; a GUI reading a pipe will otherwise hang waiting
  on a response the engine has already written.
- Keep the loop free of panics: a parse error is reported as `info string {error}` and the
  loop continues. No `unwrap` outside `#[cfg(test)]`.

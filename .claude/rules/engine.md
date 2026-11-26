---
paths:
  - "crates/voyager/src/main.rs"
---

# The `voyager` binary target (src/main.rs)

- The only place in the workspace that owns I/O. stdin (the reader thread), stdout (the writer
  thread, its only owner) and process lifetime live here; the control loop is
  `control::Engine::run`; parsing and rendering stay in the `uci` module. `std::io` must not appear
  anywhere else under `src/` — CI greps for it (INVARIANT 3).
- The only place allowed `anyhow`. The library returns `thiserror` enums; this binary is where
  they get flattened into `Result<()>`.
- **Nothing can depend on this target.** If something here looks reusable, it belongs in a
  library module — move it rather than reaching for it from the lib.
- Keep it thin: this is wiring, not logic. Search lives in the `search` module (D-5).
- The writer flushes after every line; a GUI reading a pipe will otherwise hang waiting on a
  response the engine has already written.
- Keep the threads free of panics: the reader passes every parse result (except blank lines)
  to the control loop, which decides how to report it, and bad bytes are decoded lossily
  rather than ending the process. No `unwrap` outside `#[cfg(test)]`.

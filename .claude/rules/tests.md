---
paths:
  - "crates/**/*.rs"
---

# Testing and lints

- No `unwrap` or `expect` outside `#[cfg(test)]`. In tests they are fine and preferred over
  noisy matching.
- Unit tests live in a `#[cfg(test)] mod tests` at the bottom of the file they cover, using
  `use super::*;`.
- Prefer table-driven cases — a slice of `(input, expected)` looped over — when a behavior
  has more than two interesting inputs. One `#[test]` per behavior, not per input.
- Doc examples compile and run as tests. A public function with a `# Errors` section should
  usually have one; keep them short and assert something.
- `clippy::pedantic` is a workspace lint. Common ones to write around rather than allow:
  `must_use_candidate` on getters, `missing_errors_doc` on fallible public fns,
  `module_name_repetitions` in type names. Reach for `#[allow]` only with a comment saying
  why, and scope it to the item.

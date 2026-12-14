---
name: snapbox-testing
description: Write or review snapbox assertions for Rust CLI process tests, including exit status, stdout, stderr, and cross-platform path matching. Use when replacing manual output parsing or narrowing snapshot wildcards.
---

# Snapbox process assertions

Use the [testing guide](../../../docs/dev/testing.md#make-the-assertion-explain-the-contract)
to choose the assertion. Keep Cucumber expectations in the feature file.

For `moon` integration tests, [`moon_cmd`](../../../crates/moon/tests/mod.rs)
configures the test binary, environment, and fixture paths. Check status and
each relevant stream directly. For example, [this test](../../../crates/moon/tests/test_cases/moon_test/mod.rs)
checks the count because a driver that skips the test can still exit successfully.

```rust
let dir = Fixture::readonly("moon_test");
moon_cmd(&dir)
    .args(["-C", "async_test_inline", "test"])
    .assert()
    .success()
    .stdout_eq("Total tests: 1, passed: 1, failed: 0.\n");
```

- For errors, use `.failure()` and check the intended stream with
  `.stderr_eq(...)` or `.stdout_eq(...)`. The
  [driver diagnostics tests](../../../crates/moon/tests/test_cases/test_driver_diagnostics/mod.rs)
  cover both rendered and raw errors, including the empty stream.
- Snapbox normalizes path separators and newlines. Use `[..]` within a line
  (e.g. `[..]/collision.mbt:2:1`) and `...` on its own line for variable lines.
  Keep diagnostic text, meaningful path suffixes, and ordering visible.
- Reuse existing [stack trace redactions](../../../crates/moon-test-util/src/stack_trace.rs)
  before writing custom normalizers. Split platform expectations only when
  behavior differs.

Edit plain string literals by hand. For updatable inline snapshots, use
`snapbox::str!` and follow [Run and review](../../../docs/dev/testing.md#run-and-review).
Limit `SNAPSHOTS=overwrite` to a filtered test after confirming the intended
change, inspect the diff, and rerun without the variable.

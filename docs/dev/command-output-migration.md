# Command output migration

Track open work here. [ADR 0004](../adr/0004-separate-command-results-from-user-logs.md)
defines the channel rules. The [CLI lifecycle](design/cli-execution-lifecycle.md#moon-command-and-output-selection)
covers dispatch and machine-readable results. Migrate one command family at
a time and preserve output bytes and default verbosity unless a behavior
change is explicit and tested.

## Remaining work

### CO-3 — Self-contained commands

Migrate direct result writes in `version`, `whoami`, `explain`, shell
completion and other leaf commands. Preserve machine-readable bytes and
classify any remaining direct writes, including child process passthrough.

### CO-6 — Package management

Finish CO-3 before closing this slice. Move remaining presentation out of
`mooncake`, including [workspace messages](../../crates/mooncake/src/pkg/work.rs).
Check add, fetch, install, update and registry notifications for direct
writes. Classify every remaining stdout and stderr write in `mooncake`.

### CO-7 — Build execution

Route durable build summaries through `UserLog`
and build reports through result writers. Preserve child output bytes on the
original channels and keep concurrent progress in its own renderer. Document
any remaining executor writes as passthrough or progress.

### CO-8 — Final inventory

After CO-6 and CO-7, classify remaining production print macros and direct
stream handles. Once categories are stable, add a lightweight check or a
documented allowlist. Record the final rules in the developer reference
and retire this roadmap.

## Verification

Use the public `moon` process to assert stdout and stderr separately.
Add writer-based tests for renderers with significant formatting branches.
Run focused integration tests, formatting and affected crate checks for
each change. Run workspace checks at milestones.

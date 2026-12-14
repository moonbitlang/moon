# Command output migration

[ADR 0004](../adr/0004-separate-command-results-from-user-logs.md) defines
channel ownership. This roadmap tracks the remaining migration work. Move
one command family at a time and preserve its output and default verbosity
unless the change explicitly describes and tests a new behavior.

## Completed work

| Slice | What callers can rely on |
| --- | --- |
| CO-1 | [`CommandOutput::write_result`](../../crates/moonutil/src/command_output.rs) locks stdout for one logical result and propagates write failures. The `moon info` backend comparison stays visible under `--quiet`. |
| CO-2 | Dispatch supplies one command-owned `CommandOutput`. Help, argument errors and early failures keep their bootstrap paths. |
| CO-4 | The command's [`UserLog`](../../crates/moonutil/src/user_log.rs) owns filtered operational messages. `UserDiagnostics` has been removed. |
| CO-5 | Dry runs and graph reports use writers. Combined command previews share a stdout lock. The test-only graph dump remains a file written after successful rendering. |

## Constraints for remaining changes

- Return data to the CLI or give the renderer a writer. Keep output policy
  out of build planning. Pass `UserLog` only to operations that emit events.
- Command Results stay visible under `--quiet`. Quiet logs include only
  errors. Keep informational messages unlabelled and retain warning and
  error labels. Apply `--deny-warn` independently of log filtering.
- Each destination controls its own ANSI styling. Test stdout and stderr
  redirection independently.
- Commands promising one complete machine-readable result can capture
  filtered User Logs after dispatch and include them in order alongside
  returned diagnostics. Keep stderr empty in that mode by suppressing
  terminal progress and tracing output. See the
  [CLI lifecycle](design/cli-execution-lifecycle.md).

## Remaining work

### CO-3 — Self-contained commands

Migrate direct result writes in `version`, `whoami`, `explain`, shell
completion and other leaf commands. Preserve machine-readable bytes and
classify any remaining direct writes, including child process passthrough.

### CO-6 — Package management (in progress)

[`moon tree`](../../crates/moon/src/cli/tree.rs) renders text and JSON from
the resolved graph. [HTTP registry updates](../../crates/moon/src/cli/update.rs)
also render returned data through `write_result`.

Finish CO-3 before closing this slice. Move remaining presentation out of
`mooncake`, including [workspace messages](../../crates/mooncake/src/pkg/work.rs).
Check add, fetch, install, update and registry notifications for direct
writes. Classify every remaining stdout and stderr write in `mooncake`.

### CO-7 — Build execution

CO-4 and CO-5 are complete. Route durable build summaries through `UserLog`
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

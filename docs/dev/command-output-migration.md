# Command Output Migration

Status: accepted; CO-1, CO-2, CO-4, and CO-5 complete

## Goal

Every MoonBuild-authored Command Result and User Log has one explicit owner and follows the same channel, filtering, formatting, and error policy, while Process Passthrough, Progress Displays, and tracing remain explicit separate mechanisms.

The migration must preserve observable command behavior unless a slice names and tests an intentional change. Each slice should be independently reviewable and leave the tree ready for the next slice.

Splitting stdout from stderr is independent from normalizing default verbosity. The quiet user-log level is error-only, whether selected explicitly or by a command default, but commands such as `moonx` may retain a quieter default until a later slice deliberately changes it.

## Interface Shape

`moonutil` should expose a `CommandOutput` facade constructed from the command's user-log level. Its intentionally small interface is:

- borrow its `UserLog` for filtered stderr messages;
- run one closure against locked stdout to render a fallible Command Result.

The stdout operation should preserve the renderer's result type, propagate its `std::io::Write` failures, and hold the lock for the entire logical result. It should not grow methods for every output format.

Both standard-stream boundaries are adaptive. Renderers emit ANSI styles, and the stdout or stderr writer retains or strips them according to that destination's terminal and environment policy. Color detection must not consult a different global stream: stdout and stderr may be redirected independently.

Renderers below the CLI seam should accept a writer. Library operations should return data when the CLI owns presentation. A lower-level operation may accept `UserLog` when emitting a user-facing event is inherently part of that operation, but pure build planning should not depend on `CommandOutput`.

The facade does not own Process Passthrough, Progress Displays, compiler diagnostics, or tracing. Those paths have different byte-preservation, concurrency, terminal, and configuration contracts and should be migrated only within their own seams.

## Behavioral Policy

| Communication | Channel | Filtered | Write policy | Initial owner |
| --- | --- | --- | --- | --- |
| Command Result | stdout | never | return failures | `CommandOutput` |
| User Log | stderr | by user-log level | best effort, matching `UserLog` | `UserLog` |
| Process Passthrough | original child channel | never | preserve bytes and ordering as far as the executor permits | run/build executor |
| Progress Display | terminal stderr | quiet-aware | renderer-specific lifecycle | progress renderer |
| tracing | configured tracing sink | `RUST_LOG`/trace configuration | tracing subscriber policy | tracing setup |

`UserLog` is the sole owner of filtered user-facing stderr. Informational messages are rendered as bare lines, while warnings and errors retain their canonical labels.

The quiet user-log level follows `UserLog` and suppresses warnings. Default levels and informational formatting remain command-specific until affected command snapshots make any intended behavior change visible.

After argument parsing selects a command, commands that promise one complete machine-readable result are a scoped exception to the usual channel mapping: the CLI may construct a capturing `UserLog`, preserve its level filtering and event order, and serialize those events inside the stdout Command Result. Help and argument-parse failures remain on the parser's native output path. Build executors return compiler diagnostics as data for the same final render; they do not receive `CommandOutput`. Such a mode must suppress terminal progress and tracing output so stderr remains empty.

## Slices and Blocking Edges

### CO-1: Prove the seam with `moon info`

Status: complete

Blocks: CO-2, CO-3

- Add `moonutil::CommandOutput` composed with `UserLog`.
- Route the existing `moon info` backend-difference report through one locked stdout writer closure.
- Make `UserDiagnostics` a compatibility adapter over `UserLog`, without changing which commands default to quiet.
- Make ANSI styling follow the actual stdout or stderr destination instead of global stdout detection.
- Keep build execution output on its current paths.
- Test the public `moon` process seam: backend differences remain on stdout under `--quiet`, while a known warning is filtered on stderr.
- Unit-test `UserLog` filtering and destination-controlled ANSI rendering.
- Done when `moon info` contains no direct stdout macro or handle access and its existing output remains compatible.

### CO-2: Establish command-level construction

Status: complete

Blocked by: CO-1

Blocks: CO-4, CO-5

- Construct one `CommandOutput` after universal flags and workspace setup are known.
- Pass references through command dispatch so migrated commands can receive the command-owned log without reconstructing its policy.
- Keep early argument/help and pre-dispatch failures on explicit bootstrap output paths.
- Done when commands can receive the output context without reconstructing output policy.

### CO-3: Migrate self-contained result commands

Blocked by: CO-1

Blocks: CO-6

- Migrate one command family per change: `version`, `whoami`, `explain`, shell completion, and other leaf commands.
- Keep machine-readable output byte-for-byte stable and add channel assertions where missing.
- Prefer a renderer taking a writer when a command emits more than one fragment.
- Done when the selected command family has no unclassified direct stdout writes.

### CO-4: Replace `UserDiagnostics`

Status: complete

Blocked by: CO-2

Blocks: CO-6, CO-7

- Pass the command-owned `UserLog` through every build-facing command family.
- Preserve each command's current default log level; pin error-only `--quiet` and the bare informational-message policy.
- Emit operational events through the invocation's `UserLog`. Domain errors and warnings remain data; callers convert them to diagnostics or User Logs instead of capturing log messages to recover results.
- Keep output policy out of build planning configuration by passing `UserLog` only to operations that emit events.
- Apply `--deny-warn` as diagnostic policy, independently of User Log filtering. Extending it to previously unnumbered warnings is a separate behavior change.
- Delete `UserDiagnostics` after its last caller moves; do not keep it as a permanent wrapper over `UserLog`.
- Done when `UserDiagnostics` is removed and all user-authored log sites use the shared level policy.

### CO-5: Migrate dry-run and graph Command Results

Status: complete

Blocked by: CO-2

Blocks: CO-7

- Route dry-run commands, graph exports, and other build reports through writer-based renderers.
- Preserve which reports intentionally use stdout versus stderr.
- Keep planning data independent from CLI output types.
- Render directly composed graph-plus-command previews, such as `run` and
  `cram`, under one stdout lock.
- Keep the test-only graph dump as an explicit file side effect after successful
  dry-run rendering.
- Done when Rupes Recta and legacy dry-run output share the Command Result policy without sharing renderer implementation unnecessarily.

### CO-6: Move package-manager presentation to the CLI seam

Status: in progress

Blocked by: CO-3, CO-4

- Replace `mooncake` direct result printing with returned report data or writer-based rendering.
- Pass `UserLog` only to operations whose user-facing events occur during long-running work such as downloads.
- Migrate add, fetch, tree, work, update, install, and registry notifications in small command-family changes.
- Done when `mooncake` has no unclassified direct stdout or stderr writes.

`tree` has been migrated: `mooncake::pkg::tree::tree` returns the resolved
graph, and `moon` renders the text tree and the `--json` command result through
`CommandOutput` (`crates/moon/src/cli/tree.rs`).

### CO-7: Classify build execution output

Blocked by: CO-4, CO-5

Blocks: CO-8

- Separate durable build summaries from Progress Displays and Process Passthrough.
- Migrate durable summaries to `UserLog` and build reports to writer-based Command Results.
- Keep child stdout/stderr forwarding byte-preserving and keep concurrent progress behind its own renderer seam.
- Cover both Rupes Recta and the legacy engine in each applicable behavior test.
- Done when every executor print site is either migrated or documented as passthrough/progress.

### CO-8: Close the inventory

Blocked by: CO-6, CO-7

- Classify remaining production print macros and direct standard-stream handles.
- Add a lightweight repository check or documented allowlist only after the categories are stable.
- Update developer reference documentation with the final ownership rules and remove this migration roadmap.
- Done when new unclassified MoonBuild-authored output is difficult to introduce accidentally.

## Remaining Diagnostic Ownership Work

- Extend `moon check`'s phase-boundary warning policy to the remaining commands. Reporting failures must stay distinct from promoted warnings; preserve domain errors alongside already delivered diagnostics. Check and fix collection now select their continuation policy explicitly, independently of source retention.
- Give each check attempt ownership of its parsed manifest inputs, independently of output lifetime and format.
- Remove output reconstruction in nested operations such as standalone builds and check's formatting pass. Keep output setup at the invocation owner.
- Let callers convert package warnings once RR project resolution exposes domain warnings independently of its reporter and User Log, including on failure. The package solver already produces domain warnings without either output interface.

For each slice, preserve diagnostic identity, warning policy, output channels, and diagnostics collected before a failure. Do not merge domain warnings into a universal logging model.

## Review and Verification Per Slice

Use the public `moon` process as the primary test seam and assert stdout and stderr separately. Add renderer tests only when formatting logic has meaningful branches that are cheaper to exercise through an injected writer. Every slice should run its focused integration tests, formatting, and the affected crate checks before review; broader workspace verification belongs at milestone boundaries.

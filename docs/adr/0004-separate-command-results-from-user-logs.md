---
status: accepted
---

# Separate Command Results from User Logs

MoonBuild will place a small `CommandOutput` interface at the CLI orchestration seam. It will own the command's `UserLog` and provide fallible, locked writes for Command Results on stdout, while renderers below that seam accept a writer and library code prefers returning values. The stdout and stderr boundaries use adaptive streams, so each destination independently decides whether to retain ANSI styling. Process Passthrough, Progress Displays, and tracing remain separate because combining their different filtering, ordering, and byte-preservation requirements would create a mode-switched interface and make incremental migration unsafe.

## Consequences

- `--quiet` and `--verbose` affect User Logs but never suppress a Command Result.
- The quiet user-log level is error-only, whether selected explicitly or by a command default. Commands may retain different default user-log levels while they migrate.
- Command Result write failures are returned to the command instead of being discarded.
- One logical result can hold the stdout lock for its complete render, preventing MoonBuild-authored fragments from interleaving.
- Color follows the actual destination channel. Redirecting stdout does not disable color on an interactive stderr, and redirecting stderr does not affect stdout.
- The build engines do not receive the whole `CommandOutput` merely to print; they return data or accept the narrower `UserLog` or writer their operation requires.
- Domains own their errors and warnings, retaining the context needed by callers. Callers choose how to convert them into diagnostics, User Logs, or other results. Diagnostic policy and execution decisions do not depend on the output destination or User Log level.
- Business operations neither construct temporary User Logs nor inspect their levels to control behavior. Output configuration belongs to the invocation owner, and filtering belongs to the output implementation.
- Existing direct output migrates command by command. Explicitly classified passthrough, progress, and tracing sites are not mechanical conversion targets.
- After CLI argument parsing selects a command, a command whose contract is one machine-readable result may capture its filtered User Logs at the CLI seam and embed them in that Command Result. Help and argument-parse failures retain the CLI parser's native output. In the machine-readable command mode, terminal-only progress and tracing output are suppressed, while lower layers still receive only `UserLog` or return structured data.

## Considered Options

- A generic output trait spanning stdout, stderr, progress, child processes, and tracing was rejected because callers would need to understand unrelated modes and ordering rules.
- Generic or boxed writers stored throughout the build graph were rejected because they would spread lifetime, synchronization, and object-safety concerns through planning code that does not own CLI output policy.
- Replacing every print site in one rewrite was rejected because output compatibility could not be reviewed or bisected one command family at a time.

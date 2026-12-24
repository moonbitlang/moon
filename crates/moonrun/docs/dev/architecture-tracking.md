# Moonrun architecture tracking

Open work for Moonrun and its execution handoff with Moon/moonx. Build-system
work belongs in the [MoonBuild guide](../../../../docs/dev/README.md).
The [design map](design/README.md) links to the contracts under
[ADR 0012](../adr/0012-preserve-embeddability-and-runtime-owned-host-semantics.md).
Remove completed items. Use the [boundary review](design/runtime-architecture.md#reviewing-a-boundary)
when deciding where an implementation belongs.

## Execution work

- [ ] **Native process members:** supervise authorized ordinary guest commands
  in Engine, including state inheritance, termination, wait, and reaping.
- [ ] **Guest moonrun execution:** extend Virtual spawn beyond moonx using the
  shared CLI grammar; load Wasm directly without a preparation helper.
- [ ] **Helper cancellation:** own and cancel build helpers and compiler
  descendants as one scope, reap them, and prevent cancelled artifact admission.
  Evaluate Unix process groups and Windows Jobs. Cooperative Moon/n2
  cancellation is a separate protocol.

See [execution ownership](design/execution-architecture.md#library-contract-and-execution-ownership)
and [artifact preparation](design/execution-architecture.md#artifact-preparation-and-command-selection).

## Authority work

- [ ] **Resource delegation:** explicitly rebind files, sockets, and directories
  across Runtimes while retaining identity and ownership; Handle copying is insufficient.
- [ ] **Rights attenuation:** restrict delegated rights, including stdio,
  consistently across async and WASI access.
- [ ] **Helper grants:** define authority for build helpers and descendants
  alongside helper lifecycle management.
- [ ] **Native execution grants:** define inherited and enforceable authority
  before admitting native children into Engine supervision.
- [ ] **SQLite auxiliary files:** account for effects beyond database-open checks.
- [ ] **TLS trust providers:** account for host trust-store and provider network access.
- [ ] **Clocks and randomness:** define exposure under restricted Runtimes.
- [ ] **Library initialization:** identify indirect effects and their owners,
  coordinating with the lifetime tasks below.

For each indirect-effect audit, record what is mediated, intentionally granted,
or outside mediation. See [resource delegation](design/authority-closure.md#resource-delegation),
[other host effects](design/authority-closure.md#other-host-effects), and the
[system-access inventory](system-access.md).

## Embedding work

- [ ] **Unix signal dispositions:** coordinate SIGPIPE and Worker cancellation
  handlers with the embedder and other Runtimes, separately from thread masks.
- [ ] **Windows Job ownership:** replace assigning the embedding process to a
  global Job Object with explicit child-group ownership.
- [ ] **Diagnostics:** let the embedder select the destination instead of writing
  directly to process stderr; preserve standalone CLI reporting.
- [ ] **Blocking operations:** identify synchronous calls that prevent teardown
  and give each a cancellation or explicit blocking contract.

See [process-wide dependencies](design/execution-architecture.md#process-wide-dependencies).

## Executable lookup

- [ ] **Compatibility:** define supported interpreted PATH/PATHEXT and
  command-line behavior, including differences from native lookup.
- [ ] **Windows special paths:** define Runtime-aware semantics before replacing
  rejection of drive-relative, rooted-without-drive, or device paths.
- [ ] **Trusted Moon identification:** establish which executable may receive
  private preparation handoffs; a basename alone is insufficient.
- [ ] **Stable identity:** define the guarantee between authorization, selection,
  and launch under concurrent path replacement.

See [executable lookup](design/runtime-semantics.md#choosing-executable-lookup).

## Sequencing and deferred questions

Diagnostics and Unix signal coordination are independent.
Windows Job ownership, native supervision, helper cancellation,
and their grants share a child-lifecycle design but should ship separately.

[ADR 0013](../adr/0013-define-the-moonrun-core-at-the-ffi-boundary.md)
proposes an FFI boundary. [#2827](https://github.com/moonbitlang/moon/issues/2827)
asks whether Worker Jobs must make progress between guest calls.

Moon owns [moonx packaging](../../../../docs/dev/reference/moonx.md#distribution)
and [artifact publication](../../../../docs/dev/design/moon-run-process-lifecycle.md#supervised-artifact-delivery).
No crate split or executable dispatch change is scheduled here.

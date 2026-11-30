# Moonrun architecture tracking

Open work for Moonrun and its execution handoff with Moon/moonx. Build-system
work belongs in the [MoonBuild guide](../../../../docs/dev/README.md).
Contracts live in the [runtime architecture](design/runtime-architecture.md)
and [authority design](design/authority-closure.md), under
[ADR 0012](../adr/0012-preserve-embeddability-and-runtime-owned-host-semantics.md).
Remove completed items; Git retains their history.

## Principles

- Consolidate behavior with its semantic owner. Resolve each decision once;
  remove repeated inputs and parallel representations.
- Narrow internal interfaces while supporting real library consumers through
  explicit inputs and results. File moves and line counts alone are not goals.
- Keep native mechanisms separate from Runtime state, authorization, guest ABI,
  and scheduling. Make ownership through cancellation and teardown explicit.
- Preserve guest ABI and upstream behavior during cleanup. Treat capability or
  authority changes as separate design work, and retain upstream provenance.
- Prefer existing modules. Split a crate only for concrete isolation, reuse, or
  validation benefits.

## Execution work

- [ ] **Native process members:** supervise authorized ordinary guest commands
  in Engine, including state inheritance, termination, wait, and reaping.
- [ ] **Guest moonrun execution:** extend Virtual spawn beyond moonx using the
  shared CLI grammar; load Wasm directly without a preparation helper.
- [ ] **Helper cancellation:** own and cancel build helpers and compiler
  descendants as one scope, reap them, and prevent cancelled artifact admission.
  Currently preparation waits for helper exit. Moon/n2 cooperative cancellation
  is a separate protocol.

Contracts: [execution ownership](design/runtime-architecture.md#library-contract-and-execution-ownership)
and [artifact preparation](design/runtime-architecture.md#artifact-preparation-and-command-selection).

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

- [ ] **Winsock lifetime:** pair initialization and cleanup with owned lifetimes;
  unmatched guest calls must not release another Runtime's or the embedder's state.
- [ ] **Unix signal dispositions:** coordinate SIGPIPE and Worker cancellation
  handlers with the embedder and other Runtimes, separately from thread masks.
- [ ] **Windows Job ownership:** replace assigning the embedding process to a
  global Job Object with explicit child-group ownership.
- [ ] **Diagnostics:** let the embedder select the destination instead of writing
  directly to process stderr; preserve standalone CLI reporting.
- [ ] **Blocking operations:** identify synchronous calls that prevent teardown
  and give each a cancellation or explicit blocking contract.

Contract: [embedding](design/runtime-architecture.md#virtualization-and-inheritance).

## Executable lookup

- [ ] **Compatibility:** define supported interpreted PATH/PATHEXT and
  command-line behavior, including differences from native lookup.
- [ ] **Windows special paths:** define Runtime-aware semantics before replacing
  rejection of drive-relative, rooted-without-drive, or device paths.
- [ ] **Trusted Moon identification:** establish which executable may receive
  private preparation handoffs; a basename alone is insufficient.
- [ ] **Stable identity:** define the guarantee between authorization, selection,
  and launch under concurrent path replacement.

Contract: [lookup](design/runtime-architecture.md#virtualization-and-inheritance).

## Sequencing and deferred questions

Start with Winsock lifetime. Diagnostics and Unix signal coordination are
independent. Windows Job ownership, native supervision, helper cancellation,
and their grants share a child-lifecycle design but should ship separately.

Moonx executable packaging and artifact/policy handoff remain separate design
questions. No crate split or executable-dispatch change is scheduled here.

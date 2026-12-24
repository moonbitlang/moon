# Contributing to MoonBuild

Use this page to build and submit a change. For behavior-specific reading, use
the [developer index](README.md); for assertions and test boundaries, use
[Testing](testing.md).

## Set up and build

Install [Rust](https://www.rust-lang.org/tools/install) and use the
[pinned toolchain](../../rust-toolchain.toml). For
[MoonBit](https://www.moonbitlang.com/download/), prefer `nightly`.
Check the installed MoonBit version and initialize the pinned submodules
before development or updating snapshots.

```sh
moon version
git submodule update --init --recursive
cargo build
```

For an installed build, run `cargo install --path crates/moon`; add `--debug`
for a faster development build. Cargo installs into its configured binary
directory, which may differ from the MoonBit toolchain's binary directory.
Check which `moon` your shell resolves before testing an installed build.

## Source map

| Area | Entry points |
| --- | --- |
| CLI parsing and command orchestration | [`moon/src/cli`](../../crates/moon/src/cli), [`cli.rs`](../../crates/moon/src/cli.rs) |
| CLI build options and target selection | [`moon/src/cli/build_flags.rs`](../../crates/moon/src/cli/build_flags.rs), [`target.rs`](../../crates/moon/src/cli/target.rs), [`selection.rs`](../../crates/moon/src/cli/selection.rs) |
| `moon build` package scope and request selection | [`moon/src/cli/build/selection.rs`](../../crates/moon/src/cli/build/selection.rs) |
| Dry-run rendering | [`moon/src/dry_run.rs`](../../crates/moon/src/dry_run.rs) |
| Dependency sync and script declaration preparation | [`moonbuild/src/prepare`](../../crates/moonbuild/src/prepare) |
| Package discovery, package resolution, planning, and lowering | [`moonbuild-rupes-recta/src`](../../crates/moonbuild-rupes-recta/src/lib.rs) |
| Build operation and compilation configuration | [`moonbuild-rupes-recta/src/compile`](../../crates/moonbuild-rupes-recta/src/compile/mod.rs) |
| Package identities and import visibility | [`moonbuild-rupes-recta/src/pkg_name.rs`](../../crates/moonbuild-rupes-recta/src/pkg_name.rs) |
| Build sessions, module prebuild, and standalone Wasm compilation | [`moonbuild/src/compile`](../../crates/moonbuild/src/compile) |
| Build planning and external-input preparation | [`moonbuild/src/compile.rs`](../../crates/moonbuild/src/compile.rs) |
| Generated package metadata model | [`moonbuild-rupes-recta/src/metadata.rs`](../../crates/moonbuild-rupes-recta/src/metadata.rs) |
| Build metadata publication | [`moonbuild/src/metadata.rs`](../../crates/moonbuild/src/metadata.rs) |
| Execution Plans and n2 scheduling | [`moonbuild/src/execution`](../../crates/moonbuild/src/execution) |
| Compiler diagnostics and source rendering | [`moonbuild/src/execution/diagnostics.rs`](../../crates/moonbuild/src/execution/diagnostics.rs), [`diagnostics/render.rs`](../../crates/moonbuild/src/execution/diagnostics/render.rs) |
| Test invocation and result reporting | [`moon/src/run/runtime.rs`](../../crates/moon/src/run/runtime.rs), [`run/runtest/report.rs`](../../crates/moon/src/run/runtest/report.rs) |
| Test result data and expect/snapshot promotion | [`moon/src/run/runtest.rs`](../../crates/moon/src/run/runtest.rs), [`expect.rs`](../../crates/moon/src/run/runtest/expect.rs) |
| Package management and registry access | [`mooncake/src/pkg`](../../crates/mooncake/src/pkg), [`resolver`](../../crates/mooncake/src/resolver), [`registry`](../../crates/mooncake/src/registry) |
| Registry module and package coordinate parsing | [`mooncake/src/registry/path.rs`](../../crates/mooncake/src/registry/path.rs) |
| Module dependency synchronization | [`mooncake/src/pkg/sync.rs`](../../crates/mooncake/src/pkg/sync.rs) |
| Binary installation commands | [`moon/src/cli/deps.rs`](../../crates/moon/src/cli/deps.rs), [`install_binary.rs`](../../crates/moon/src/cli/install_binary.rs) |
| Shared package-management CLI and stdin payloads | [`mooncake/src/cli.rs`](../../crates/mooncake/src/cli.rs) |
| Module names and name/version validation | [`moonutil/src/module_name.rs`](../../crates/moonutil/src/module_name.rs) |
| Module sources and resolved dependency graphs | [`moonutil/src/resolution.rs`](../../crates/moonutil/src/resolution.rs) |
| Package data and JSON schema | [`moonutil/src/package.rs`](../../crates/moonutil/src/package.rs) |
| Manifest loading and in-memory package parsing | [`moonutil/src/manifest.rs`](../../crates/moonutil/src/manifest.rs), private package decoding and diagnostics in [`manifest/package.rs`](../../crates/moonutil/src/manifest/package.rs) |
| Dependency edits preserving manifest comments | [`mooncake/src/pkg/manifest_edit.rs`](../../crates/mooncake/src/pkg/manifest_edit.rs) |
| Paths, feature flags, and shared types | [`moonutil/src`](../../crates/moonutil/src) |
| Wasm runtime | [Moonrun developer guide](../../crates/moonrun/docs/dev/README.md) |
| Tests and their support code | [Test boundaries and examples](testing.md#choose-the-test-level) |

## Development conventions

- Present a plan for review before a refactor significantly changes how
  callers use an API. If no maintainer is available, isolate the refactor
  and report it afterwards.
- Instrument expensive operations with `tracing`. Use `thiserror` for typed
  library errors and `anyhow` for higher-level error handling.
- Check whether the workspace uses Jujutsu before committing. Keep each
  commit small and independently buildable.

### Planning and lowering changes

Use the [source map](#source-map) to locate the phase that owns the decision.
Before adding an abstraction, state the invariant it enforces. If all its
rules would otherwise live in one existing module, extend that module.

Plan the final representation before splitting work into commits. Replace or
shrink the old representation in the same PR. Keep optional renames separate
from behavior changes. Mark temporary compatibility types, boundary violations
and deferred deletions in source with a `FIXME` or `TODO` naming the condition
for removal.

## Validate a change

Start with the affected test using the commands in [Testing](testing.md#run-and-review).
Before submitting, run the repository checks:

```sh
cargo xtask
cargo test --workspace
```

On Linux, the profiling E2E tests require `perf` with DWARF unwinding support
and permission to record per-process `cpu-clock` events. The existing Linux CI
test job installs the kernel tools and sets `kernel.perf_event_paranoid=1`.

`cargo xtask` checks the test-driver template with Moon, Rust formatting, and
Clippy, using Moonrun's default V8 backend. Optional runtime backends are checked
by their dedicated CI jobs. The exact commands live
in [`xtask/src/ci.rs`](../../xtask/src/ci.rs). CI also checks spelling with
[typos](https://github.com/crate-ci/typos); see the
[CI workflow](../../.github/workflows/ci.yml) for platform coverage.

Use `hawkeye check` to verify license headers and `hawkeye format` to fix them.

Only update expected output for an intentional behavior change or a reviewed
test migration. [Snapshot review](testing.md#run-and-review) describes how to
target an update without rewriting unrelated expectations.

## Submit and merge

Before submitting, sign the Contributor Copyright Assignment Agreement (CCAA):

- Individuals: [sign online](https://moonbitlang.com/cla/moon).
- Corporations: download the
  [CCAA](https://github.com/moonbitlang/moon/blob/CCAA/MoonBit_Build_System_Contributor_Copyright_Assignment_Agreement_V1.0.pdf),
  sign it, and send it to jichuruanjian@idea.edu.cn.

Follow the [repository guidelines](../../AGENTS.md) and
[PR template](../../.github/PULL_REQUEST_TEMPLATE.md). Explain the problem,
why the change is correct, and the boundary of the change.

Keep semi-linear history: rebase the branch onto the latest `origin/main`, then
merge with a merge commit. On GitHub, choose **Update with Rebase** when updating
a PR branch. This preserves each PR as a contiguous sequence without merge
commits from branch updates.

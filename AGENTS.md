# Working on MoonBuild

## Find the relevant guidance

- For the `moon` CLI and build system, use
  [`$moon-development`](.agents/skills/moon-development/SKILL.md).
- For Moonrun runtime internals, start with the
  [Moonrun glossary](crates/moonrun/CONTEXT.md) and
  [developer guide](crates/moonrun/docs/dev/README.md).
- For setup and crate entry points, see [Contributing](docs/dev/contributing.md).
  Use the [pinned Rust toolchain](rust-toolchain.toml) and prefer MoonBit
  `nightly`. Check the installed MoonBit toolchain with `moon version`.
- Run `git submodule update --init --recursive` before development. Never
  update snapshots with missing or outdated submodules.

## Make changes

- Resolve each decision once in the phase that owns it, as soon as its inputs
  are available. Read external inputs only when needed and pass resolved
  decisions to later phases explicitly.
- Keep shared rules in one place. Prefer separate APIs for distinct operations
  over mode flags. Isolate unavoidable workarounds and document their constraints.
- Apply shared behavior consistently across commands.
- Present a plan for review before a refactor significantly changes how
  callers use an API. If no maintainer is available, isolate the refactor
  and report it afterwards.
- Use `tracing` to instrument expensive operations. Use `thiserror` for typed
  library errors and `anyhow` for higher-level error handling.
- Keep commits small and independently buildable. Check whether the workspace
  uses Jujutsu before committing. For regressions, reproduce the failure
  with a test before fixing it.

## Test and review

- Follow the [test-level guidance](docs/dev/testing.md#choose-the-test-level)
  and [E2E scenario principles](docs/dev/testing.md#write-e2e-tests-as-explained-scenarios)
  for new tests and migrations. Preserve intentional formatting in MoonBit fixtures.
- Choose [assertions](docs/dev/testing.md#make-the-assertion-explain-the-contract)
  by behavior. Use [`$snapbox-testing`](.agents/skills/snapbox-testing/SKILL.md)
  for direct process assertions in Rust. Keep Cucumber expectations in the feature.
- Follow [Run and review](docs/dev/testing.md#run-and-review) for focused tests
  and snapshot updates.
- Use the [repository checks](docs/dev/contributing.md#validate-a-change)
  before submission. For license headers, use `hawkeye check` and `hawkeye format`.

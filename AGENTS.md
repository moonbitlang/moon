# Working on MoonBuild

## Start here

- For Moon commands and builds, start with the [MoonBuild glossary](CONTEXT.md)
  and the [MoonBuild guide](docs/dev/README.md).
- For Wasm execution, start with the [Moonrun glossary](crates/moonrun/CONTEXT.md)
  and [Moonrun guide](crates/moonrun/docs/dev/README.md).
- Follow [Contributing](docs/dev/contributing.md) for setup, conventions and
  submission checks. Follow [Testing](docs/dev/testing.md) for tests and snapshots.
  Use [`$snapbox-testing`](.agents/skills/snapbox-testing/SKILL.md) for Rust process assertions.

## Change principles

- Resolve each decision once in the owning phase as soon as its inputs are
  available. Read external inputs only when needed and pass results explicitly.
- Share rules across commands. Prefer distinct APIs over mode flags.
  Isolate workarounds and explain their constraints.
- Follow the [review guidance](docs/dev/contributing.md#development-conventions)
  for significant API refactors. Reproduce regressions with a failing test first.

## Documentation principles

- Leave past project status in Git. Only architecture decision records (ADRs)
  should retain historical context, and only to explain design trade-offs.
- Apply MECE to design questions. Give each decision one home and cover
  the full scope without overlap. Link across Moon and Moonrun boundaries.
- Describe implemented behavior in references. Label design targets and open
  questions explicitly. Keep pending work in issues or trackers.
- Keep indexes short. Document each fact once and link to it elsewhere.
  Update indexes, incoming links and anchors when moving or splitting content.

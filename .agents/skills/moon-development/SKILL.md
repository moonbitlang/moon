---
name: moon-development
description: Use for implementation, design, review, diagnosis, and testing of the moon CLI and MoonBuild, including moonx and package management. Moonrun runtime internals have their own developer guide.
---

# Moon development

1. Start with the [MoonBuild glossary](../../../CONTEXT.md) for domain terms.
   Use the [developer index](../../../docs/dev/README.md) to select only the
   documents relevant to the task.
2. Use the [source map](../../../docs/dev/contributing.md#source-map) to
   locate the phase that owns the decision. Verify current behavior against
   the affected code and tests.
3. Distinguish implemented behavior from proposals and migration plans.
   Flag conflicts with accepted decisions or behavior references. Update
   [behavior references](../../../docs/dev/reference/readme.md) alongside
   changes to the behavior they describe. Update the
   [developer index](../../../docs/dev/README.md#keep-each-fact-in-one-place)
   when adding, moving, superseding, or changing the audience of a page.

## Before adding a planning or lowering abstraction

- Identify the invariant the new abstraction enforces. If removing the proposed
  module would put all its rules back in one existing module, extend that
  module instead.
- Plan the final model before splitting the change into commits. Replace or
  shrink the old representation within the PR. Keep optional renames separate
  from changes in behavior.
- Mark retained compatibility types, known boundary violations, and deferred
  deletions in source with a `FIXME` or `TODO` that states the removal condition.

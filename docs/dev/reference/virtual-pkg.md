# Virtual packages

Consumers compile against a shared contract. Each executable or test root
can select a different implementation when Moon plans its link inputs.

## Contract selection

[Discovery](../../../crates/moonbuild-rupes-recta/src/discover/prepare.rs)
records an existing `pkg.mbti` for a package declaring `virtual(has_default: ...)`.
[Package resolution](../../../crates/moonbuild-rupes-recta/src/pkg_solve/solve.rs)
resolves `virtual(implement: ...)` declarations and each consumer's
`overrides`. See [package declarations](modules-packages.md#high-level-constructs)
for the equivalent legacy options. Consumers import the virtual package.
A separate implementation cannot be imported directly.

When a local contract is required, [`build_parse_mbti`](../../../crates/moonbuild-rupes-recta/src/build_plan/builders.rs)
plans [package prebuild](prebuild.md) first. The package's `pkg.mbti` must
exist in the Package File Set or be an output of an action in the current
plan. A declaration for an inactive action cannot supply a missing contract.
Lowering records the selected path as an input so n2 can connect it to its
producer.

## Interface and body compilation

`BuildVirtual` runs `moonc build-interface` on `pkg.mbti` and provides
`VirtualContractMi`. When the contract imports an ordinary local package,
check and prove plans require its `CheckMi`. Build, run, test, bench and
bundle plans require its `BuildMi`. Compiling the contract requires no
imported `.core` files.

[Compiler command construction](../../../crates/moonbuild-rupes-recta/src/build_lower/lower_build.rs)
applies contract validation to source targets.

| Source target | Validation |
| --- | --- |
| Default body (`has_default: true`) | Check against its own contract with `-check-mi`. `moonc build-package` adds `-no-mi` to preserve the contract. |
| Separate implementation | Check against the virtual package's contract with `-check-mi` and `-impl-virtual`. |

Importers always use the contract. A local `.impl.mi` from checking an
implementation does not replace it. Test targets use the same contract
without repeating the source target's validation flags.
[`UserIntent::Test`](../../../crates/moonbuild-rupes-recta/src/intent.rs)
skips pure virtual packages and separate implementation packages as
direct test roots. See the
[compiler command snapshots](../../../crates/moon/tests/test_cases/virtual_pkg/mod.rs).

Two cases affect interface paths.

- With a prebuilt standard library, the installed contract `.mi` is an
  external input. Moon tracks the exact file used for imports or validation
  and skips local `BuildVirtual` for that contract. Building the standard
  library itself uses the local pipeline.
- In proof builds, `BuildVirtual` writes the contract under the backend's
  prove directory. `EmitProof` checks the default body against that contract
  and writes a separate proof interface alongside the `.mlw` under
  `_build/verif`. The two outputs must have distinct paths.

## Selecting implementations during planning

[`dfs_link_core_sources`](../../../crates/moonbuild-rupes-recta/src/build_plan/builders.rs)
looks up overrides on the root target's package. When the traversal reaches
a virtual package, it selects the override **before** visiting dependencies.
Without an override it uses the default body. If neither is available,
planning fails before linking.

For example, in the [transitive dependency test](../../../crates/moon/tests/test_cases/virtual_pkg_test/mod.rs),
`main` imports `virtual` directly and through `middle`, and overrides it
with `impl`. The implementation imports `dep`.

```mermaid
flowchart LR
    main --> middle
    main --> virtual
    middle --> virtual
    virtual -. selected for main .-> impl
    impl --> dep
```

The link inputs for `main` include both `dep.core` and `impl.core`, with the
dependency first. Replacing just the virtual package's filename in a finished
link command would miss `dep.core`. Planning a separate test root for
`middle` uses that root's own overrides.

# Workspace selection and command scope

Moon selects a project first. A command that operates on one module also
needs a selected member. This lets a command such as `moon tree` target one
member while using the workspace's dependency resolution and build layout.

## Manifest model

A [workspace manifest](../../../crates/moonutil/src/workspace.rs) is a
`moon.work` file with a single supported field, `members`.

```moonbit
members = ["./app", "./lib"]
```

Member paths are relative to the workspace root unless absolute. Moon
canonicalizes and deduplicates them. When writing the manifest, Moon uses
`/` separators for relative paths and preserves platform-specific absolute paths.

Each member has a `moon.mod` or `moon.mod.json`. Set `preferred_target` in
the module manifest. In `moon.work` it is an unknown field and parsing fails.
See the [workspace CLI tests](../../../crates/moon/tests/test_cases/workspace_basic/mod.rs).

## Selection

Most project commands start from the working directory after `-C`.
For a project path, `moon run` starts from the selector location, so
`moon run path/to/app` can find the project from outside it.
[Standalone inputs](arch.md#project-discovery-and-layout) have separate selection rules.

### `MOON_WORK`

| Value | Selection |
| --- | --- |
| Unset, empty or `auto` | Use automatic discovery below, subject to the deprecated fallback when unset. |
| `off` | Use the nearest enclosing module, even if its directory contains `moon.work`. Fail if there is no module. |
| Path to a `moon.work` file | Select that workspace, including from outside its tree. A directory is invalid. |

Setting `MOON_NO_WORKSPACE` emits a deprecation warning. An explicit
`MOON_WORK` takes precedence. When `MOON_WORK` is unset, any value of
`MOON_NO_WORKSPACE` other than `0` disables workspace discovery.

Pinning a workspace rejects a starting module outside its member list.
There is one exception. When the start point is inside the pinned workspace
and its nearest module encloses the entire workspace, Moon ignores that
outer module and selects the workspace without a member.

### Automatic discovery

Walk from the start directory towards the filesystem root, checking for
`moon.work` before a module manifest at each level.

1. If a workspace appears before any module boundary, select it.
2. Once a module is found, remember the nearest one. Skip ancestor workspaces
   that omit it and keep looking for one that lists it.
3. If no workspace applies, select the nearest module. If neither exists,
   project selection fails.

When `moon.work` and a module manifest share a root, automatic discovery
from that root selects the workspace. Listing `.` makes the root module
available to member-scoped commands. Otherwise Moon warns about the unlisted
module, and only project-scoped operations can proceed there. `--quiet`
suppresses the warning.

For example, suppose `outer/moon.mod` encloses `outer/ws/moon.work`, whose
only member is `./app`.

| Start point and settings | Selected project | Selected module |
| --- | --- | --- |
| `outer/ws`, automatic | `ws` workspace | None |
| `outer/ws/app`, automatic | `ws` workspace | `app` |
| `outer/ws`, pinned to its own `moon.work` | `ws` workspace | None |
| `outer/ws`, `MOON_WORK=off` | `outer` module | `outer` |

## Selection result

[`ProjectQuery::select`](../../../crates/moonutil/src/dirs.rs) returns a
`SelectedProject` with the target directory override, a `ProjectContext`, and
the completed `WorkspaceLayout` for a workspace. Both context variants carry
the root and manifest path.

- `ProjectContext::Module` selects the module itself.
- `ProjectContext::Workspace` carries `selected_module: Option<ModuleRef>`.
  Only a listed member can be selected. A workspace can have no selected
  member even if it has just one member.

`SelectedProject::package_dirs` passes `ProjectManifest::Module(path)` or
`ProjectManifest::Workspace(layout)` to build preparation and dependency sync.
The layout already contains the parsed manifest and canonical members.
Downstream code uses that selection without reopening the workspace manifest
or consulting the environment again.

## Command model

### Project-scoped commands

`moon build`, `moon check`, `moon test`, `moon fmt`, and `moon info` can
operate across the workspace from the root, a member, or a nested directory
without its own module. Starting from a member does not limit project scope.
Package and path selectors can narrow the operation.

Without `--target`, `build` and `check` can group packages by their modules'
preferred backends. See [backend selection and execution](supported-targets.md#command-behavior-matrix).

With `MOON_REGISTRY_API=1`, `moon update` refreshes registry metadata for
the selected project. The Git index update also works outside a project.

### Member-scoped commands

`moon add`, `moon remove`, `moon tree`, `moon package`, `moon publish`,
project documentation generation with `moon doc`, and `moon prove` need a
selected module. Run them from a member or use `-C <member>`. A workspace
root without a selected member cannot supply an implicit default.

- `moon tree --json` derives `workspace_member` from the selected layout,
  including for a single member. The text tree shows `[workspace member]`
  only when resolution has multiple workspace roots.
- `moon doc` uses the selected module's preferred target or the default
  backend. Other members' preferences have no effect.
- In multi-member workspaces, proof reports, WhyML files, proof interfaces,
  and dependency search paths use `_build/verif/<module>/<package>/`.
  The root packages of `a/b` and `a/b/v2` write reports to
  `_build/verif/a/b/b.proof.json` and `_build/verif/a/b/v2/b.proof.json`.

### Workspace maintenance commands

- `moon work init` creates a workspace manifest.
- `moon work use` adds members to the applicable workspace. Without one, it
  edits or creates a manifest at the current module root or directory.
  This includes editing an existing local `moon.work` with `MOON_WORK=off`.
- `moon work sync` requires a workspace and synchronizes dependency versions
  into member manifests without acquiring dependency sources.

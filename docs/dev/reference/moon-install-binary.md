# Installing binaries with `moon install`

## Scope

`moon install <package-selector> ...` installs binary packages. A source is
required, either as a positional argument or through `--path`.

[`install_binary`](../../../crates/moon/src/cli/install_binary.rs) acquires,
builds, and installs the selected binaries. Module dependency resolution
and source synchronization are separate operations owned by `mooncake::pkg::sync`.

## Selector model

Moon resolves the source first, then selects packages within it.

### Filesystem paths and package paths

A filesystem path names a directory on disk. A package path consists of
the module name and the package directory relative to the module's `source`
root. For example, if module `user/proj` declares `source = "src"`, the
directory `./src/tools/fmt` has package path `user/proj/tools/fmt`.

### Source resolution

[`install_cli`](../../../crates/moon/src/cli/deps.rs) checks sources in order.

1. If `--path <PATH>` is set, use local path mode.
2. Else if `SOURCE` looks like a local path (`./`, `../`, `/`, or Windows drive), use local path mode.
3. Else if `SOURCE` is a supported GitHub commit permalink, use archive mode.
4. Else if `SOURCE` looks like a git URL, use git mode.
5. Else, use registry mode.

A bare relative string such as `foo/bar` selects a registry package.
Use `./foo/bar` or `../foo/bar` to select a local directory.

### Package selection

A selector names one package by default. A trailing `...`, typically
`/...`, selects all executable packages under the prefix. Use a positional
source for local wildcards because `--path` rejects them. Registry selectors
match package paths. Local paths, Git repositories and GitHub archives use
filesystem paths within the selected source.

## Expected behavior by mode

### Registry mode

Input form:

- `moon install user/module/pkg`
- `moon install user/module/...`
- optional `@version`, e.g. `user/module/pkg@1.2.3`

Rules:

- No wildcard: exact package path in the resolved registry module.
- With wildcard: all executable packages under the wildcard prefix.
- Without a version, query the registry's current latest version. An unavailable
  registry permits an explicit warning and fallback to cached latest; a remote
  missing-module result or invalid metadata remains an error.
- An explicit version is kept exactly as written. Git metadata is still
  synchronized for source and dependency acquisition, without a latest query.

### Local path mode

Input form:

- `moon install --path ./some/pkg`
- `moon install ./some/pkg`
- wildcard via positional arg: `moon install ./some/prefix/...`

Rules:

- Input selector is a filesystem path.
- No wildcard: exact package at that filesystem path.
- If the exact filesystem path is module root, install that module's root package only
  (root package path is empty string relative to `source` root).
- With wildcard suffix: all executable packages under the matched filesystem path prefix.

### GitHub permalink mode

For the choice of archive transport and comparisons with other tools, see
[GitHub permalink installation research](../research/github-permalink-install.md).

- `moon install https://github.com/<owner>/<repo>/tree/<commit>[/<path...>]`
- `<commit>` is a full 40-character commit SHA.
- A root permalink can take a separate `PATH_IN_REPO`; paths support `/...`.

Rules:

- Only public repositories on `github.com` are supported. GitCode and other
  hosted browser URL schemes are not recognized as permalinks.
- Stream `/<owner>/<repo>/archive/<commit>.tar.gz`, following HTTP redirects,
  into a temporary extraction directory. Discover the single wrapper directory
  from the archive. Start installation only after verifying the gzip checksum
  and length and receiving the complete HTTP response body.
- The requested SHA need not be on a branch: installation depends on GitHub
  serving its archive. There is no Git clone/checkout or fallback in this mode.
- Respect the archive supplied by the repository host, including
  `.gitattributes` export exclusions and substitutions. A selected directory
  absent from the archive is reported as missing; Moon does not override the
  repository author's archive rules. No extra LFS or submodule download occurs.
- Archive extraction preserves executable modes on Unix and symlinks where
  supported by the host platform. Extraction cannot write through symlinks
  outside the temporary destination.
- Branch/tag tree URLs and abbreviated commit IDs are rejected. Use the
  repository URL with `PATH_IN_REPO` and `--branch`, `--tag`, or `--rev` instead.
  Moon does not guess where slash-containing branch names end.
- Decode the selected path as UTF-8 exactly once; literal `+` stays `+`.
  Query strings and fragments do not change the selected archive or package.
- Credentials and custom ports in permalink URLs are rejected.
- `--rev`, `--branch`, and `--tag` conflict with a permalink. A separate
  `PATH_IN_REPO` conflicts with a directory already selected in the URL.
- Package selection, nested-module discovery, wildcards, and repository path
  containment use the same rules as Git mode, against the extracted source.

### Git mode

Input form:

- `moon install <git-url> [PATH_IN_REPO] [--rev|--branch|--tag]`
- wildcard in repo selector: `PATH_IN_REPO=some/prefix/...`

Rules:

- Clone repo, optionally checkout ref.
- `PATH_IN_REPO` is interpreted as a filesystem path inside the cloned repository.
- Resolve the selected path and find the nearest ancestor containing `moon.mod`
  or `moon.mod.json` as module root.
- No wildcard:
  - no `PATH_IN_REPO`: install root package of detected module.
  - with `PATH_IN_REPO`: install exact package at the selected filesystem path.
- With wildcard in `PATH_IN_REPO`: install all executable packages under that filesystem prefix.
- Path escape (`..` resolving outside cloned repo) is rejected.

Practical caveat:

- If `PATH_IN_REPO` is omitted, the repository root must itself be a module root
  (contain `moon.mod` or `moon.mod.json`) for installation to proceed.
  For nested-module repositories, pass `PATH_IN_REPO` explicitly.

## Shared behavior

These rules apply in all binary installer modes:

- Only executable packages (`pkgtype(kind: "executable")`) are installable.
- Build target is native executable in release mode.
- Output directory defaults to `~/.moon/bin` and can be overridden by `--bin`.
- Binary name:
  - last segment of package path for non-root packages
  - module's default package alias for the root package, e.g. `b` for both
    `a/b` and `a/b/v2`
- Reserved Moon toolchain binary names are not overwritten.
- Name collisions between selected packages are allowed; later installs overwrite earlier files.
- `--dry-run` does not write binaries; it prints what would be built/installed.

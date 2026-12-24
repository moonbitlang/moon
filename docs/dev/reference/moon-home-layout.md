# Moon home layout

`MOON_HOME` is the root of mutable per-user state. It is logically distinct
from the selected MoonBit toolchain root, which owns immutable installed files
such as `bin`, `lib`, `include`, and `share`. The default self-contained
installation currently selects `MOON_HOME` as its toolchain root, so the two
trees overlap unless `MOON_TOOLCHAIN_ROOT` or executable discovery selects a
different installation.

When `MOON_HOME` is unset, Moon uses `.moon` under the operating system's user
home directory. When it is set, its value is used directly.

## Implemented layout

The complete persistent tree that production code currently creates is:

```text
$MOON_HOME/
  bin/
  cache/
    build/
      .moon-cache
    deps/
      .moon-cache
      .moon-lock
      v1/sources/<username>/<encoded-module>/<version>/
        .moon-source-archive-checksum
        ...
    registry/metadata/
      .moon-cache
      v1/<api-hash>/<module-hash>/
        releases/<version-hash>.json
        releases/<version-hash>.json.lock
        latest.json
  registry/
    .moon-lock
    .registry-update-state.json
    .symbols-update-state.json
    index/
      .git/
      user/<username>/<module>.index
      ...
    symbols/
      ...
    cache/
      <username>/<module>/<version>.zip
      <username>/<module>/<version>.zip.lock
      assets/<username>/<module>/<version>/<package...>/
        .moon-lock
        <artifact>
  config.json
  credentials.json
```

- `bin` contains executables installed for the user. In the default
  self-contained installation, the selected toolchain root is also
  `MOON_HOME`, so this directory additionally contains toolchain executables.
  Package-managed toolchains separate those roles by selecting another
  toolchain root.
- [Global caches](#global-cache-controls) hold dependency sources, registry
  metadata and a reserved build-cache root. The dependency cache uses one
  root lock and stores immutable source trees under `v1/sources`. A `/` in
  a module's unqualified name is encoded as `+` there.
- `registry/index` is the local Git checkout of the registry index. New clones
  are shallow and exclude tags. Updates fetch `main` with depth 1 and reset the
  tracked checkout to the fetched commit, reusing cached Git objects without
  merging or rebasing. Existing full clones also get a shallow boundary at the
  fetched commit; previously stored objects are not immediately removed.
  A changed origin or a checkout that is not a Git repository or has no origin
  is rebuilt through a staged clone. Fetch/reset failures retain their original
  Git errors and do not trigger a reclone; a failed fetch never resets the
  checkout to an earlier `FETCH_HEAD`.
- Module metadata is read from
  `registry/index/user/<username>/<module>.index`. Each JSONL release record
  requires a version and checksum. An omitted `deps` field means an empty
  dependency map; a present `deps` field must be an object. The Git backend
  caches complete release records so metadata and archive checksums use the
  same observation until that client synchronizes the index again.
- `MOON_REGISTRY_API=1` opts all resolver metadata queries into the configured
  HTTP API, even when a local Git entry exists. Otherwise the Git index remains
  authoritative. Metadata queries use the configured API's saved login when
  available, supporting public and owner-only private modules through the same
  endpoint. This mode does not fall back to a different registry or backend.
- On a cache miss, API resolution requests
  `GET /api/v0/registry/modules/<owner>/<module>?version=<exact>` for the declared
  version. Unversioned commands may omit the query to ask for
  latest. Neither operation lists version history or performs a range lookup.
  Exact version identity, dependencies and SHA-256 are validated before caching.
  A response for an already cached release must preserve its dependencies,
  checksum and visibility. Conflicting responses fail without replacing the
  cache; only deprecation status may change.
- API release records are keyed by normalized API URL, module and exact version
  beneath `cache/registry/metadata/v1`. The optional `latest.json` contains only a version
  pointer. Exact requests share release records directly; no generation or
  range-selection cache is needed. Every current latest query contacts the server,
  including repeated queries on the same client. Reading a persisted latest
  pointer cannot suppress a current query.
  Locally-known-latest executable selectors deliberately prefer a cached pointer.
- Disabling the [registry metadata cache](#global-cache-controls) retains
  in-process reuse. Cleaning it leaves Git indexes, source archives,
  downloaded executables and credentials intact.
- In API mode, `moon update` resolves the selected module or entire workspace,
  refreshes advisory status for each selected exact registry version, and queries
  each module identity's current latest version. It reports available updates
  without changing manifests, downloading sources, or running hooks. Shared
  dependencies are refreshed once. Different modules refresh concurrently;
  each module's exact refresh precedes its latest query, and results are reported
  in module-name order. Partial refresh failures preserve successful
  writes and return a nonzero status instead of reporting stale cached answers
  as current. A failure to resolve the graph stops the operation before refresh.
  Git mode retains whole-index and symbols synchronization, including outside
  a project.
- Ordinary resolution keeps reusing cached exact records. Frozen module
  synchronization reads only cached metadata and verified sources; a missing
  exact release or source fails without HTTP or guessing another version.
- Metadata is atomically written through owner-only temporary files; Unix
  directories are owner-only. Each release's adjacent `.json.lock` serializes
  comparison and publication, so concurrent responses cannot overwrite conflicting
  immutable content. Cached deprecation state is advisory and can be
  stale: refreshing latest does not invalidate immutable release records.
- `registry/symbols` is the symbols archive materialized by `moon update` in
  Git mode. Ordinary registry metadata refreshes do not download symbols.
- Git reclones and symbols extraction use `tempfile` directories on the
  destination filesystem. Directory publication retains the old contents until
  the new directory is installed and restores them if publication fails. If
  restoration also fails, the backup is retained and its location is reported.
- Verified source archives use
  `registry/cache/<username>/<module>/<version>.zip`. The adjacent
  `.zip.lock` serializes publication of one module version.
- Source archives are extracted concurrently, with CPU concurrency controlled by
  `-j` where available (otherwise available CPU parallelism). Publication remains
  serial. Before publication, installation reads the extracted module manifest.
  Manifest errors identify the release by module name and version. File names
  in these errors are relative to the archive root.
  Installation skips `postadd`; `moon run-postadd [MODULE]` provides
  temporary explicit execution without reinstalling sources or caching hook outputs.
- Cached executable artifacts use a separate `assets` namespace. Module,
  version, and package segments form directories below it; `.moon-lock`
  serializes publication within one package directory.
- `registry/.moon-lock` serializes index and symbols updates.
  `.registry-update-state.json` and `.symbols-update-state.json` independently
  record completed index and symbols updates, letting callers that waited for
  that lock reuse a concurrent update of the same resource. Git state records
  the index URL hash and a successful synchronization generation; symbols state
  records its URL, successful synchronization generation, and optional HTTP ETag.
  A generation identifies a completed synchronization, not a content version or
  freshness window. A symbols failure does not invalidate a successful index
  update. Lock files remain in place after unlocking so all
  processes continue to lock the same filesystem object.
- `config.json` stores registry configuration. New configurations use independent
  `api`, `index`, and `download` URLs: dynamic registry operations use `api`,
  the local Git checkout uses `index`, and immutable package archives,
  prebuilt Wasm artifacts, checksums, and `symbols.zip` use `download`.
  Existing configurations with `registry`, `index`, and optional `symbols`
  remain supported with their original URL layout.
- `credentials.json` stores Mooncakes login credentials (`token`, optional
  `username`, and optional `registry_api`). Dynamic registry API reads attach
  the saved token as Bearer authentication only when `registry_api` matches
  the configured API base URL. Older credentials without this binding apply
  only to `https://mooncakes.io`; custom registry users must log in again with
  a client that records the binding. This remains one saved login, not a
  multiple-registry credential store.
- Credential matching normalizes URL spelling, including default ports and
  trailing slashes, but preserves scheme, port, and API base path. Authenticated
  requests require HTTPS except on loopback addresses. API redirects may stay
  within the same origin and API base path; redirects outside that boundary
  are not followed. Git index, symbols, public source archive and prebuilt artifact
  requests do not send these API credentials.
- Each `RegistryClient` loads its credentials at construction. Missing or empty
  credentials leave API reads anonymous. Malformed or unreadable credentials
  produce a User Log warning without including token text, and the client
  continues anonymously. Private metadata still requires a matching owner login,
  including on cache hits. The warning respects `--quiet` and is captured in
  machine-readable command results.
  Token validity and public/private access decisions belong to the registry;
  the client neither validates a token ahead of the request nor retries a
  rejected authenticated request anonymously.
- Private metadata also checks that the saved login has an explicit API binding
  and identifies the module owner, including on cache hits. Queries, cache access
  checks and delegated downloads use the client's captured credentials;
  replacing the credentials file affects newly created clients. These
  local checks do not detect remote token expiry or revocation while offline.
- Private archive misses delegate one download to the external `mooncake`
  executable. The request carries the exact version, checksum, staging path and
  captured login through stdin. Moon verifies the resulting archive before
  publishing it to the cache. Warm cache reads start no child process. Public
  and private modules share the existing archive and source-tree cache layouts;
  visibility and credentials do not change their paths. Reuse requires the
  checksum selected by metadata, with private access checked before reuse.
  Prebuilt private Wasm artifacts are not supported.

## Global cache controls

[Cache roots](../../../crates/moonutil/src/cache.rs) default to paths under
`MOON_HOME`. For each root, an absolute override selects another location,
`off` disables it and a relative path is rejected.

| Variable | Default under `MOON_HOME` | Explicit cleanup |
| --- | --- | --- |
| `MOON_DEP_CACHE` | `cache/deps` | `moon clean --dep-cache` |
| `MOON_BUILD_CACHE` | `cache/build` | `moon clean --build-cache` |
| `MOON_REGISTRY_CACHE` | `cache/registry/metadata` | `moon clean --registry-cache` |

[`moon clean`](../../../crates/moon/src/cli/clean.rs) normally cleans the
project's build directory. Any combination of cache flags selects only the
named global roots and works outside a project. Disabled or absent roots
succeed without changes. Cleaning takes no lease on active readers. Running
it alongside a command using that cache can make the command fail.

Initialization and cleaning reject symlinks and nonempty roots without the
matching `.moon-cache` ownership marker. Initialization claims empty roots
by creating the marker exclusively before writing other files, so concurrent
initializers can validate the same marker. Cleaning can remove empty roots.

### Standalone dependency sources

The dependency cache serves registry dependencies of standalone
[`moon run`](../../../crates/moon/src/cli/run.rs) inputs (including stdin and
`-e`), [`moon build` for `.mbtx`](../../../crates/moon/src/cli/build.rs)
and the [standalone Wasm builder](../../../crates/moonbuild/src/compile/standalone.rs)
used by `moonx` scripts and `.mbtx` prebuilds. Disabling it preserves
dependency resolution and uses private sources. Single-file check and test
also use private dependencies. Private `.mooncakes` directories live under
the per-script build root and follow `--target-dir`. Ordinary projects and
workspaces use project-local dependencies.

[Shared sources](../../../crates/mooncake/src/dependency_source/global.rs)
are keyed by module and version. Reuse validates the manifest and requires
`.moon-source-archive-checksum` to match the registry index's SHA-256.
A different checksum for a published version requires explicit cleanup.
Moon never silently replaces a shared source. Prebuild scripts can still
write in their working directory and must treat shared sources as read-only.

The build-cache root supports configuration and cleaning. Compiler outputs
stay in the build directory. See [cache design](../design/global-build-cache.md)
for the proposed artifact cache and its identity requirements.

## Code ownership

`moonutil::MoonHomeLayout` owns paths relative to one Moon home root.
`moonutil::MOON_HOME` is the process-wide layout selected from the environment.

`MoonHomeLayout` owns every fixed data path rooted directly in `MOON_HOME`,
including registry entries, archives, executable artifacts, and update state.
`moonutil::locks` owns the adjacent `<filename>.lock` and directory-local
`.moon-lock` conventions. Configurable cache implementations own their
versioned contents below the selected cache root. Behavioral owners remain
separate:

- `RegistryClient` selects a metadata backend once and owns authenticated API
  commands and verified downloads. `Registry` exposes exact-version and latest
  queries without requiring a complete version history. `registry::git::GitIndex`
  owns JSONL compatibility and the parsed index cache. Its internal `git::sync`
  module owns Git commands and synchronization state;
  `registry::http::HttpMetadata` owns HTTP queries and response validation. Its
  internal `MetadataCache` owns disk layout, memory reuse, atomic writes and
  immutable-content checks. Memory entries use module/version keys within one
  API namespace; filesystem hashes are only computed for disk access.
  Cached latest reads and current latest queries are
  separate operations; there is no latest query deduplication or TTL. Only the
  Git backend enumerates all versions.
- `registry::symbols` owns symbols URL selection, conditional downloads,
  directory replacement, and its own synchronization state. Git and symbols
  synchronization share filesystem primitives but have separate update flows
  and concrete state types. `RegistryClient` supplies their configuration;
  `moon update` invokes both operations in Git mode and treats symbols failures
  as warnings. HTTP metadata queries keep their existing per-release cache and
  do not participate in either synchronization record.
- `mooncake::registry::credentials` owns saved credential loading, legacy
  compatibility, and API destination matching. Registry consumers share these
  operations; HTTP headers and redirect policy stay
  in the request layer. `registry_api_url` validates and normalizes their API
  base URLs without selecting the configured registry. `mooncake::registry`
  exports the shared credential and configuration types and username syntax
  validation; configuration file compatibility stays private to that module.
- `RegistryClient` owns the captured credentials and shares them immutably with
  its HTTP metadata backend. `registry::authentication` constructs API clients
  from those credentials without loading files or holding global state. The
  `registry::external` owns the stdin download-request protocol sent to the
  external mooncake executable, which owns login, credential persistence, and
  private source delivery; Moon owns archive verification and cache publication.
- `moonutil::cache` owns cache-root selection, ownership validation, and
  lifecycle rules.
- `moonutil::toolchain` owns installed toolchain paths and must not be used to
  locate mutable Moon home state.

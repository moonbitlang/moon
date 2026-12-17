# Package configuration

`moon.pkg` supports direct declarations for the following package settings.
Each example is an independent setting.

| Declaration | Meaning |
| --- | --- |
| `experimental = true` | Mark the package as experimental and warn its direct importers. Defaults to `false`. |
| `proof_enabled = true` | Enable proof workflows for the package. Defaults to `false`. |
| `max_concurrent_tests = 4` | Set test concurrency using an unsigned 32-bit integer. |
| `regex_backend = "table"` | Select `auto`, `direct` (also spelled `block`), `table`, or `runtime` for regex compilation in this package. |
| `virtual(has_default: true)` | Declare a virtual package with a default implementation; use `false` when it has no default. |
| `virtual(implement: "user/module/interface")` | Implement the given virtual package. |

These declarations preserve the behavior of the corresponding legacy fields in
`options(...)`. Legacy spellings remain accepted there, including `proof-enabled`,
`max-concurrent-tests`, `regex-backend`, and the underscore aliases. Inside
`options(...)`, `virtual_pkg` is also accepted as a legacy alias of `virtual`, and
`implement` corresponds to `virtual(implement: ...)`.

A package declares `virtual(...)` at most once: it either is a virtual package or
implements one, so `has_default` and `implement` cannot be combined.

Declare each setting only once, either directly or in `options(...)`. For
example, do not combine `proof_enabled = true` with
`options("proof-enabled": true)`: this is an error even when the values agree.
The same rule applies to `warnings` and `warn-list` / `warn_list`,
`supported_targets` and `supported-targets`, and `dev_build` and
`pre-build` / `pre_build`. Settings are not merged or overridden between forms.

In a standalone `.mbtx` script, use the same `warnings` declaration as in
`moon.pkg`. For example, this header disables the unused-value warning for
the script. Command-line `--warn-list` settings apply after the script's list.

```moonbit
---
warnings = "-unused_value"
---
```

A relative import in an `.mbtx` script makes the whole script use the dependencies
of its enclosing module and workspace. Scripts without relative imports keep
their standalone dependencies.

For example, start with a `moon.mod` containing `name = "example/demo"`.
Create an empty `common/moon.pkg` and define a function in `common/greet.mbt`.

```moonbit
pub fn greet(name : String) -> String {
  "Hello, \{name}!"
}
```

In `scripts/hello.mbtx`, import the package relative to the script's directory.

```moonbit
----
import { "../common" }
----

fn main {
  println(@common.greet("MoonBit"))
}
```

Run `moon run scripts/hello.mbtx` from the module root. It prints
`Hello, MoonBit!`. If you move `hello.mbtx` to the module root, change the
import to `"./common"`.

Paths starting with `./` or `../` resolve from the script's physical directory
and must name packages in the same module, even through symlinks. An `@` in
a relative path is part of the directory name.

When using relative imports, declare dependency versions in `moon.mod` and use
unversioned package names in the script. If `moon.mod` declares `user/tools@1.2.3`,
`scripts/hello.mbtx` can use `import { "../common", "user/tools" }`.

If a relative import such as `"./single"` takes the name `@single`, doctests
can refer to the script itself as `@single_1` (or the first unused numbered
alias). Give the import an explicit alias to keep `@single` for the script.

Multiple `import` blocks of the same kind still combine in source order, but
cannot be combined with an `options(...)` import field of that kind. Empty
blocks and empty option lists also count as declarations. Regular, test, and
whitebox imports are independent. Multiple `rule` and `dev_build` declarations
remain supported; rule names must be unique.

Use `import { "user/module/plugin" @_ }` to run the package's `fn init`
without binding a name or triggering an `unused_package` warning. Several
packages can use `@_` in the same import block. The prelude is imported
implicitly. Explicitly listing `"moonbitlang/core/prelude" @_` can still
trigger `unused_package` on compilers that track its implicit import.

The trailing `*` in `import { "user/module/math" * }` or
`import { "user/module/math" @m * }` is deprecated in `.mbtx` scripts. In ordinary packages the compiler reports
`E4228` for this syntax. Remove `*` and qualify
references such as `@m.sum`, or bring individual names into scope with
`using @m {sum}` in the source file.

Each `dev_build` or legacy `pre-build` entry must specify exactly one of
`command` or `rule`. Supplying both is an error, including in JSON manifests.

In `moon.mod`, declare each module dependency only once. Repeated module names
in `import`, or between `import` and `options(deps: ...)`, are errors even when
the versions agree. Distinct dependencies from the two forms are combined.

Other settings, including `overrides`, structured
`link`, `native-stub`, and per-file `targets`, still belong in `options(...)`.

These declarations require matching compiler support. Compilers that do not
recognize them report `Invalid configuration` (`E4192`); use the legacy
`options(...)` form with those toolchains. Formatting and JSON-to-DSL migration
are provided by the toolchain's `moonfmt`. Older formatter versions may rewrite
direct declarations into their equivalent `options(...)` form.

Setting `regex_backend` requires a compiler that accepts `-regex-backend`,
including when using the legacy manifest spelling.

The following Wasm GC link configuration enables JS string builtins and imports
string constants from the module named `strings`.

```moonbit
options(link: {"wasm-gc": {
  "use-js-builtin-string": true,
  "imported-string-constants": "strings",
}})
```

Set these options independently in the package being linked.

## Configuration diagnostics

Unknown keys in `options(...)`, JSON manifests, and nested settings produce
warnings. For example, `link.native.cc_link_flags` warns because the accepted
spelling is `cc-link-flags`. Warnings do not stop the command and are suppressed
by `--quiet`; unknown-key warnings in dependencies are suppressed by default.
This applies to both module and package configuration.

The removed module field `checksum` and package fields `bin-name` / `bin-target`
follow this unknown-key policy. Module fields `include` and `exclude` are errors
in the current project and workspace members, including empty values, because
ignoring old file filters could package unintended files. Move those filters to
`.gitignore` or `.moonignore`; `.moonignore` overrides `.gitignore` in the same
directory. These obsolete filters are ignored in dependencies.

The removed package field `name` follows this unknown-key policy, including
`name: "main"`. Use `pkgtype(kind: "executable")` to declare an executable.
Module `scripts` recognizes only the legacy `postadd` entry for explicit
`moon run-postadd` execution. Other names, such as `prebuild` and `postbuild`,
warn as unknown keys; they do not register build hooks.

In `moon.mod`, declaring both spellings of `warnings` / `warn-list`,
`preferred_target` / `preferred-target`, or `supported_targets` /
`supported-targets` is an error. This also applies when the values agree or are
empty, or both spellings occur in `options(...)`.

Known fields with incorrect types are errors, including in dependencies and
with `--quiet`. For example, `warnings = 123` is invalid: `warnings` requires a
string.

Moon warns about the removed package field `alert-list`. Move each category
into the package's `warnings` string with the prefix `alert_`. For example,
replace `options("alert-list": "-foo")` with `warnings = "-alert_foo"`.
If the package already declares `warnings`, append `-alert_foo` to that value.

Deprecated package settings also warn in the current project and workspace
members, with dependency warnings suppressed. Replace `is-main: true` with
`pkgtype(kind: "executable")`, and boolean `link: true` on a library with
`pkgtype(kind: "foreign_library")`. Remove false flags and boolean `link` on
executable packages. When a package sets `link` without declaring `pkgtype`,
Moon warns and preserves the existing build behavior. Declare the intended
kind explicitly. With `pkgtype(kind: "executable")`, Moon selects an executable,
applies structured `link` settings, and ignores a deprecated boolean `link`.
If the compiler reports `E4192` for this declaration alongside `link: true`,
remove the boolean and keep the executable declaration.
`link.*.exports` is deprecated in favor of source-level `#export_name` attributes;
empty export lists also warn. Declare `pkgtype(kind: "foreign_library")` when
producing a library artifact for a foreign host. These legacy fields are
scheduled for removal.

Module prebuild scripts receive an additional migration notice: their legacy
stdin JSON input will be removed. Read `MOON_MOD`, `MOON_BUILD_DIR`, and the other
`MOON_*` environment variables instead. Stdout JSON remains the result protocol.
This notice is shown for input modules only, even if the current backend does
not run the script; it does not detect stdin reads. `--quiet` suppresses all
these deprecation warnings.

## Experimental packages

Declare `experimental = true` at the top level of a package's `moon.pkg` to
warn packages that directly depend on it. This includes ordinary, whitebox-test,
and blackbox-test imports. Only imports enabled for a requested backend are
checked. Each importing package receives one warning per experimental dependency,
even when several test targets or backends use it. The warning does not make the
command fail, and `--quiet` suppresses it.

MoonBuild owns this check. Because the compiler also reads `moon.pkg`, compiling
with this declaration requires a compiler whose manifest parser accepts
`experimental`; older parsers may report `Invalid configuration` (`E4192`).

In the importing package's `moon.pkg`, acknowledge specific dependencies by their
full package names:

```moonbit
import { "user/library/unstable" }
options("allow-experimental-packages": ["user/library/unstable"])
```

Set `options("allow-experimental-packages": true)` to acknowledge all experimental
dependencies. `false`, an empty list, or omitting the option acknowledges none.
List entries match full package names exactly, rather than aliases or prefixes.
The option applies only to that package's direct dependencies; it does not
propagate to other packages. A stable wrapper around an experimental package does
not itself become experimental.

Legacy `moon.pkg.json` accepts `"experimental": true` and
`"allow-experimental-packages": true` (or a string list) as top-level fields.

## Lexer and parser generation

Moon no longer automatically runs `moonlex` or `moonyacc` for `.mbl` or `.mby`
files. Declare an explicit custom rule that produces `.mbt` files instead. For
example, if `my-lexer` is available as a command:

```moonbit
rule(name: "lexer", command: "my-lexer $input -o $output")
dev_build(rule: "lexer", input: "lexer.mbl", output: "lexer.mbt")
```

A `.mbl` or `.mby` file directly in a package directory must appear in a custom
rule's declared inputs or outputs (legacy `pre-build` entries also work).
Otherwise Moon reports a migration error. Include generated `.mbt` files when
publishing: dependency consumers do not run package prebuild rules.

use std::{collections::HashSet, fs, path::PathBuf};

use super::*;

const SEPARATE_COMPILATION: [(&str, &str); 4] = [
    ("MOON_SEPARATE_COMPILATION", "1"),
    ("MOON_WASI_LINK", "1"),
    ("MOON_WASM_NEW_ALLOCATOR", "0"),
    ("MOON_COLLECT_REF_CYCLE", "0"),
];

#[test]
fn debug_and_release_share_the_installed_core_objects() {
    // Compile a real two-package core. It exercises the same artifact paths
    // as the SDK without copying or recompiling the installed toolchain.
    let home = TestDir::new_empty();
    let core = home.join("core");
    fs::create_dir_all(core.join("builtin")).unwrap();
    fs::create_dir_all(core.join("prelude")).unwrap();
    fs::write(core.join("moon.mod"), "name = \"moonbitlang/core\"\n").unwrap();
    fs::write(core.join("builtin/moon.pkg"), "").unwrap();
    fs::write(
        core.join("builtin/builtin.mbt"),
        "#builtin\npub type Unit\n",
    )
    .unwrap();
    fs::write(
        core.join("prelude/moon.pkg"),
        "import { \"moonbitlang/core/builtin\" }\n",
    )
    .unwrap();
    fs::write(
        core.join("prelude/prelude.mbt"),
        "pub using @builtin {type Unit}\npub fn ping() -> Unit { () }\n",
    )
    .unwrap();

    moon_cmd(&core)
        .args(["bundle", "--target", "wasm", "--frozen"])
        .envs(SEPARATE_COMPILATION)
        .assert()
        .success();

    // A distributed bundle can move between compilation and use.
    let installed = home.join("installed");
    fs::rename(core, &installed).unwrap();
    let bundle = installed.join("_build/wasm/release/bundle");
    let app = TestDir::new_empty();
    fs::write(app.join("moon.mod"), "name = \"test/app\"\n").unwrap();
    fs::write(app.join("moon.pkg"), "pkgtype(kind: \"executable\")\n").unwrap();
    fs::write(app.join("main.mbt"), "fn main { @prelude.ping() }\n").unwrap();
    let moon = || {
        moon_cmd(&app)
            .envs(SEPARATE_COMPILATION)
            .env("MOON_CORE_OVERRIDE", &installed)
    };
    #[derive(serde::Deserialize)]
    struct Node {
        command: Option<String>,
        inputs: Vec<PathBuf>,
    }
    let graph = home.join("graph.jsonl");
    for profile in ["debug", "release"] {
        let flag = format!("--{profile}");
        moon()
            .args(["build", "--target", "wasm", "--dry-run", &flag])
            .env("MOON_TEST_DUMP_BUILD_GRAPH", &graph)
            .assert()
            .success();
        // The linker must track the files even though the project does not produce them.
        let linker = fs::read_to_string(&graph)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str::<Node>(line).unwrap())
            .find(|node| {
                node.command
                    .as_deref()
                    .is_some_and(|cmd| cmd.contains("wasm-ld"))
            })
            .expect("separate compilation must link Wasm objects");
        for pkg in ["builtin", "prelude"] {
            let object = bundle.join(format!("{pkg}/{pkg}.o"));
            assert!(object.is_file());
            assert!(linker.inputs.contains(&object), "{:?}", linker.inputs);
        }
        moon()
            .args(["run", ".", "--target", "wasm", &flag])
            .assert()
            .success();
    }
    fs::write(app.join("script.mbtx"), "fn main { () }\n").unwrap();
    moon()
        .args(["run", "script.mbtx", "--target", "wasm"])
        .assert()
        .success();
    assert!(
        !walkdir::WalkDir::new(app.join("_build"))
            .into_iter()
            .map(Result::unwrap)
            .any(|entry| entry.path().ends_with(".mooncakes/moonbitlang/core"))
    );

    for (name, value) in [
        ("MOON_WASI_LINK", "0"),
        ("MOON_WASM_NEW_ALLOCATOR", "1"),
        ("MOON_COLLECT_REF_CYCLE", "1"),
    ] {
        let output = moon()
            .args(["build", "--target", "wasm", "--dry-run"])
            .env(name, value)
            .assert()
            .success();
        let text = String::from_utf8_lossy(&output.get_output().stdout);
        assert!(!text.contains("/bundle/builtin/builtin.o"), "{text}");
        assert!(text.contains("-main moonbitlang/core/builtin"), "{text}");
    }

    // An installer's link preference must not leave stale objects behind.
    // A later separate link needs the new entry point in prelude.o.
    fs::write(
        installed.join("prelude/prelude.mbt"),
        "pub using @builtin {type Unit}\npub fn pong() -> Unit { () }\n",
    )
    .unwrap();
    moon_cmd(&installed)
        .args(["bundle", "--target", "wasm", "--frozen"])
        .envs(SEPARATE_COMPILATION)
        .envs(WHOLE_PROGRAM)
        .assert()
        .success();
    fs::write(app.join("main.mbt"), "fn main { @prelude.pong() }\n").unwrap();
    moon()
        .args(["run", ".", "--target", "wasm"])
        .assert()
        .success();

    // Only builtin marks the object set as installed. Even the remaining
    // prelude.o must be compiled locally when that marker is absent.
    fs::remove_file(bundle.join("builtin/builtin.o")).unwrap();
    assert!(bundle.join("prelude/prelude.o").is_file());
    moon()
        .args(["run", ".", "--target", "wasm"])
        .assert()
        .success();
    let local = app.join("_build/wasm/debug/build/.mooncakes/moonbitlang/core");
    assert!(local.join("prelude/prelude.o").is_file());
    assert!(local.join("builtin/builtin.o").is_file());
}

#[test]
fn only_compatible_release_bundles_produce_wasm_objects() {
    let dir = Fixture::readonly("core_project");
    let cmd = || {
        moon_cmd(&dir)
            .args(["bundle", "--target", "wasm", "--dry-run"])
            .envs(SEPARATE_COMPILATION)
    };
    let output = cmd().assert().success();
    let text = String::from_utf8_lossy(&output.get_output().stdout);
    let whole_program = cmd().envs(WHOLE_PROGRAM).assert().success();
    assert_eq!(
        text,
        String::from_utf8_lossy(&whole_program.get_output().stdout),
        "executable link mode must not affect the bundle plan"
    );
    let mut builtin_objects = text
        .lines()
        .filter(|line| line.contains("-main moonbitlang/core/builtin "));
    let line = builtin_objects.next().expect("builtin library object");
    assert!(builtin_objects.next().is_none(), "{text}");
    assert!(line.contains("/wasm/release/bundle/builtin/builtin.core"));
    assert!(line.contains("/wasm/release/bundle/builtin/builtin.o"));
    let args = shlex::split(line).unwrap();
    assert!(args.windows(2).any(|pair| pair == ["-pkg-type", "library"]));
    assert!(args.iter().any(|arg| arg == "-wasi"));
    assert!(!args.iter().any(|arg| arg == "-O0" || arg == "-g"));
    for (args, env_name, env_value) in [
        (&["--debug"][..], "MOON_WASI_LINK", "1"),
        (&["--enable-coverage"][..], "MOON_WASI_LINK", "1"),
        (&["--output-wat"][..], "MOON_WASI_LINK", "1"),
        (&[][..], "MOON_WASI_LINK", "0"),
        (&[][..], "MOON_WASM_NEW_ALLOCATOR", "1"),
        (&[][..], "MOON_COLLECT_REF_CYCLE", "1"),
    ] {
        let output = cmd().args(args).env(env_name, env_value).assert().success();
        let text = String::from_utf8_lossy(&output.get_output().stdout);
        assert!(!text.contains("moonc link-core "), "{text}");
    }
}

// Keep exact build task counts independent of the installed stdlib's package graph.
pub(super) const WHOLE_PROGRAM: [(&str, &str); 1] = [("MOON_SEPARATE_COMPILATION", "0")];

fn is_stdlib_object_build(argv: &[String]) -> bool {
    argv.get(1).is_some_and(|arg| arg == "link-core")
        && argv
            .windows(2)
            .any(|w| w[0] == "-main" && w[1].starts_with("moonbitlang/core/"))
}

fn is_stdlib_object_path(arg: &str) -> bool {
    arg.ends_with(".o")
        && (arg.contains("/moonbitlang/core/") || arg.starts_with("$MOON_HOME/lib/core/"))
}

/// Replace each run of arguments naming installed stdlib `.core` files or
/// stdlib package objects with one placeholder.
fn collapse_stdlib(argv: &[String]) -> String {
    let mut collapsed: Vec<&str> = Vec::new();
    for arg in argv {
        let placeholder = if arg.ends_with(".core") && arg.starts_with("$MOON_HOME/lib/core/") {
            Some("<stdlib cores>")
        } else if is_stdlib_object_path(arg) {
            Some("<stdlib objects>")
        } else {
            None
        };
        match placeholder {
            Some(placeholder) if collapsed.last() == Some(&placeholder) => {}
            Some(placeholder) => collapsed.push(placeholder),
            None => collapsed.push(arg),
        }
    }
    shlex::try_join(collapsed).unwrap()
}

/// The packages every object reads and every executable links, so that
/// `moonc` can compile the error table.
const ERROR_TABLE_PACKAGES: [&str; 2] = ["json", "debug"];

/// Whether `argv` names the installed `.core` file or the object of the
/// standard library package `package`.
fn names_stdlib_file(argv: &[String], package: &str, extension: &str) -> bool {
    let suffix = format!("/{package}/{package}{extension}");
    argv.iter().any(|arg| {
        arg.ends_with(&suffix)
            && (arg.starts_with("$MOON_HOME/lib/core/") || arg.contains("/moonbitlang/core/"))
    })
}

/// Which standard library packages a target reaches depends on the installed
/// core. Check their object builds and links, then collapse the stdlib inputs
/// while keeping every project command in the snapshot.
pub(super) fn wasm_commands(dir: &TestDir, args: &[&str]) -> String {
    let out = get_stdout(dir, args);
    let commands = out
        .lines()
        .map(|line| shlex::split(line).expect("valid command arguments"))
        .collect::<Vec<_>>();

    let stdlib_objects = commands
        .iter()
        .filter(|argv| is_stdlib_object_build(argv))
        .map(|argv| {
            let output = argv.iter().skip_while(|arg| *arg != "-o").nth(1);
            output.expect("object output").clone()
        })
        .collect::<HashSet<_>>();

    let mut rendered = Vec::new();
    for (line, argv) in out.lines().zip(&commands) {
        match argv.get(1).map(String::as_str) {
            Some("link-core") if is_stdlib_object_build(argv) => {
                for package in ERROR_TABLE_PACKAGES {
                    assert!(
                        names_stdlib_file(argv, package, ".core"),
                        "every stdlib object reads {package}: {argv:?}"
                    );
                }
            }
            Some("link-core") => rendered.push(collapse_stdlib(argv)),
            Some("wasm-ld") => {
                let linked_stdlib = argv
                    .iter()
                    .filter(|arg| is_stdlib_object_path(arg))
                    .collect::<Vec<_>>();
                assert!(
                    names_stdlib_file(argv, "builtin", ".o"),
                    "every program links builtin: {argv:?}"
                );
                for package in ERROR_TABLE_PACKAGES {
                    assert!(
                        names_stdlib_file(argv, package, ".o"),
                        "every program links {package}: {argv:?}"
                    );
                }
                for object in linked_stdlib {
                    assert!(
                        stdlib_objects.contains(object)
                            || object
                                .starts_with("$MOON_HOME/lib/core/_build/wasm/release/bundle/"),
                        "linked stdlib object {object} should be built or shipped"
                    );
                }
                rendered.push(collapse_stdlib(argv));
            }
            _ => rendered.push(line.to_owned()),
        }
    }
    rendered.join("\n") + "\n"
}

fn link_commands(dir: &TestDir, args: &[&str]) -> String {
    wasm_commands(dir, args)
        .lines()
        .filter(|line| line.starts_with("moonc link-core ") || line.starts_with("moonc wasm-ld "))
        .collect::<Vec<_>>()
        .join("\n")
        + "\n"
}

#[test]
fn separate_compilation_keeps_memory_local_to_each_executable() {
    // Both executables use lib.o. Only `exported` imports shared memory, and
    // disabling WASI makes its explicit export the only memory export.
    let dir = Fixture::readonly("wasm_separate_compilation");
    moon_cmd(&dir)
        .args(["build", "--target", "wasm", "--strip"])
        .env("MOON_SEPARATE_COMPILATION", "1")
        .env("MOON_WASI_LINK", "0")
        .assert()
        .success();

    let build = dir.target_dir().unwrap().join("wasm/debug/build");
    let main = wasmprinter::print_file(build.join("main/main.wasm")).unwrap();
    assert!(!main.contains(r#"(import "host" "ram""#));
    assert!(
        !main
            .lines()
            .any(|line| line.contains("(export ") && line.contains("(memory "))
    );
    let exported = wasmprinter::print_file(build.join("exported/exported.wasm")).unwrap();
    assert!(exported.contains(r#"(import "host" "ram" (memory (;0;) 3 12 shared))"#));
    assert!(exported.contains(r#"(export "guest" (memory 0))"#));
    assert!(!exported.contains(r#"(export "memory""#));
    assert!(exported.contains("(data (;0;) (i32.const 65536)"));
}

#[test]
fn raw_memory_limits_keep_the_whole_program_link() {
    // A maximum supplied by raw package or module flags must still reach
    // link-core alongside the structured shared-memory setting.
    for (package, module) in [
        (
            r#"options(link: {"wasm": {"shared-memory": true, "flags": ["-memory-limits-max", "8"]}})"#,
            "",
        ),
        (
            r#"options(link: {"wasm": {"shared-memory": true}})"#,
            r#"options("link-flags": ["-memory-limits-max=8"])"#,
        ),
    ] {
        let dir = Fixture::copied("wasm_module_name/versioned");
        std::fs::write(
            dir.join("moon.mod"),
            format!("name = \"example/raw\"\n{module}\n"),
        )
        .unwrap();
        std::fs::write(
            dir.join("app/moon.pkg"),
            format!("pkgtype(kind: \"executable\")\n{package}\n"),
        )
        .unwrap();
        let out = get_stdout_with_envs(
            &dir,
            ["build", "--target", "wasm", "--dry-run"],
            SEPARATE_COMPILATION,
        );
        let link = out.lines().last().unwrap();
        assert!(link.starts_with("moonc link-core "), "{link}");
        assert!(
            link.contains("-shared-memory") && link.contains("-memory-limits-max"),
            "{link}"
        );
    }
}

#[test]
fn test_wasm_separate_compilation_build() {
    let dir = TestDir::new("wasm_separate_compilation");

    // Both links reuse the same library object. Only the final wasm-ld
    // command for `exported` should receive its memory settings.
    check(
        link_commands(
            &dir,
            &["build", "--target", "wasm", "--dry-run", "--sort-input"],
        ),
        expect![[r#"
            moonc link-core '<stdlib cores>' ./_build/wasm/debug/build/lib/lib.core ./_build/wasm/debug/build/main/main.core -main username/sep/main -o ./_build/wasm/debug/build/main/__moonbit_link_core__/main.o -pkg-sources username/sep/lib:./lib -pkg-sources username/sep/main:./main -pkg-sources 'moonbitlang/core:$MOON_HOME/lib/core' -target wasm -g -O0 -wasi
            moonc link-core '<stdlib cores>' ./_build/wasm/debug/build/lib/lib.core -main username/sep/lib -pkg-type library -o ./_build/wasm/debug/build/lib/lib.o -pkg-sources username/sep/lib:./lib -pkg-sources 'moonbitlang/core:$MOON_HOME/lib/core' -target wasm -g -O0 -wasi
            moonc wasm-ld '<stdlib objects>' ./_build/wasm/debug/build/lib/lib.o ./_build/wasm/debug/build/main/__moonbit_link_core__/main.o -o ./_build/wasm/debug/build/main/main.wasm -g -wasi
            moonc link-core '<stdlib cores>' ./_build/wasm/debug/build/lib/lib.core ./_build/wasm/debug/build/exported/exported.core -main username/sep/exported -o ./_build/wasm/debug/build/exported/__moonbit_link_core__/exported.o -pkg-sources username/sep/lib:./lib -pkg-sources username/sep/exported:./exported -pkg-sources 'moonbitlang/core:$MOON_HOME/lib/core' -target wasm -g -O0 -wasi
            moonc wasm-ld '<stdlib objects>' ./_build/wasm/debug/build/lib/lib.o ./_build/wasm/debug/build/exported/__moonbit_link_core__/exported.o -o ./_build/wasm/debug/build/exported/exported.wasm -g -wasi -export-memory-name guest -import-memory-module host -import-memory-name ram -memory-limits-min 3 -memory-limits-max 12 -shared-memory -heap-start-address 65536
        "#]],
    );

    // Printing WAT consumes the same separately linked binary.
    let out = get_stdout_with_envs(
        &dir,
        ["build", "--target", "wasm", "--output-wat", "--dry-run"],
        SEPARATE_COMPILATION,
    );
    assert!(out.contains("moonc wasm-ld"), "{out}");
    assert!(out.contains("tool print-wat"), "{out}");

    let out = get_stdout_with_envs(
        &dir,
        ["build", "--target", "wasm-gc", "--dry-run"],
        SEPARATE_COMPILATION,
    );
    assert!(!out.contains("wasm-ld"), "{out}");
    assert!(!out.contains("-pkg-type library -o"), "{out}");
}

#[test]
fn test_wasm_separate_compilation_test() {
    let dir = TestDir::new("wasm_separate_compilation");

    // Test drivers link their objects with the library objects, except the
    // blackbox tests of main packages, which would need a main package's
    // library object. Both linkers must honor the test package's memory.
    check(
        link_commands(
            &dir,
            &["test", "--target", "wasm", "--dry-run", "--sort-input"],
        ),
        expect![[r#"
            moonc link-core '<stdlib cores>' ./_build/wasm/debug/test/lib/lib.core ./_build/wasm/debug/test/main/main.internal_test.core -main username/sep/main -o ./_build/wasm/debug/test/main/__moonbit_link_core__/main.internal_test.o -test-mode -pkg-sources username/sep/lib:./lib -pkg-sources username/sep/main:./main -pkg-sources 'moonbitlang/core:$MOON_HOME/lib/core' -exported_functions 'moonbit_test_driver_internal_execute,moonbit_test_driver_finish' -target wasm -g -O0 -wasi
            moonc link-core '<stdlib cores>' ./_build/wasm/debug/test/lib/lib.core -main username/sep/lib -pkg-type library -o ./_build/wasm/debug/test/lib/lib.o -pkg-sources username/sep/lib:./lib -pkg-sources 'moonbitlang/core:$MOON_HOME/lib/core' -target wasm -g -O0 -wasi
            moonc wasm-ld '<stdlib objects>' ./_build/wasm/debug/test/lib/lib.o ./_build/wasm/debug/test/main/__moonbit_link_core__/main.internal_test.o -o ./_build/wasm/debug/test/main/main.internal_test.wasm -g -wasi
            moonc link-core '<stdlib cores>' ./_build/wasm/debug/test/lib/lib.core ./_build/wasm/debug/test/main/main.core ./_build/wasm/debug/test/main/main.blackbox_test.core -main username/sep/main_blackbox_test -o ./_build/wasm/debug/test/main/main.blackbox_test.wasm -test-mode -pkg-sources username/sep/lib:./lib -pkg-sources username/sep/main:./main -pkg-sources username/sep/main_blackbox_test:./main -pkg-sources 'moonbitlang/core:$MOON_HOME/lib/core' -exported_functions 'moonbit_test_driver_internal_execute,moonbit_test_driver_finish' -target wasm -g -O0 -wasi
            moonc link-core '<stdlib cores>' ./_build/wasm/debug/test/lib/lib.whitebox_test.core -main username/sep/lib -o ./_build/wasm/debug/test/lib/__moonbit_link_core__/lib.whitebox_test.o -test-mode -pkg-sources username/sep/lib:./lib -pkg-sources 'moonbitlang/core:$MOON_HOME/lib/core' -exported_functions 'moonbit_test_driver_internal_execute,moonbit_test_driver_finish' -target wasm -g -O0 -wasi
            moonc wasm-ld '<stdlib objects>' ./_build/wasm/debug/test/lib/__moonbit_link_core__/lib.whitebox_test.o -o ./_build/wasm/debug/test/lib/lib.whitebox_test.wasm -g -wasi
            moonc link-core '<stdlib cores>' ./_build/wasm/debug/test/lib/lib.internal_test.core -main username/sep/lib -o ./_build/wasm/debug/test/lib/__moonbit_link_core__/lib.internal_test.o -test-mode -pkg-sources username/sep/lib:./lib -pkg-sources 'moonbitlang/core:$MOON_HOME/lib/core' -exported_functions 'moonbit_test_driver_internal_execute,moonbit_test_driver_finish' -target wasm -g -O0 -wasi
            moonc wasm-ld '<stdlib objects>' ./_build/wasm/debug/test/lib/__moonbit_link_core__/lib.internal_test.o -o ./_build/wasm/debug/test/lib/lib.internal_test.wasm -g -wasi
            moonc link-core '<stdlib cores>' ./_build/wasm/debug/test/lib/lib.core ./_build/wasm/debug/test/lib/lib.blackbox_test.core -main username/sep/lib_blackbox_test -o ./_build/wasm/debug/test/lib/__moonbit_link_core__/lib.blackbox_test.o -test-mode -pkg-sources username/sep/lib:./lib -pkg-sources username/sep/lib_blackbox_test:./lib -pkg-sources 'moonbitlang/core:$MOON_HOME/lib/core' -exported_functions 'moonbit_test_driver_internal_execute,moonbit_test_driver_finish' -target wasm -g -O0 -wasi
            moonc wasm-ld '<stdlib objects>' ./_build/wasm/debug/test/lib/lib.o ./_build/wasm/debug/test/lib/__moonbit_link_core__/lib.blackbox_test.o -o ./_build/wasm/debug/test/lib/lib.blackbox_test.wasm -g -wasi
            moonc link-core '<stdlib cores>' ./_build/wasm/debug/test/lib/lib.core ./_build/wasm/debug/test/exported/exported.internal_test.core -main username/sep/exported -o ./_build/wasm/debug/test/exported/__moonbit_link_core__/exported.internal_test.o -test-mode -pkg-sources username/sep/lib:./lib -pkg-sources username/sep/exported:./exported -pkg-sources 'moonbitlang/core:$MOON_HOME/lib/core' -exported_functions 'moonbit_test_driver_internal_execute,moonbit_test_driver_finish' -target wasm -g -O0 -wasi
            moonc wasm-ld '<stdlib objects>' ./_build/wasm/debug/test/lib/lib.o ./_build/wasm/debug/test/exported/__moonbit_link_core__/exported.internal_test.o -o ./_build/wasm/debug/test/exported/exported.internal_test.wasm -g -wasi -export-memory-name guest -import-memory-module host -import-memory-name ram -memory-limits-min 3 -memory-limits-max 12 -shared-memory -heap-start-address 65536
            moonc link-core '<stdlib cores>' ./_build/wasm/debug/test/lib/lib.core ./_build/wasm/debug/test/exported/exported.core ./_build/wasm/debug/test/exported/exported.blackbox_test.core -main username/sep/exported_blackbox_test -o ./_build/wasm/debug/test/exported/exported.blackbox_test.wasm -test-mode -pkg-sources username/sep/lib:./lib -pkg-sources username/sep/exported:./exported -pkg-sources username/sep/exported_blackbox_test:./exported -pkg-sources 'moonbitlang/core:$MOON_HOME/lib/core' -exported_functions 'moonbit_test_driver_internal_execute,moonbit_test_driver_finish' -target wasm -g -O0 -wasi -export-memory-name guest -import-memory-module host -import-memory-name ram -memory-limits-min 3 -memory-limits-max 12 -shared-memory -heap-start-address 65536
        "#]],
    );
}

#[test]
fn test_wasm_separate_compilation_main_dependent() {
    let dir = TestDir::new("wasm_separate_compilation_main_dependent.in");

    // `alpha` depends on `zbase`, and `zbase`'s whitebox test imports `alpha`.
    // That test's main object compiles `zbase`, which `alpha.o` could not
    // refer to, so it keeps the whole-program link. `zbase`'s internal test
    // does not import `alpha` and links from objects.
    check(
        link_commands(
            &dir,
            &["test", "--target", "wasm", "--dry-run", "--sort-input"],
        ),
        expect![[r#"
            moonc link-core '<stdlib cores>' ./_build/wasm/debug/test/zbase/zbase.whitebox_test.core ./_build/wasm/debug/test/alpha/alpha.core -main username/dep/zbase -o ./_build/wasm/debug/test/zbase/zbase.whitebox_test.wasm -test-mode -pkg-sources username/dep/zbase:./zbase -pkg-sources username/dep/alpha:./alpha -pkg-sources 'moonbitlang/core:$MOON_HOME/lib/core' -exported_functions 'moonbit_test_driver_internal_execute,moonbit_test_driver_finish' -target wasm -g -O0 -wasi
            moonc link-core '<stdlib cores>' ./_build/wasm/debug/test/zbase/zbase.internal_test.core -main username/dep/zbase -o ./_build/wasm/debug/test/zbase/__moonbit_link_core__/zbase.internal_test.o -test-mode -pkg-sources username/dep/zbase:./zbase -pkg-sources 'moonbitlang/core:$MOON_HOME/lib/core' -exported_functions 'moonbit_test_driver_internal_execute,moonbit_test_driver_finish' -target wasm -g -O0 -wasi
            moonc wasm-ld '<stdlib objects>' ./_build/wasm/debug/test/zbase/__moonbit_link_core__/zbase.internal_test.o -o ./_build/wasm/debug/test/zbase/zbase.internal_test.wasm -g -wasi
            moonc link-core '<stdlib cores>' ./_build/wasm/debug/test/zbase/zbase.core -main username/dep/zbase -pkg-type library -o ./_build/wasm/debug/test/zbase/zbase.o -pkg-sources username/dep/zbase:./zbase -pkg-sources 'moonbitlang/core:$MOON_HOME/lib/core' -target wasm -g -O0 -wasi
            moonc link-core '<stdlib cores>' ./_build/wasm/debug/test/zbase/zbase.core ./_build/wasm/debug/test/zbase/zbase.blackbox_test.core -main username/dep/zbase_blackbox_test -o ./_build/wasm/debug/test/zbase/__moonbit_link_core__/zbase.blackbox_test.o -test-mode -pkg-sources username/dep/zbase:./zbase -pkg-sources username/dep/zbase_blackbox_test:./zbase -pkg-sources 'moonbitlang/core:$MOON_HOME/lib/core' -exported_functions 'moonbit_test_driver_internal_execute,moonbit_test_driver_finish' -target wasm -g -O0 -wasi
            moonc wasm-ld '<stdlib objects>' ./_build/wasm/debug/test/zbase/zbase.o ./_build/wasm/debug/test/zbase/__moonbit_link_core__/zbase.blackbox_test.o -o ./_build/wasm/debug/test/zbase/zbase.blackbox_test.wasm -g -wasi
            moonc link-core '<stdlib cores>' ./_build/wasm/debug/test/zbase/zbase.core ./_build/wasm/debug/test/alpha/alpha.internal_test.core -main username/dep/alpha -o ./_build/wasm/debug/test/alpha/__moonbit_link_core__/alpha.internal_test.o -test-mode -pkg-sources username/dep/zbase:./zbase -pkg-sources username/dep/alpha:./alpha -pkg-sources 'moonbitlang/core:$MOON_HOME/lib/core' -exported_functions 'moonbit_test_driver_internal_execute,moonbit_test_driver_finish' -target wasm -g -O0 -wasi
            moonc wasm-ld '<stdlib objects>' ./_build/wasm/debug/test/zbase/zbase.o ./_build/wasm/debug/test/alpha/__moonbit_link_core__/alpha.internal_test.o -o ./_build/wasm/debug/test/alpha/alpha.internal_test.wasm -g -wasi
            moonc link-core '<stdlib cores>' ./_build/wasm/debug/test/zbase/zbase.core ./_build/wasm/debug/test/alpha/alpha.core -main username/dep/alpha -pkg-type library -o ./_build/wasm/debug/test/alpha/alpha.o -pkg-sources username/dep/zbase:./zbase -pkg-sources username/dep/alpha:./alpha -pkg-sources 'moonbitlang/core:$MOON_HOME/lib/core' -target wasm -g -O0 -wasi
            moonc link-core '<stdlib cores>' ./_build/wasm/debug/test/zbase/zbase.core ./_build/wasm/debug/test/alpha/alpha.core ./_build/wasm/debug/test/alpha/alpha.blackbox_test.core -main username/dep/alpha_blackbox_test -o ./_build/wasm/debug/test/alpha/__moonbit_link_core__/alpha.blackbox_test.o -test-mode -pkg-sources username/dep/zbase:./zbase -pkg-sources username/dep/alpha:./alpha -pkg-sources username/dep/alpha_blackbox_test:./alpha -pkg-sources 'moonbitlang/core:$MOON_HOME/lib/core' -exported_functions 'moonbit_test_driver_internal_execute,moonbit_test_driver_finish' -target wasm -g -O0 -wasi
            moonc wasm-ld '<stdlib objects>' ./_build/wasm/debug/test/zbase/zbase.o ./_build/wasm/debug/test/alpha/alpha.o ./_build/wasm/debug/test/alpha/__moonbit_link_core__/alpha.blackbox_test.o -o ./_build/wasm/debug/test/alpha/alpha.blackbox_test.wasm -g -wasi
        "#]],
    );
}

#[test]
fn test_wasm_separate_compilation_library_override() {
    let dir = TestDir::new("wasm_separate_compilation_library_override.in");

    // `lib` overrides the virtual `vlib` with `impl`, but `main` declares no
    // overrides, so its whole-program link uses `vlib`'s default. A shared
    // `lib.o` cannot follow each executable's resolution of `vlib`, so `main`,
    // which reaches a virtual package, keeps the whole-program link.
    check(
        link_commands(
            &dir,
            &["build", "--target", "wasm", "--dry-run", "--sort-input"],
        ),
        expect![[r#"
            moonc link-core '<stdlib cores>' ./_build/wasm/debug/build/vlib/vlib.core ./_build/wasm/debug/build/lib/lib.core ./_build/wasm/debug/build/main/main.core -main username/vo/main -o ./_build/wasm/debug/build/main/main.wasm -pkg-sources username/vo/vlib:./vlib -pkg-sources username/vo/lib:./lib -pkg-sources username/vo/main:./main -pkg-sources 'moonbitlang/core:$MOON_HOME/lib/core' -target wasm -g -O0 -wasi
        "#]],
    );
}

#[test]
fn test_wasm_separate_compilation_error_table_package() {
    let dir = TestDir::new("wasm_separate_compilation_core.in");

    // Every library object, `builtin.o` included, loads the error table
    // packages `json` and `debug` and may refer to them. A test whose main
    // object compiles one of them keeps its definitions local, so it keeps the
    // whole-program link: `json` because `debug` depends on it, and `debug`
    // because it is an error table package itself. `probe` is neither and
    // links from objects.
    let out = get_stdout_with_envs(
        &dir,
        ["test", "--target", "wasm", "--dry-run", "--sort-input"],
        SEPARATE_COMPILATION,
    );
    let mut linked = out
        .lines()
        .map(|line| shlex::split(line).expect("valid command arguments"))
        .filter_map(|argv| {
            let output = argv.iter().skip_while(|arg| *arg != "-o").nth(1)?;
            let executable = output.strip_prefix("./_build/wasm/debug/test/")?;
            executable
                .ends_with(".wasm")
                .then(|| format!("{} {executable}", argv[1]))
        })
        .collect::<Vec<_>>();
    linked.sort();
    check(
        linked.join("\n") + "\n",
        expect![[r#"
            link-core builtin/builtin.internal_test.wasm
            link-core debug/debug.internal_test.wasm
            link-core json/json.internal_test.wasm
            wasm-ld builtin/builtin.blackbox_test.wasm
            wasm-ld debug/debug.blackbox_test.wasm
            wasm-ld json/json.blackbox_test.wasm
            wasm-ld prelude/prelude.blackbox_test.wasm
            wasm-ld prelude/prelude.internal_test.wasm
            wasm-ld probe/probe.blackbox_test.wasm
            wasm-ld probe/probe.internal_test.wasm
        "#]],
    );
}

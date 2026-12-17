use super::*;

const MODULE_NAME_FLAG: &str = "-wasm-module-name";
const VERSIONED_PACKAGE_NAME: &str = "example/wasm-module-name/app@0.0.0";
const UNVERSIONED_PACKAGE_NAME: &str = "example/wasm-module-name/app";

fn linked_wasm_module_names(output: &str) -> Vec<(&str, &str)> {
    output
        .lines()
        .filter_map(|line| {
            let (_, value) = line.split_once(MODULE_NAME_FLAG)?;
            Some((
                line.split_whitespace().nth(1)?,
                value.split_whitespace().next()?,
            ))
        })
        .collect()
}

#[test]
fn release_binary_wasm_builds_name_the_linked_package() {
    let dir = TestDir::new("wasm_module_name/versioned");

    // Only the final link names the module, even with many package objects.
    for (target, separate, linker) in [
        ("wasm", "1", "wasm-ld"),
        ("wasm", "0", "link-core"),
        ("wasm-gc", "1", "link-core"),
    ] {
        let output = get_stdout_with_envs(
            &dir,
            [
                "build",
                "--release",
                "--target",
                target,
                "--dry-run",
                "--sort-input",
            ],
            [("MOON_SEPARATE_COMPILATION", separate)],
        );
        assert_eq!(
            linked_wasm_module_names(&output),
            [(linker, VERSIONED_PACKAGE_NAME)],
        );
        assert_eq!(output.contains("moon-wasm-opt"), target == "wasm");
    }
}

#[test]
fn release_binary_wasm_build_omits_an_undeclared_version() {
    let dir = TestDir::new("wasm_module_name/unversioned");
    for (separate, linker) in [("1", "wasm-ld"), ("0", "link-core")] {
        let output = get_stdout_with_envs(
            &dir,
            [
                "build",
                "--release",
                "--target",
                "wasm",
                "--dry-run",
                "--sort-input",
            ],
            [("MOON_SEPARATE_COMPILATION", separate)],
        );
        assert_eq!(
            linked_wasm_module_names(&output),
            [(linker, UNVERSIONED_PACKAGE_NAME)]
        );
    }
}

#[test]
fn wat_disassembles_the_same_binary_with_the_requested_names() {
    let dir = Fixture::readonly("wasm_module_name/versioned");
    for (profile, strip, separate) in [
        ("release", "--strip", "0"),
        ("release", "--no-strip", "0"),
        ("release", "--no-strip", "1"),
        ("release", "--strip", "1"),
        ("debug", "--no-strip", "1"),
    ] {
        let profile_flag = format!("--{profile}");
        let args = ["build", &profile_flag, "--target", "wasm", strip];
        let env = [("MOON_SEPARATE_COMPILATION", separate)];
        get_stdout_with_envs(&dir, args, env);
        let wasm = dir
            .target_dir()
            .unwrap()
            .join("wasm")
            .join(profile)
            .join("build/app/app.wasm");
        let binary = std::fs::read(&wasm).unwrap();
        let output = get_stdout_with_envs(&dir, args.into_iter().chain(["--output-wat"]), env);
        assert_eq!(output.lines().filter(|l| l.ends_with(".wat")).count(), 1);
        assert!(!output.lines().any(|l| l.ends_with(".wasm")));
        let wat = std::fs::read_to_string(wasm.with_extension("wat")).unwrap();

        assert_eq!(std::fs::read(&wasm).unwrap(), binary);
        assert_eq!(wat, wasmprinter::print_bytes(&binary).unwrap());
        if profile == "release" {
            assert!(wat.starts_with(&format!("(module ${VERSIONED_PACKAGE_NAME}\n")));
        }
        assert_eq!(
            wat.lines().any(|line| line.starts_with("  (func $")),
            strip == "--no-strip"
        );
    }
}

#[test]
fn debug_and_other_backends_do_not_optimize_wasm() {
    let dir = TestDir::new("wasm_module_name/versioned");
    let cases: &[(&[&str], &str)] = &[
        (&["build", "--target", "wasm", "--dry-run"], "debug Wasm"),
        (
            &["build", "--target", "wasm-gc", "--dry-run"],
            "debug WasmGC",
        ),
        (
            &[
                "build",
                "--release",
                "--target",
                "wasm-gc",
                "--output-wat",
                "--dry-run",
            ],
            "WasmGC WAT",
        ),
        (
            &["build", "--release", "--target", "js", "--dry-run"],
            "JavaScript",
        ),
        (
            &["build", "--release", "--target", "native", "--dry-run"],
            "Native",
        ),
        (
            &["build", "--release", "--target", "llvm", "--dry-run"],
            "LLVM",
        ),
    ];

    for (args, description) in cases {
        let output = get_stdout(&dir, args.iter().copied());
        assert!(!output.contains("moon-wasm-opt"), "{description}: {output}");
        assert!(
            !output.contains(MODULE_NAME_FLAG),
            "{description} unexpectedly set a Wasm module name:\n{output}"
        );
    }
}

#[test]
fn release_wasm_tests_use_the_source_package_name() {
    let dir = TestDir::new("wasm_module_name/versioned");
    // The main package's blackbox test always links whole. Its internal test
    // can use wasm-ld, and both should have the same source package name.
    for (backend, internal_linker) in [("wasm", "wasm-ld"), ("wasm-gc", "link-core")] {
        let output = get_stdout_with_envs(
            &dir,
            [
                "test",
                "--release",
                "--target",
                backend,
                "--dry-run",
                "--sort-input",
            ],
            [("MOON_SEPARATE_COMPILATION", "1")],
        );
        let mut module_names = linked_wasm_module_names(&output);
        module_names.sort_unstable();
        assert_eq!(
            module_names,
            [
                ("link-core", VERSIONED_PACKAGE_NAME),
                (internal_linker, VERSIONED_PACKAGE_NAME)
            ]
        );
    }
}
